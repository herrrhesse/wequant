"""The sequences of strategy_save, _archive, _export and _import in the library fixture (tools.diff.library_fixtures),
and with them those of the stock pools (pool_fixtures) and the settings (storage_fixtures): each a home's files, the requests made in it one after another with their answers, and the files it holds after, byte
for byte. The clock is fixed and the ids are counted.

Where the App answers otherwise (app_only::DIFFERENT_ANSWERS), the step names the code, and either gives the answer by
hand, Python not asked, or is Python's in a twin: a home where each damaged file is what the App reads it as.
"""

from __future__ import annotations

import itertools
import json
import os
import tempfile
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

from tools.app_export.fixture import STAMP
from tools.diff import service_types
from tools.diff.service_types import Case, python_answer
from wequant.canonical import digest, document
from wequant.pools import book
from wequant.service.base import ErrorDetail, error_body, not_found
from wequant.service.details import usage
from wequant.strategy import library
from wequant.strategy.form import identity
from wequant.strategy.strategy import Strategy

WRITTEN = 1_767_312_000  # version file n was written n minutes after it, 2026-01-02 00:00 UTC
FORM = {"factors": [{"name": "涨幅", "expr": {"text": "C / REF(C, 20)"}}], "top_n": 5}
OTHER = FORM | {"top_n": 6}
SAME_TREE = {"factors": [{"name": "涨幅", "expr": {"text": "C/REF(C,20)"}}], "top_n": 5}  # FORM's hash, other text
CODE = '{\n  "filters": [{"name": "上涨", "expr": {"text": "C > O"}}],\n  "max_weight": 0.2\n}\n'
NOT_UTF8 = b'{"top_n": "\xff"}\n'
CUT_SHORT = b'{"format": 1, "versions": ['
LARGEST = 2**63 - 1
ALL_LOST = "这个策略的版本文件都读不出来，打不开"
UNREADABLE = "这个策略的第 {n} 版读不出来，打不开。可以在「修改历史」里打开其他版本"
NO_HISTORY = "第 {n} 版读不出来，没法连历史一起导出；可以只导出当前版本"
FROM_FORM = "s1 is a strategy saved from the form: code is saved as a new strategy"
AS_CODE = "s1 is a strategy written as code: it is saved from the code window only"
NEWER = "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看"

Files = dict[str, bytes]


@dataclass(frozen=True)
class Step:
    """A request; body may be made from the home's path, once the steps before it are done."""

    operation: str
    body: dict | Callable[[Path], dict]
    differs: str | None = None
    answer: str | None = None  # the App's, where Python is not asked


@dataclass(frozen=True)
class Sequence:
    name: str
    steps: list[Step]
    before: Files = field(default_factory=dict)
    twin: Files | None = None  # what Python starts from, where that is not before
    # Beside what Python leaves and the files twin has otherwise; None: a file only Python leaves.
    after: dict[str, bytes | None] = field(default_factory=dict)
    now: str = STAMP


def rows() -> list[dict]:
    """Every sequence with Python's answers, as the fixture holds it."""
    found = [*_saved(), *_archived(), *_exported(), *_imported()]
    found += [*_saved_over_damage(), *_other_damage(), *_not_exported(), *_not_written()]
    from tools.diff import pool_fixtures, storage_fixtures  # they build on this module

    found += [*pool_fixtures.sequences(), *storage_fixtures.sequences()]
    return [_row(sequence) for sequence in found]


def _row(sequence: Sequence) -> dict:
    with tempfile.TemporaryDirectory(prefix="wq-writes-") as scratch:
        home = Path(scratch) / "home"
        home.mkdir()
        started = sequence.before if sequence.twin is None else sequence.twin
        _lay(home, started)
        steps = [_answered(step, home) for step in _with_counted_ids(sequence.steps, sequence.now)]
        after = _files(home)
    if sequence.twin is not None:
        kept = {path: data for path, data in sequence.before.items() if sequence.twin.get(path) != data}
        # a damaged meta.json is not among them: the App writes that one anew
        after |= {path: data for path, data in kept.items() if not path.endswith("/meta.json")}
    after = {path: data for path, data in (after | sequence.after).items() if data is not None}
    written = {"before": _text(sequence.before), "after": _text(after)}
    return {"name": sequence.name, "now": sequence.now, "steps": steps} | written


def _with_counted_ids(steps: list[Step], now: str):
    """steps, each taken with the clock at now and the ids counted from 00000001 over all of them."""
    count = itertools.count(1)
    ids = SimpleNamespace(token_hex=lambda _: f"{next(count):08x}")
    counted = [mock.patch.object(module, "secrets", ids) for module in (library, book)]
    with counted[0], counted[1], mock.patch.object(service_types, "CLOCK", now):
        yield from steps


def _answered(step: Step, home: Path) -> dict:
    body = step.body(home) if callable(step.body) else step.body
    case = Case(step.operation, json.dumps(body, ensure_ascii=False).encode())
    path = json.dumps(str(home), ensure_ascii=False)[1:-1]
    answer = step.answer or python_answer(case, home)
    row = {"operation": step.operation, "body": case.body.decode().replace(path, "{home}")}
    row["answer"] = answer.replace(path, "{home}")
    return row | ({"differs": step.differs} if step.differs else {})


def _lay(home: Path, files: Files) -> None:
    for name, data in files.items():
        path = home / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        if path.stem.isdigit() and len(path.stem) < 3:
            os.utime(path, (WRITTEN + 60 * int(path.stem),) * 2)


def _files(home: Path) -> Files:
    return {p.relative_to(home).as_posix(): p.read_bytes() for p in sorted(home.rglob("*")) if p.is_file()}


def _text(files: Files) -> dict[str, str | dict]:
    """Each file's text, or its bytes in hexadecimal where it is not UTF-8."""

    def one(data: bytes) -> str | dict:
        try:
            return data.decode("utf-8")
        except UnicodeDecodeError:
            return {"hex": data.hex()}

    return {name: one(data) for name, data in sorted(files.items())}


def _strategy(id: str, *versions: dict | str, **meta) -> Files:
    """The files of a strategy saved in these versions, each a form or a code text; meta changes its meta.json."""
    files, listed = {}, []
    for n, content in enumerate(versions, 1):
        form = json.loads(content.removeprefix("\ufeff")) if isinstance(content, str) else content
        strategy = Strategy.from_form(form)
        files[f"strategies/{id}/{n}.json"] = strategy.key.encode() + b"\n"
        if isinstance(content, str):
            files[f"strategies/{id}/{n}.code.json"] = content.encode()
        about = {"saved_at": f"2025-12-0{n}T01:02:03+00:00", "strategy_version": 2, "note": None}
        listed.append({"n": n, "strategy_hash": digest(identity(strategy.form))} | about)
    index = {"id": id, "name": id, "created_at": "2025-12-01T01:02:03+00:00", "archived": False, "format": 1}
    files[f"strategies/{id}/meta.json"] = document(index | {"versions": listed} | meta)
    return files


def _without(files: Files, *names: str) -> Files:
    return {path: data for path, data in files.items() if not path.endswith(tuple(f"/{name}" for name in names))}


def _save(content: dict | str, differs: str | None = None, answer: str | None = None, **request) -> Step:
    given = {"code": content} if isinstance(content, str) else {"strategy": content}
    return Step("strategy_save", given | request, differs, answer)


def _archive(id: str, differs: str | None = None, answer: str | None = None, **request) -> Step:
    return Step("strategy_archive", {"id": id} | request, differs, answer)


def _export(*ids: str, differs: str | None = None, answer: str | None = None, to: str | None = None, **request) -> Step:
    """to: the path, from the home."""
    at = (lambda home: {"path": str(home) + os.sep + to}) if to is not None else (lambda home: {})
    return Step("strategy_export", lambda home: {"ids": list(ids)} | request | at(home), differs, answer)


def _import(text: str | Callable[[Path], str], file_name: str = "文件.json", **request) -> Step:
    read = text if callable(text) else (lambda _: text)
    return Step("strategy_import", lambda home: {"text": read(home), "file_name": file_name} | request)


def _show(id: str, differs: str | None = None, **request) -> Step:
    return Step("strategy_show", {"id": id} | request, differs)


def _usage(code: str, message: str, loc: list) -> Exception:
    return usage([ErrorDetail(code=code, message=message, loc=loc)])


def _refused(code: str, message: str, loc: list, hint: str | None, refuse: Callable = _usage) -> str:
    """The body of an error with this hint: USAGE, or NOT_FOUND with refuse=not_found."""
    body = json.loads(error_body(refuse(code, message, loc)).model_dump_json())
    body["detail"][0]["hint"] = hint
    return _json(body)


def _json(value: object) -> str:
    """value in the bytes the service writes."""
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def _saved() -> list[Sequence]:
    late = {"strategies/s1/2.json": _strategy("x", OTHER)["strategies/x/1.json"]}
    crlf = {"strategies/s1/1.json": _strategy("s1", FORM)["strategies/s1/1.json"].replace(b"\n", b"\r\n")}
    by_hand = _strategy("s1", FORM)["strategies/s1/1.json"].replace(b'"top_n":5', b'"top_n":6')
    many = _strategy("s1", *([FORM, OTHER] * 6))
    turned = _strategy("s1", FORM, OTHER) | {"strategies/s1/2.code.json": json.dumps(OTHER).encode()}
    rules = '{"hold_rank": 1, "top_n": 300}'  # found in another order than they stand in
    errors = [
        rules,
        CODE.replace("0.2", "2"),
        CODE.replace("}\n", "", 1),
        "",
        "[]",
        '{"top_n": 0, "a": 1}',
        "\ufeff" + CODE,
    ]
    return [
        Sequence(
            "a new strategy, then the same content under other names and with a note, which only a new version keeps",
            [
                _save(FORM),
                _save(FORM, name="动量", note="第一版"),
                _save(FORM, id="s-00000002", name="动量二", note="没有新版本"),
                _save(OTHER, id="s-00000002", note="第二版"),
                _save(OTHER, id="s-00000002"),
                _save(FORM, id="s-00000002", note=""),
                _show("s-00000002"),
            ],
        ),
        Sequence("a form, then code: the newest version tells", [_save(CODE, id="s1"), _save(FORM, id="s1")], turned),
        Sequence("the same trees written otherwise", [_save(FORM, id="s1"), _save(SAME_TREE, id="s1")]),
        Sequence("a new id skips those that exist", [_save(FORM)], _strategy("s-00000001", OTHER)),
        Sequence("no id", [_save(FORM, id=id) for id in ("Bad_Id", "-a", "a" * 41, "", "../s1")]),
        Sequence("a form with errors", [_save({}), _save({"top_n": 0}), _save(FORM | {"name": 1})]),
        Sequence(
            "code is kept byte for byte, and other blanks make a version",
            [
                _save(CODE, name="代码", note="一"),
                _save(CODE, id="s-00000001"),
                _save(CODE.replace("\n", "\r\n"), id="s-00000001"),
                _save(CODE.strip(), id="s-00000001", note="二"),
                _show("s-00000001"),
                _show("s-00000001", n=1),
            ],
        ),
        Sequence("code with errors", [_save(code) for code in errors]),
        Sequence(
            "form and code do not mix",
            [_save(CODE, id="form"), _save(FORM, id="code"), _save(FORM, id="form")],
            _strategy("form", FORM) | _strategy("code", CODE),
        ),
        Sequence("no meta.json", [_save(OTHER, id="s1")], _without(_strategy("s1", FORM, SAME_TREE), "meta.json")),
        Sequence("a version meta.json does not list", [_save(OTHER, id="s1")], _strategy("s1", FORM) | late),
        Sequence(
            "a file meta.json lists is gone: its number is used again",
            [_save(FORM, id="s1"), _save(SAME_TREE, id="s1")],
            _without(_strategy("s1", FORM, OTHER), "2.json"),
        ),
        Sequence("a version file with Windows line ends", [_save(FORM, id="s1")], _strategy("s1", FORM) | crlf),
        Sequence(
            "a version changed by hand",
            [_save(FORM, id="s1"), _show("s1")],
            _strategy("s1", FORM) | {"strategies/s1/1.json": by_hand},
        ),
        Sequence("twelve versions, by number and not by name", [_save(FORM, id="s1")], many),
        Sequence("an archived strategy stays so", [_save(OTHER, id="s1")], _strategy("s1", FORM, archived=True)),
        Sequence(
            "a power cut between a code and its version: code takes the number again",
            [_save(CODE.strip(), id="s1")],
            _strategy("s1", CODE) | {"strategies/s1/2.code.json": b"{"},
        ),
    ]


def _archived() -> list[Sequence]:
    return [
        Sequence(
            "archived, archived again, restored",
            [_archive("s1"), _archive("s1"), _show("s1"), _archive("s1", restore=True)],
            _strategy("s1", FORM, OTHER, name="动量"),
        ),
        Sequence("code, without meta.json", [_archive("s1")], _without(_strategy("s1", CODE), "meta.json")),
        Sequence("nothing to archive", [_archive("nobody"), _archive("Bad_Id")]),
    ]


def _exported() -> list[Sequence]:
    names = ["a/b:c*?.", "CON", "con.x", "com1", "com10", "...", " 空 格 ", "", "a\tb", "x" * 80]
    named = {}
    for k, name in enumerate(names):
        named |= _strategy(f"n{k}", FORM, name=name)
    noted = _strategy("s1", FORM, OTHER, SAME_TREE, name="动量")
    meta = json.loads(noted["strategies/s1/meta.json"])
    for version, note in zip(meta["versions"], ("第一版", None, "")):
        version["note"] = note
    noted["strategies/s1/meta.json"] = document(meta)
    code = _strategy("c1", CODE, CODE.strip(), name="代码")
    every = noted | code | _strategy("f1", FORM | {"filters": json.loads(CODE)["filters"], "hold_rank": 9})
    paths = ["x.json", "new/deep/x.json", "new/.//deep/./y.json/", "没有后缀"]
    return [
        Sequence("one strategy as itself", [_export("s1"), _export("c1"), _export("f1"), _export("s1", "s1")], every),
        Sequence("several, or with their history, by the day in Shanghai", [_export("s1", "c1", "f1")], every),
        Sequence("the history of one", [_export("s1", history=True)], every, now="2026-01-01T15:59:59+00:00"),
        Sequence("the history of all", [_export("f1", "c1", "s1", history=True)], every, now="2025-12-31T16:00:00Z"),
        Sequence("names as file names", [_export(f"n{k}") for k in range(len(names))], named),
        Sequence("to a path", [_export("s1", to=path) for path in paths], every),
        Sequence("over an earlier file", [_export("s1", to="x.json")], every | {"x.json": b"old"}),
        Sequence("an empty path is none", [_export("s1", path="")], every),
        Sequence(
            "no strategy", [_export("s1", "nobody", "Bad_Id"), _export("Bad_Id"), _export(), _export("nobody")], every
        ),
    ]


def _imported() -> list[Sequence]:
    def read(name: str) -> Callable[[Path], str]:
        return lambda home: (home / name).read_bytes().decode()

    one = json.dumps(FORM, ensure_ascii=False)
    wrapped = [
        {"name": "动量", "note": "当前", "strategy": OTHER, "history": [{"note": "旧", "strategy": FORM}]},
        {"name": "动量", "mode": "code", "strategy": FORM},
        {"strategy": OTHER | {"max_weight": 0.5}},
    ]
    several = json.dumps(wrapped, ensure_ascii=False)
    legacy = {"format": 1, "id": "old", "name": "旧策略", "mode": "code"}
    legacy |= {"versions": [{"n": 1, "code": CODE, "strategy": json.loads(CODE), "note": "旧"}]}
    twice = json.dumps([{"name": "a", "strategy": FORM, "history": [{"strategy": FORM}, {"strategy": OTHER}]}])
    wrong = json.dumps([{"name": "a", "strategy": FORM}, {"name": "b", "strategy": {"top_n": 0}}])
    here = _strategy("s1", FORM, name="动量") | _strategy("s-00000002", OTHER, name="动量 (2)")
    history = _strategy("s1", FORM, OTHER, name="动量") | _strategy("c1", CODE, CODE.strip(), name="代码")
    picked = [{"n": 3, "name": "甲"}, {"n": 1, "mode": "code"}, {"n": 2, "name": "甲", "mode": "form"}]
    not_picked = [{"n": 0}, {"n": 1}, {"n": 1}, {"n": 2}, {"n": 3}, {"n": 2}]
    exported = "exports/策略-2026-01-01.json"
    return [
        Sequence("one strategy, named after its file", [_import(one), _import(one, "a/b.json")]),
        Sequence("one written as code", [_import(CODE, picks=[{"n": 1, "mode": "code"}]), _import(CODE)]),
        Sequence("several with their history, under free names and ids", [_import(several)], here),
        Sequence("picked, named and in another mode", [_import(several, picks=picked)], here),
        Sequence("a file of round 2", [_import(json.dumps(legacy)), _import(json.dumps(legacy), "x.wqstrategy")]),
        Sequence("a history that repeats a version adds none", [_import(twice)]),
        Sequence("what an export wrote", [_export("s1", "c1", history=True), _import(read(exported))], history),
        Sequence("errors in two strategies", [_import(json.dumps([{"top_n": 0}, {"max_weight": 2}]))]),
        Sequence("two slips in a file, the first told", [_import("{'top_n': 5, 'filters': True}")]),
        Sequence("picks refused, nothing saved", [_import(wrong, picks=not_picked), _import(wrong)], here),
        Sequence("a file refused", [_import(text) for text in ("", "{", "[]", '"a"', "[1]", "\ufeff" + one)]),
    ]


def _saved_over_damage() -> list[Sequence]:
    """Saving where a version file does not read: it keeps its bytes and its number, and the strategy can be opened."""
    two, found = _strategy("s1", FORM, OTHER), []
    for name, data in {"cut short": b'{"top_n": 5', "not UTF-8": NOT_UTF8}.items():
        # Python takes the twin's version 2 for another strategy than FORM, as the App takes the unreadable one
        steps = [_show("s1", n=1), _save(FORM, "hash_mismatch", id="s1"), _show("s1"), _save(FORM, id="s1")]
        damaged = two | {"strategies/s1/2.json": data}
        found.append(Sequence(f"the current version is {name}: saving version 1 mends it", steps, damaged, two))
    codes = _strategy("s1", CODE, CODE.strip())
    steps = [_save(CODE, "hash_mismatch", id="s1"), _show("s1"), _save(FORM, id="s1")]
    damaged = codes | {"strategies/s1/2.code.json": NOT_UTF8}
    found.append(Sequence("the current version's code is not UTF-8", steps, damaged, codes))
    steps = [_save(CODE, "mode_mismatch", _mismatch(FROM_FORM), id="s1"), _save(OTHER, "hash_mismatch", id="s1")]
    marred, other = {"strategies/s1/2.code.json": NOT_UTF8}, {"strategies/s1/2.json": two["strategies/s1/1.json"]}
    name = "a code that does not read beside a form: the version before tells it is a form"
    found.append(Sequence(name, steps, two | marred, two | other))
    unlisted = {"strategies/s1/2.json": NOT_UTF8, "strategies/s1/99999999999999999999.json": b"{}"}
    one = _strategy("s1", FORM)
    steps = [_save(FORM, "meta_rebuilt", id="s1"), _save(OTHER, "meta_rebuilt", _saved_as(3, OTHER), id="s1")]
    name = "a file meta.json does not list keeps its number"
    found.append(Sequence(name, steps, one | unlisted, one, _third_version(one)))
    return found


def _other_damage() -> list[Sequence]:
    lost = {"strategies/s1/1.json": b"", "strategies/s1/2.json": NOT_UTF8}
    form, code = _strategy("s1", FORM, OTHER), _strategy("s1", CODE, CODE.strip())
    message = "s1: none of its version files can be read: 1、2"
    all_lost = _refused("hash_mismatch", message, [], ALL_LOST)
    newer = _strategy("s1", FORM, format=2)
    refused = _refused(
        "saved_by_newer",
        "s1 was saved by a newer WeQuant: its meta.json has format 2, this version reads format 1; update WeQuant to "
        "read it",
        ["id"],
        NEWER,
    )
    cut = {"strategies/s1/meta.json": CUT_SHORT}
    whole, aside = _strategy("s1", FORM, OTHER), "strategies/s1/meta.damaged-{}.json"
    bare, earlier = _without(whole, "meta.json"), {aside.format(1): b"earlier"}
    numbered = _without(_strategy("s1", FORM), "meta.json") | {f"strategies/s1/{LARGEST}.json": b""}
    full = f"s1 has version {LARGEST}: no later number fits 64 bits"
    no_number = _refused("out_of_range", full, ["id"], "这个策略的版本号太大，存不下更新的版本；请另存为新策略")
    left = _strategy("s1", FORM) | {"strategies/s1/2.code.json": CODE.encode()}
    return [
        Sequence(
            "no version reads: archiving is refused, and so is saving it the other way",
            [
                _archive("s1", "hash_mismatch", all_lost),
                _save(CODE, "hash_mismatch", _mismatch(FROM_FORM), id="s1"),
            ],
            form | lost,
            after={"strategies/s1/.lock": b""},
        ),
        Sequence(
            "no version of a strategy written as code reads",
            [_save(FORM, "hash_mismatch", _mismatch(AS_CODE), id="s1")],
            code | lost,
            after={"strategies/s1/.lock": b""},
        ),
        Sequence(
            "no version reads and no meta.json: the last file tells it is a form",
            [_save(CODE, "hash_mismatch", _mismatch(FROM_FORM), id="s1")],
            _without(form | lost, "meta.json") | {"strategies/s1/1.code.json": CODE.encode()},
            after={"strategies/s1/.lock": b""},
        ),
        Sequence(
            "no version reads: saving makes one that does",
            [_save(FORM, "hash_mismatch", id="s1"), _show("s1")],
            form | lost,
            form,
        ),
        Sequence(
            "a newer format is left alone",
            [
                _save(FORM, "saved_by_newer", refused, id="s1"),
                _archive("s1", "saved_by_newer", refused),
                _export("s1", differs="saved_by_newer", answer=_at_ids(refused, 0)),
            ],
            newer,
        ),
        Sequence(
            "a damaged meta.json is set aside when saving",
            [_save(FORM, "meta_rebuilt", id="s1"), _show("s1")],
            whole | cut,
            bare,
            {aside.format(1): CUT_SHORT},
        ),
        Sequence(
            "a damaged meta.json is set aside beside an earlier one when archiving",
            [_archive("s1", "meta_rebuilt")],
            whole | cut | earlier,
            bare | earlier,
            {aside.format(2): CUT_SHORT},
        ),
        Sequence(
            "a power cut after meta.json was set aside",
            [_show("s1"), _save(FORM, id="s1"), _show("s1")],
            bare | {aside.format(1): CUT_SHORT},
        ),
        Sequence(
            "no number is left",
            [_save(OTHER, "out_of_range", no_number, id="s1")],
            numbered,
            after={"strategies/s1/.lock": b""},
        ),
        Sequence(
            "a power cut between a code and its version: a form takes the next number, or it would read as code",
            [_save(OTHER, "mode_mismatch", _saved_as(3, OTHER), id="s1")],
            left,
            after=_third_version(left),
        ),
    ]


def _not_exported() -> list[Sequence]:
    files = _strategy("s1", FORM, OTHER, name="动量") | _strategy("s2", FORM)
    first, current = files | {"strategies/s1/1.json": b""}, files | {"strategies/s1/2.json": NOT_UTF8}
    unlisted, next = files | {"strategies/s1/3.json": NOT_UTF8}, {"strategies/s1/4.json": NOT_UTF8}
    both = first | current | {"strategies/s1/1.json": b""}
    key = files["strategies/s1/2.json"]
    changed = files | {"strategies/s1/2.json": key.replace(b'"top_n":6', b'"top_n":7')}
    hashed = digest(identity(Strategy.from_form(OTHER).form))
    by_hand = f"s1@2 was changed after it was saved: its hash is no longer {hashed}"

    def history(n: int) -> str:
        message = f"s1@{n} cannot be read: its history cannot be exported"
        return _refused("hash_mismatch", message, ["ids", 1], NO_HISTORY.format(n=n))

    def refused(message: str, hint: str, k: int = 1) -> str:
        return _refused("hash_mismatch", message, ["ids", k], hint)

    unread = refused("s1@2: its file cannot be read", UNREADABLE.format(n=2))
    lost = refused("s1: none of its version files can be read: 1、2", ALL_LOST)
    asked = {"history": True, "differs": "hash_mismatch"}
    marked, plain = _strategy("s1", CODE, "\ufeff" + CODE), _strategy("s1", CODE, CODE)
    return [
        Sequence("code after a byte order mark, as itself", [_export("s1")], marked),
        Sequence("and among others", [_export("s1", history=True, differs="json_unexpected")], marked, plain),
        Sequence("an earlier version does not read", [_export("s2", "s1", **asked, answer=history(1))], first),
        Sequence("without its history", [_export("s2", "s1")], first),
        Sequence("the current version does not read", [_export("s2", "s1", **asked, answer=unread)], current),
        Sequence("an unlisted version does not read", [_export("s2", "s1", **asked, answer=history(3))], unlisted),
        Sequence("two of them: the first is named", [_export("s2", "s1", **asked, answer=history(3))], unlisted | next),
        Sequence("without the unlisted version", [_export("s1", differs="meta_rebuilt")], unlisted, files),
        Sequence("no version reads", [_export("s2", "s1", differs="hash_mismatch", answer=lost)], both),
        Sequence(
            "a version changed by hand",
            [_export("s1", differs="hash_mismatch", answer=refused(by_hand, _hint_of(by_hand), 0))],
            changed,
        ),
    ]


def _not_written() -> list[Sequence]:
    """Paths no file can be written to: Python fails (INTERNAL)."""
    long, below = "n" * 300, f"file{os.sep}x.json"
    kinds = [
        ("folder", "exists", "{path} is a folder", "{path} 是一个文件夹，请在后面加上文件名"),
        (
            long,
            "bad_name",
            "{path} is no file name this system takes",
            f"“{long}” 不能用作文件名：太长，或者含有系统不许用的字符。请换一个名称",
        ),
        (
            below,
            "no_directory",
            "the folder of {path} does not exist and cannot be made",
            "没法写入 {path}：它所在的文件夹不存在，也建不出来",
        ),
    ]
    steps = []
    for name, code, message, hint in kinds:
        answer = _refused(code, message, ["path"], hint, not_found if code == "no_directory" else _usage)
        path = json.dumps(os.sep + name)[1:-1]
        steps.append(_export("s1", to=name, differs=code, answer=answer.replace("{path}", "{home}" + path)))
    files = _strategy("s1", FORM) | {"file": b"x", "folder/kept": b"x"}
    return [Sequence("paths that take no file", steps, files)]


def _mismatch(message: str) -> str:
    return _refused("mode_mismatch", message, ["id"], _hint_of(message, "mode_mismatch", "id"))


def _hint_of(message: str, code: str = "hash_mismatch", *loc: str) -> str | None:
    """The hint Python gives an error with this message."""
    return error_body(usage([ErrorDetail(code=code, message=message, loc=list(loc))])).detail[0].hint


def _at_ids(answer: str, k: int) -> str:
    body = json.loads(answer)
    body["message"] = f"ids.{k}: {body['detail'][0]['message']}"
    body["detail"][0]["loc"] = ["ids", k]
    return _json(body)


def _saved_as(n: int, form: dict) -> str:
    """strategy_save's answer: form is version n of s1 since now."""
    saved = {"id": "s1", "n": n, "strategy_hash": digest(identity(Strategy.from_form(form).form)), "created": True}
    return _json(saved | {"name": "s1", "saved_at": STAMP})


def _third_version(files: Files) -> Files:
    """What saving OTHER as version 3 writes, where meta.json lists version 1 only."""
    key = Strategy.from_form(OTHER)
    version = {"n": 3, "strategy_hash": digest(identity(key.form)), "saved_at": STAMP, "strategy_version": 2}
    meta = json.loads(files["strategies/s1/meta.json"])
    meta["versions"].append(version | {"note": None})
    added = {"strategies/s1/3.json": key.key.encode() + b"\n", "strategies/s1/meta.json": document(meta)}
    return added | {"strategies/s1/.lock": b""}
