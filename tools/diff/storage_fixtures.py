"""The data root's settings (settings_show, settings_update) and what its data takes on disk (storage_usage,
storage_cleanup's preview) in the library fixture (tools.diff.library_fixtures). A clean-up that deletes is tested in
Rust alone (crates/wq-service/tests/storage.rs), as the App keeps other versions and files than Python.

The App reads and writes the settings file otherwise where its answers and files are given by hand here
(app_only::DIFFERENT_ANSWERS, bad_file).
"""

from __future__ import annotations

import json
import math
from pathlib import Path

from tools.diff.library_writes import Sequence, Step, _refused

RUN = "0123456789abcdef"
# What only Python uses, each value another than its default.
PYTHON_S = {"keep_versions": 7, "version_in_use": 2, "pinned_versions": [1, 2]}
NOT_CHANGED = "App 固定保留当前、上一、候选、可靠这几个版本，不能改个数"
KEEPS = "keep_versions is no setting of the App, which keeps the current, previous, candidate and reliable version"
DEFAULTS = {"runs_limit_gb": 2.0, "keep_versions": 5, "version_in_use": None, "pinned_versions": [], "pinned_runs": []}
# Files that are no JSON object, by what is wrong.
DAMAGED = {
    "empty": b"",
    "cut short": b'{\n "runs_limit_gb": 3,\n "pinned_',
    "a list": b"[1]",
    "a byte order mark": b"\xef\xbb\xbf{}",
    "not UTF-8": b'{"runs_limit_gb": "\xff"}',
    "Windows lines": b'{\r\n "runs_limit_gb" 3\r\n}',
    "old Mac lines": b'{\r "runs_limit_gb" 3\r}',
}


def settings(home: Path) -> Path:
    """A data root with settings and no data."""
    home.mkdir()
    values = {"runs_limit_gb": 0.5, "pinned_runs": [RUN], "colour": "red"} | PYTHON_S
    (home / "settings.json").write_text(json.dumps(values), "utf-8")
    return home


def keep_one(home: Path) -> None:
    """Settings by which Python keeps the current version only; the App keeps the previous one too."""
    (home / "settings.json").write_text(json.dumps({"runs_limit_gb": 1000, "keep_versions": 1}), "utf-8")


def asked() -> list[tuple[str, dict]]:
    return [("settings_show", {}), ("storage_usage", {}), ("storage_cleanup", {"dry_run": True})]


def sequences() -> list[Sequence]:
    return [
        *_limits(),
        *_beside_others(),
        *_written_twice(),
        *_unknown(),
        *_wrong_values(),
        *_too_large(),
        *_over_damage(),
        _no_setting(),
    ]


SHOW = Step("settings_show", {})
PYTHON_S_FILE = {".lock": None}  # settings.json as Python leaves it; the App cleans up nothing, so takes no data lock


def _update(differs: str | None = None, answer: str | None = None, **request: object) -> Step:
    return Step("settings_update", request, differs, answer)


def _text(**values: object) -> bytes:
    return (json.dumps(values, indent=1) + "\n").encode()


def _left(**values: object) -> dict[str, bytes | None]:
    """settings.json with these values and the other settings' defaults, as the App leaves it, and its lock."""
    return {"settings.json": _text(**DEFAULTS | values), ".settings.lock": b"", ".lock": None}


def _out(limit: float, *problems: str) -> str:
    """The App's answer without a pinned run."""
    fields = {"runs_limit_gb": limit, "keep_versions": None, "version_in_use": None, "pinned_versions": []}
    return json.dumps(fields | {"pinned_runs": [], "problems": problems}, ensure_ascii=False, separators=(",", ":"))


def _limits() -> list[Sequence]:
    limits = (3.5, 3, "4", True, 1e-9, 1e300)
    found = [Sequence(f"a limit of {n!r}", [_update(runs_limit_gb=n), SHOW], after=PYTHON_S_FILE) for n in limits]
    steps = [_update(runs_limit_gb=n) for n in (0, -1, "x", [], None)]
    found.append(Sequence("limits refused, and none", [*steps, SHOW], after=PYTHON_S_FILE))
    steps = [_update(runs_limit_gb=3), _update(runs_limit_gb=1), _update(), SHOW]
    return [*found, Sequence("a limit changed again", steps, after=PYTHON_S_FILE)]


def _beside_others() -> list[Sequence]:
    """An integer limit, runs pinned and what only Python uses, in no order: the file is Python's, byte for byte."""
    before = {"settings.json": json.dumps({"pinned_runs": [RUN], **PYTHON_S, "runs_limit_gb": 3}).encode()}
    return [
        Sequence(f"other settings stay, {change}", [SHOW, _update(**change), SHOW], before, after=PYTHON_S_FILE)
        for change in ({}, {"runs_limit_gb": 1.5})
    ]


def _written_twice() -> list[Sequence]:
    """The last of a setting written twice counts, in the place of the first; the file is Python's, byte for byte."""
    twice = f'{{"runs_limit_gb": 3, "pinned_runs": ["{RUN}"], "runs_limit_gb": 4.5, "pinned_runs": []}}'
    bad_first = '{"runs_limit_gb": 0, "keep_versions": 0, "runs_limit_gb": 4.5, "keep_versions": 7}'
    return [
        Sequence(
            f"settings written twice, {name}", [SHOW, _update(), SHOW], {"settings.json": text}, after=PYTHON_S_FILE
        )
        for name, text in {"both right": twice.encode(), "the first wrong": bad_first.encode()}.items()
    ]


def _unknown() -> list[Sequence]:
    """What is no setting stays as it was written, however that is; Python drops it."""
    later = '"later": {\n  "名": "\\u4e2d文",\n  "n": [1.50, 1E3, 123456789012345678901234567890, null, {}]\n }'
    colour, again = '"colour":"red"', '"colour" : { "a":\t[ ] }'
    ours = json.dumps(DEFAULTS | {"runs_limit_gb": 4.5, "pinned_runs": [RUN]}, indent=1).removesuffix("\n}")
    before = f'{{\n {later},\n "pinned_runs": ["{RUN}"], {colour},\r\n "runs_limit_gb": 3,{again}}}'
    after = f"{ours},\n {later},\n {colour},\n {again}\n}}\n"
    problems = [f"{key} is not a setting; it is ignored" for key in ("later", "colour")]
    answer = json.loads(_out(4.5, *problems)) | {"pinned_runs": [RUN]}
    set_it = _update("bad_file", json.dumps(answer, separators=(",", ":")), runs_limit_gb=4.5)
    left = {"settings.json": after.encode(), ".settings.lock": b"", ".lock": None}
    return [
        Sequence("what is no setting stays", [SHOW, set_it], {"settings.json": before.encode()}, after=left),
        Sequence("what is no setting stays again", [SHOW, set_it], {"settings.json": after.encode()}, after=left),
    ]


def _wrong_values() -> list[Sequence]:
    """Both read a wrong value as the default; writing, Python replaces every one, the App the one being set."""
    limits = [("3", "'3'"), (0, "0"), (-1.5, "-1.5"), (True, "True"), (None, "None"), (math.nan, "nan"), ([1], "[1]")]
    others = (["x"], [RUN, 5], [RUN.upper()], [RUN[:-1]], [RUN + "0"], [RUN[:-1] + "g"], RUN, {RUN: 1})
    found = []
    for value, shown in limits:
        before, problem = {"settings.json": _text(runs_limit_gb=value)}, _not_above_0(shown)
        steps = [SHOW, _update("bad_file", _out(2.0, problem))]
        found.append(Sequence(f"a limit of {shown} stays", steps, before, after=_left(runs_limit_gb=value)))
        steps = [_update(runs_limit_gb=2.5), SHOW]
        found.append(Sequence(f"a limit of {shown} is set", steps, before, after=PYTHON_S_FILE))
    for value in others:
        before = {"settings.json": _text(pinned_runs=value)}
        problem = f"pinned_runs = {value!r} is not a list of run ids; it reads as ()"
        steps = [SHOW, _update("bad_file", _out(2.5, problem), runs_limit_gb=2.5)]
        after = _left(runs_limit_gb=2.5, pinned_runs=value)
        found.append(Sequence(f"pinned runs {value!r} stay", steps, before, after=after))
    wrong = {"keep_versions": 0, "version_in_use": "x", "pinned_versions": [0]}
    steps = [Step("settings_show", {}, "bad_file", _out(2.0)), _update("bad_file", _out(2.5), runs_limit_gb=2.5)]
    after = _left(runs_limit_gb=2.5, **wrong)
    return [*found, Sequence("what only Python uses, wrong", steps, {"settings.json": _text(**wrong)}, after=after)]


def _not_above_0(shown: str) -> str:
    return f"runs_limit_gb = {shown} is not a number above 0; it reads as 2.0"


def _too_large() -> list[Sequence]:
    """Python takes these as numbers above 0 and fails (INTERNAL) answering with them."""
    found = []
    for value, shown in [(math.inf, "inf"), (10**400, "1" + "0" * 400)]:
        answer = _out(2.0, f"runs_limit_gb = {shown} is too large; it reads as 2.0")
        steps = [Step("settings_show", {}, "bad_file", answer), _update("bad_file", answer)]
        before = {"settings.json": _text(runs_limit_gb=value)}
        found.append(Sequence(f"a limit of {shown[:4]}", steps, before, after=_left(runs_limit_gb=value)))
    return found


def _over_damage() -> list[Sequence]:
    """Python writes over a file that is no JSON object, the App keeps it."""
    found = []
    for name, data in DAMAGED.items():
        steps = [SHOW, _update(runs_limit_gb=3), SHOW]
        after = PYTHON_S_FILE | {"settings.damaged-1.json": data}
        found.append(Sequence(f"settings saved over {name}", steps, {"settings.json": data}, after=after))
    before = {"settings.json": b"{", "settings.damaged-1.json": b"an earlier one"}
    after = PYTHON_S_FILE | {"settings.damaged-2.json": b"{"}
    steps = [_update(runs_limit_gb=3)]
    return [*found, Sequence("settings saved over a second damaged file", steps, before, after=after)]


def _no_setting() -> Sequence:
    answer = _refused("not_a_setting", KEEPS, ["keep_versions"], NOT_CHANGED)
    steps = [
        _update("not_a_setting", answer, **body)
        for body in ({"keep_versions": 3}, {"keep_versions": 3, "runs_limit_gb": 1})
    ]
    return Sequence("a number of versions to keep", [*steps, _update(keep_versions=0), SHOW])
