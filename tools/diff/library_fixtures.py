"""The fixture of wq-service's saved strategies and stock pools (strategy_validate): data roots Python builds, exported
to the App format with their strategies/ and pools/ copied byte for byte, and Python's answers in them.

The homes (synthetic data only, tools/demo_home):
- demo: the demo home with strategies saved in several versions, archived, changed by hand, of an older strategy
  format, with an index meta.json disagrees with or lacks, with a formula that now compiles to another tree; and stock
  pools, one the same as its strategy's copy, one changed, one gone.
- csi300: the demo home holding only the CSI 300 members (scope_beyond_data).
- damaged: demo's data with library files WeQuant never writes (app_only::DIFFERENT_ANSWERS). Python's answers are
  those of its twin, where each such file is what the App reads it as: a damaged meta.json missing, an unreadable
  version file or pool file gone, a meta.json of a newer format's strategy gone; where the App says more (bad_file,
  version_unreadable), the answer is the twin's with it, built here with Python's models.
- broken-data, no-securities: demo's library on the CSI 300 data, its current version unreadable; Python's answers
  are those of the same library without data (no_store).

Each case: its home, the operation and body, the answer the App must give, and differs: the DIFFERENT_ANSWERS code of
a case whose answer is not Python's own.
"""

from __future__ import annotations

import gc
import json
import shutil
import tempfile
from pathlib import Path

from tools import demo_home
from tools.app_export.export import export
from tools.app_export.fixture import KEPT, STAMP, STAMPED
from tools.diff.service_types import Case, python_answer
from wequant import service
from wequant.canonical import digest, document
from wequant.pools.book import PoolBook
from wequant.service.base import ErrorDetail, error_body
from wequant.service.details import usage
from wequant.strategy.form import identity

MOMENTUM = {"factors": [{"name": "mom20", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]}], "top_n": 10}
SHORT = MOMENTUM | {"top_n": 5}
RISING = {"filters": [{"name": "rising", "expr": {"text": "C > O"}}]}
OTHER_TREE = ["LT", "close", "open"]  # what RISING's formula is not: its saved tree, replaced (formula_recompiled)
LISTED = ["600010.SH", "600020.SH", "000011.SZ"]  # demo stocks
UNLISTED = [f"6009{n:02d}.SH" for n in range(25)]  # valid codes the demo data lacks: more than 20 (…)
NEWER = "meta-newer was saved by a newer WeQuant: its meta.json has format 2, this version reads format 1; update "
NEWER += "WeQuant to read it"
NEWER_HINT = "这个策略是用更新版本的 WeQuant 保存的，请先把 WeQuant 更新到最新版再打开"


def write(out: Path) -> None:
    """Write the fixture into out: homes/<name>/ (App data roots) and cases.json."""
    with tempfile.TemporaryDirectory(prefix="wq-library-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        cases = []
        demo = _home(scratch / "demo", "all")
        _demo_library(demo)
        cases += _cases("demo", demo, _demo_requests())
        app = _app(demo, scratch / "demo-app")
        _install(app, demo, out / "homes" / "demo")

        csi300 = _home(scratch / "csi300", "csi300")
        cases += _cases("csi300", csi300, _scope_requests())
        csi300_app = _app(csi300, scratch / "csi300-app")
        _install(csi300_app, csi300, out / "homes" / "csi300")

        twin = scratch / "twin"
        shutil.copytree(demo, twin, ignore=shutil.ignore_patterns("strategies", "pools"))
        _twin_library(twin)
        cases += _damaged_cases(twin)
        _install(app, twin, out / "homes" / "damaged")
        _damage(out / "homes" / "damaged")

        bare = scratch / "bare"  # demo's library without data; on the CSI 300 data, every stock would be beyond it
        for part in ("strategies", "pools"):
            shutil.copytree(demo / part, bare / part)
        for name, broken in (("broken-data", _break_version), ("no-securities", _drop_securities)):
            cases += _cases(name, bare, _data_requests(), differs="no_store")
            _install(csi300_app, demo, out / "homes" / name)
            broken(out / "homes" / name)
        gc.collect()
    text = json.dumps(cases, indent=1, ensure_ascii=False) + "\n"
    (out / "cases.json").write_text(text, "utf-8", newline="\n")


def _home(path: Path, scope: str) -> Path:
    demo_home.build(path, scope=scope)
    return path


def _app(home: Path, app: Path) -> Path:
    """home's data exported to the App format."""
    export(home, app, cache=app.with_name(app.name + "-cache"), created_at=STAMP, code_version_as=STAMPED)
    return app


def _install(app: Path, library: Path, into: Path) -> None:
    """An App data root at into: app's data, and library's strategies/ and pools/ as they are."""
    into.mkdir(parents=True)
    for name in KEPT:
        source = app / name
        if source.is_dir():
            shutil.copytree(source, into / name)
        elif source.exists():
            shutil.copy2(source, into / name)
    for part in ("strategies", "pools"):
        if (library / part).is_dir():
            shutil.copytree(library / part, into / part)


def _context(home: Path) -> service.Context:
    return service.Context(home, home / "cache", clock=lambda: STAMP)


def _save(home: Path, id: str, form: dict, name: str | None = None) -> None:
    service.strategy_save(service.SaveRequest(strategy=form, id=id, name=name), _context(home))


def _pool(home: Path, id: str, name: str, codes: list[str]) -> None:
    book = PoolBook(home, lambda: STAMP)
    book._new_id = lambda: id  # a fixed id, so that the strategies can name it
    book.save(name, codes)


def _stocks(codes: list[str], pool_id: str | None = None) -> dict:
    return {"pool": {"stocks": {"codes": codes} | ({"pool_id": pool_id, "pool_name": "旧名"} if pool_id else {})}}


def _demo_library(home: Path) -> None:
    """demo's strategies beside the demo home's own (demo-momentum: MOMENTUM, demo-csi300), and its stock pools."""
    _save(home, "demo-momentum", SHORT)  # version 2
    _save(home, "demo-momentum", MOMENTUM)  # version 3: version 1's content
    _save(home, "copy-of-momentum", MOMENTUM)
    _save(home, "old-momentum", MOMENTUM)
    service.strategy_archive(service.ArchiveRequest(id="old-momentum"), _context(home))
    strategies = home / "strategies"
    _save(home, "changed-by-hand", SHORT)
    path = strategies / "changed-by-hand" / "1.json"
    path.write_text(path.read_text("utf-8").replace('"top_n":5', '"top_n":6'), "utf-8")
    _save(home, "old-format", SHORT | {"top_n": 7})
    _edit_meta(home / "strategies" / "old-format", lambda meta: meta["versions"][0] | {"strategy_version": 1})
    _save(home, "rebuilt-index", SHORT | {"top_n": 8})
    _save(home, "rebuilt-index-source", SHORT | {"top_n": 9})
    shutil.copy2(strategies / "rebuilt-index-source" / "1.json", strategies / "rebuilt-index" / "2.json")
    _save(home, "no-index", SHORT | {"top_n": 11})
    (strategies / "no-index" / "meta.json").unlink()
    _save(home, "file-gone", SHORT | {"top_n": 16})
    _save(home, "file-gone", SHORT | {"top_n": 17})
    (strategies / "file-gone" / "2.json").unlink()  # meta.json lists it
    for name in ("0.json", "01.json", "02.json"):  # no version file's name: the library reads past them
        shutil.copy2(strategies / "file-gone" / "1.json", strategies / "file-gone" / name)
    _save(home, "recompiled", RISING)
    _recompiled(strategies / "recompiled")
    _pool(home, "p-same", "同一份", LISTED)
    _pool(home, "p-changed", "改过的", [LISTED[2], "600030.SH", LISTED[0]])
    _save(home, "from-pool", _stocks(LISTED, "p-changed"))
    _pool(home, "p-reordered", "换过顺序的", LISTED[::-1])  # the copy's codes in another order: no drift
    _pool(home, "p-repeated", "重复的", LISTED)
    repeated = home / "pools" / "p-repeated.json"  # a code twice, as no pool book writes it: compared as a set
    repeated.write_bytes(repeated.read_bytes().replace(b'"000011.SZ"', b'"000011.SZ","600010.SH"'))
    _pool(home, "p-moved", "搬过的", LISTED[:2])
    moved = home / "pools" / "p-moved.json"  # its file says another id: the library answers with that one
    moved.write_bytes(moved.read_bytes().replace(b'"p-moved"', b'"p-elsewhere"'))


def _edit_meta(folder: Path, version: callable) -> None:
    """folder's meta.json with its first version replaced by version(meta), written as the library writes it."""
    meta = json.loads((folder / "meta.json").read_text("utf-8"))
    meta["versions"][0] = version(meta)
    (folder / "meta.json").write_bytes(document(meta))


def _recompiled(folder: Path) -> None:
    """The version file's formula given another tree than its text compiles to, and the index its new hash."""
    form = json.loads((folder / "1.json").read_text("utf-8"))
    form["filters"][0]["expr"]["tree"] = OTHER_TREE
    (folder / "1.json").write_text(json.dumps(form, sort_keys=True, separators=(",", ":")) + "\n", "utf-8")
    _edit_meta(folder, lambda meta: meta["versions"][0] | {"strategy_hash": digest(identity(form))})


def _validate(body: dict) -> Case:
    return Case("strategy_validate", json.dumps(body, ensure_ascii=False).encode())


def _demo_requests() -> list[Case]:
    inline = [
        MOMENTUM,
        SHORT,
        RISING,
        SHORT | {"top_n": 99},  # saved nowhere
        {"pool": {"index": "000906.SH"}},  # legacy_index
        _stocks(LISTED, "p-same"),
        _stocks(LISTED, "p-changed"),
        _stocks(LISTED, "p-gone"),
        _stocks(LISTED, "p-moved"),
        _stocks(LISTED, "p-reordered"),
        _stocks(LISTED, "p-repeated"),
        _stocks([*LISTED, LISTED[0]], "p-same"),  # a code twice in the copy: refused before any drift
        _stocks([*LISTED, *UNLISTED]),  # stocks_not_in_data, 25 named 20 and …
        _stocks([*UNLISTED[:3], LISTED[0]]),  # three named
    ]
    saved = [
        {"id": "demo-momentum"},
        {"id": "demo-momentum", "n": 2},
        {"id": "demo-momentum", "n": 1},
        {"id": "demo-momentum", "n": 4},
        {"id": "nobody"},
        {"id": "Bad_Id"},
        {"id": "-dash"},
        {"id": "x" * 41},
        {"id": "old-momentum"},
        {"id": "demo-csi300"},
        {"id": "changed-by-hand"},
        {"id": "old-format"},
        {"id": "rebuilt-index"},
        {"id": "rebuilt-index", "n": 1},
        {"id": "no-index"},
        {"id": "file-gone"},
        {"id": "file-gone", "n": 2},
        {"id": "recompiled"},
        {"id": "from-pool"},
    ]
    return [_validate({"strategy": s}) for s in inline] + [_validate({"saved": s}) for s in saved]


def _scope_requests() -> list[Case]:
    inline = [
        {},  # every stock: beyond the CSI 300 data
        {"pool": {"index": "000300.SH"}},
        {"pool": {"index": "000905.SH"}},
        {"pool": {"index": "000852.SH"}},  # legacy and beyond
        _stocks(LISTED),
    ]
    return [_validate({"strategy": s}) for s in inline] + [_validate({"saved": {"id": "demo-csi300"}})]


def _data_requests() -> list[Case]:
    inline = [{}, {"pool": {"index": "000906.SH"}}, _stocks([*LISTED, *UNLISTED], "p-changed")]
    return [_validate({"strategy": s}) for s in inline] + [_validate({"saved": {"id": "from-pool"}})]


def _cases(home: str, root: Path, requests: list[Case], differs: str | None = None) -> list[dict]:
    """Python's answer to each request in the data root root, as the App must give it in home."""
    found = []
    for case in requests:
        answer = python_answer(case, root)
        row = {"home": home, "operation": case.operation, "body": case.body.decode("utf-8"), "answer": answer}
        found.append(row | ({"differs": differs} if differs else {}))
    return found


# The damaged home: each strategy id or pool id, what the App finds, and what its twin holds instead.
TWIN_SAME = SHORT | {"top_n": 12}  # meta-not-json, meta-no-versions and meta-newer hold it


def _twin_library(twin: Path) -> None:
    """The twin's library: each file the damaged home damages as the App reads it."""
    for id in ("meta-not-json", "meta-no-versions", "meta-n-float", "meta-newer"):
        _save(twin, id, TWIN_SAME)
    for id in ("meta-not-json", "meta-no-versions", "meta-n-float"):
        (twin / "strategies" / id / "meta.json").unlink()
    shutil.rmtree(twin / "strategies" / "meta-newer")
    for id in ("version-not-json", "version-not-utf8"):
        _save(twin, id, SHORT | {"top_n": 13})
        _save(twin, id, SHORT | {"top_n": 14})
        (twin / "strategies" / id / "2.json").write_bytes(b"{}\n")  # another content: hash_mismatch
    for id in ("version-lost", "versions-lost"):
        _save(twin, id, SHORT | {"top_n": 15})
    _pool(twin, "p-same", "同一份", LISTED)


def _damage(home: Path) -> None:
    """The damaged home's library: the twin's, with the files WeQuant never writes."""
    strategies = home / "strategies"
    (strategies / "meta-not-json" / "meta.json").write_bytes(b'{"format": 1, "versions": [')
    (strategies / "meta-no-versions" / "meta.json").write_bytes(document({"format": 1, "id": "meta-no-versions"}))
    form = json.loads((strategies / "meta-n-float" / "1.json").read_text("utf-8"))
    version = {
        "n": 1.0,
        "note": None,
        "saved_at": STAMP,
        "strategy_hash": digest(identity(form)),
        "strategy_version": 2,
    }
    meta = {"archived": False, "created_at": STAMP, "format": 1, "id": "meta-n-float", "name": "meta-n-float"}
    (strategies / "meta-n-float" / "meta.json").write_bytes(document(meta | {"versions": [version]}))  # Python reads it
    newer = strategies / "meta-newer"
    newer.mkdir()
    (newer / "1.json").write_bytes((strategies / "meta-not-json" / "1.json").read_bytes())
    (newer / "meta.json").write_bytes(document({"format": 2, "id": "meta-newer", "versions": "elsewhere"}))
    (strategies / "version-not-json" / "2.json").write_bytes(b"not json\n")
    (strategies / "version-not-utf8" / "2.json").write_bytes(b'{"top_n": "\xff"}\n')
    (strategies / "version-lost" / "2.json").write_bytes(b'{"top_n": 5')
    lost = strategies / "versions-lost"
    (lost / "2.json").write_bytes(b'{"top_n": NaN}\n')
    (lost / "3.json").write_bytes(b'{"top_n": 3, "note": "\\ud800"}\n')
    (lost / "10.json").write_bytes(b"")
    (lost / "99999999999999999999.json").write_bytes((lost / "1.json").read_bytes())
    all_lost = strategies / "all-lost"  # meta.json damaged and every version file too
    all_lost.mkdir()
    (all_lost / "meta.json").write_bytes(b'{"format": 1, "versions": [')
    (all_lost / "1.json").write_bytes(b"not json\n")
    (all_lost / "2.json").write_bytes(b'{"top_n": NaN}\n')
    (all_lost / "10.json").write_bytes(b"")
    (strategies / "all-lost-no-meta").mkdir()  # no meta.json, its one version file unreadable
    (strategies / "all-lost-no-meta" / "1.json").write_bytes(b"\xff\n")
    (strategies / "meta-only").mkdir()
    (strategies / "meta-only" / "meta.json").write_bytes(document({"format": 2, "id": "meta-only"}))
    no_name = {"format": 1, "id": "p-no-name", "codes": LISTED, "created_at": STAMP, "modified_at": STAMP}
    (home / "pools" / "p-no-name.json").write_bytes(document(no_name))
    (home / "pools" / "p-not-json.json").write_bytes(b"\x00\x01")
    pool = {"format": 1, "id": "p-codes-text", "name": "名单", "codes": "600010.SH", "created_at": STAMP}
    (home / "pools" / "p-codes-text.json").write_bytes(document(pool | {"modified_at": STAMP}))


def _damaged_cases(twin: Path) -> list[dict]:
    """What the App must answer in the damaged home: its twin's answers, or those with what only the App says."""
    groups = {  # the DIFFERENT_ANSWERS code of each: Python fails every inline one (saved_as reads meta-not-json)
        "meta_rebuilt": [
            {"saved": {"id": "meta-not-json"}},
            {"saved": {"id": "meta-no-versions"}},
            {"saved": {"id": "meta-n-float"}},
            {"saved": {"id": "version-lost", "n": 2}},
            {"saved": {"id": "version-not-json", "n": 1}},
            {"strategy": TWIN_SAME},
            {"strategy": _stocks(LISTED, "p-same")},
        ],
        "hash_mismatch": [
            {"saved": {"id": "version-not-json", "n": 2}},
            {"saved": {"id": "version-not-json"}},
            {"saved": {"id": "version-not-utf8"}},
        ],
        "unknown_pool": [
            {"strategy": _stocks(LISTED, "p-no-name")},
            {"strategy": _stocks(LISTED, "p-not-json")},
            {"strategy": _stocks(LISTED, "p-codes-text")},
        ],
    }
    found = []
    for code, bodies in groups.items():
        found += _cases("damaged", twin, [_validate(body) for body in bodies], differs=code)
    found += _cases("damaged", twin, [_validate({"saved": {"id": "meta-only"}})])  # no version: Python's answer
    newer = ErrorDetail(code="bad_file", message=NEWER, loc=["saved", "id"], hint=NEWER_HINT)
    found.append(
        {
            "home": "damaged",
            "operation": "strategy_validate",
            "body": json.dumps({"saved": {"id": "meta-newer"}}),
            "answer": error_body(usage([newer])).model_dump_json(),
            "differs": "bad_file",
        }
    )
    for id, numbers in (("all-lost", ["1", "2", "10"]), ("all-lost-no-meta", ["1"])):
        message = f"{id}: none of its version files can be read: {'、'.join(numbers)}"
        unreadable = ErrorDetail(code="hash_mismatch", message=message, loc=["saved"])
        row = {"home": "damaged", "operation": "strategy_validate", "body": json.dumps({"saved": {"id": id}})}
        found.append(row | {"answer": error_body(usage([unreadable])).model_dump_json(), "differs": "hash_mismatch"})
    for id, numbers in (("version-lost", ["2"]), ("versions-lost", ["2", "3", "10", "99999999999999999999"])):
        row = _cases("damaged", twin, [_validate({"saved": {"id": id}})], differs="meta_rebuilt")[0]
        answer = json.loads(row["answer"])
        versions = "、".join(numbers)
        params = {"count": len(numbers), "versions": versions}
        text = f"{len(numbers)} version files cannot be read and were left out: {versions}"
        answer["warnings"].insert(0, {"code": "version_unreadable", "text": text, "params": params})
        found.append(row | {"answer": json.dumps(answer, ensure_ascii=False, separators=(",", ":"))})
    return found


def _break_version(home: Path) -> None:
    """The current version's file cut short."""
    current = json.loads((home / "manifest.json").read_text("utf-8"))["current"]
    path = home / "versions" / f"{current}.json"
    path.write_bytes(path.read_bytes()[:40])


def _drop_securities(home: Path) -> None:
    """The current version's securities list gone."""
    for path in home.rglob("meta/securities.*.json"):
        path.unlink()
