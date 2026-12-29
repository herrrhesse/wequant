"""The strategies and stock pools a user saved in a WeQuant home, copied into an App directory: both versions keep them
in the same files (docs/app-format.md), so each is copied byte for byte, one that does not read too. What the App makes
of the copies is asked of the App itself. An export takes them along; this command does it alone, into a directory
exported before.

Run: python -m tools.app_export.library --home H --app DIR [--wq PROGRAM]

Only reads the home. What the App has under the same id with other contents stays as it is, and is named.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path

from tools.app_export import appfmt
from wequant.data.files import check_inside, read_bytes

STRATEGIES, POOLS = "strategies", "pools"
KINDS = {STRATEGIES: "策略", POOLS: "股票池"}
META = "meta.json"
WHOLE = "整个文件夹"
WQ = Path(__file__).resolve().parents[2] / "target" / "debug" / ("wq.exe" if os.name == "nt" else "wq")


def put(home: Path, app: Path, wq: Path | None = None) -> dict:
    """Copy home's strategies and pools into app, whose write lock the caller holds: which were, which were there, which
    stay behind, what the program wq does not read of those the App has now (None: not asked), and all of it in
    words."""
    found = {folder: _copied(app, home / folder, app / folder) for folder in KINDS}
    asked, unreadable = _unreadable(app, found, wq)
    found["unreadable"] = unreadable
    return found | {"said": _said(found, asked)}


def _copied(app: Path, source: Path, target: Path) -> dict:
    """What became of each strategy or pool of source: their names by id, None where that does not read."""
    found = {"copied": {}, "there": {}, "differ": {}, "closed": {}}
    try:
        paths = sorted(source.iterdir()) if source.is_dir() else []
    except OSError:
        return found | {"closed": {WHOLE: None}}
    for path in paths:
        if path.name.startswith("."):
            continue
        id = path.name.removesuffix(".json")
        try:
            check_inside(app, [target / path.name])
            given = _files(path)
            if not given:  # a folder with a lock alone, which a failed save may leave
                continue
            lacking = _lacking(given, _files(target / path.name))
            if lacking:
                _write(app, path, target / path.name, lacking)
            state = "differ" if lacking is None else "copied" if lacking else "there"
            found[state][id] = _name(given)
        except OSError:  # another program has it open, this user may not read it or write there, the disk is full
            found["closed"][id] = None
    return found


def _write(app: Path, source: Path, target: Path, files: dict[str, bytes]) -> None:
    """Those files of a strategy or pool, with the times they have: they tell when a version without an entry in
    meta.json was saved. That one comes last, as in a save (_lacking)."""
    folder = source.is_dir()
    for name in sorted(files, key=lambda name: name == META):
        time = (source / name if folder else source).stat().st_mtime_ns
        copy = target / name if folder else target
        appfmt.write_atomic(app, copy, files[name])
        os.utime(copy, ns=(time, time))


def _files(path: Path) -> dict[str, bytes]:
    """The files of a strategy's folder, or the pool's one, by name; not its lock, nor what a save is writing."""
    if not path.is_dir():
        return {path.name: read_bytes(path)} if path.exists() else {}
    meta = path / META  # read first: a save writes it last, so what it lists is there
    found = {META: read_bytes(meta)} if meta.exists() else {}
    others = [file for file in path.iterdir() if file.is_file() and not file.name.startswith(".") and file != meta]
    return found | {file.name: read_bytes(file) for file in others}


def _lacking(given: dict[str, bytes], there: dict[str, bytes]) -> dict[str, bytes] | None:
    """The files of given that the App lacks, or None where the two differ. The App may have renamed a strategy and
    saved versions of its own since. Without a meta.json its copy was cut short, and is finished."""
    if META not in there and there.items() <= given.items():
        return {name: data for name, data in given.items() if name not in there}
    same = all(there.get(name) == data for name, data in given.items() if name != META)
    return {} if same else None


def _name(files: dict[str, bytes]) -> str | None:
    """The name the user gave a strategy or pool; None where it does not read."""
    try:
        name = json.loads(files.get(META) or next(iter(files.values()), b""))["name"]
    except (ValueError, KeyError, TypeError, RecursionError):
        return None
    return name if isinstance(name, str) else None


def _unreadable(app: Path, found: dict, wq: Path | None) -> tuple[bool, list[str]]:
    """Whether wq answered, and what it does not read of the copies, those of an earlier export too, in its words."""
    if wq is None:
        return False, []
    try:
        pools = _ask(wq, app, "pools_list")
    except (OSError, ValueError):  # no such program, or none that answers
        return False, []
    strategies, copies = (sorted((of["copied"] | of["there"]).items()) for of in (found[STRATEGIES], found[POOLS]))
    said = [_called(STRATEGIES, id, name) + why for id, name in strategies for why in _of_strategy(wq, app, id)]
    if "rows" not in pools:
        return True, said + [f"{_called(POOLS, WHOLE, None)}：{_why(pools)}"]
    why = {pool["file"].removesuffix(".json"): pool["hint"] for pool in pools.get("unreadable", [])}
    return True, said + [f"{_called(POOLS, id, name)}：{why[id]}" for id, name in copies if id in why]


def _of_strategy(wq: Path, app: Path, id: str) -> list[str]:
    """Which versions of a strategy wq does not open, and why; without a version, the strategy itself."""

    def ask(operation: str, **request) -> dict:
        try:
            return _ask(wq, app, operation, id=id, **request)
        except ValueError:  # it answered before: it fails on this one alone
            return {"message": "wq 没有回答", "detail": []}

    answer = ask("strategy_versions")
    if "rows" not in answer:
        return [f"：{_why(answer)}"]
    opened = {row["n"]: ask("strategy_show", n=row["n"]) for row in answer["rows"]}
    why = {n: _why(shown) for n, shown in opened.items() if "detail" in shown}
    why |= {version["n"]: version["hint"] for version in answer.get("unreadable", [])}
    return [f"第 {n} 版：{why[n]}" for n in sorted(why)]


def _why(refusal: dict) -> str:
    """The hint of a refusal; its message where it has none, as an error inside the App."""
    hints = [detail["hint"] for detail in refusal["detail"] if detail["hint"]]
    return hints[0] if hints else f"打不开（{refusal['message']}）"


def _ask(wq: Path, app: Path, operation: str, **request) -> dict:
    """The App's answer about the App directory: a result, or a refusal."""
    command = [str(wq), "op", operation, "--home", str(app)]
    done = subprocess.run(command, input=json.dumps(request), capture_output=True, encoding="utf-8", check=False)
    return json.loads(done.stdout)


def _called(folder: str, id: str, name: str | None) -> str:
    return f"{KINDS[folder]}“{name}”（{id}）" if name else f"{KINDS[folder]}（{id}）"


def _said(found: dict, asked: bool) -> str:
    names = {
        state: [_called(folder, id, name) for folder in KINDS for id, name in found[folder][state].items()]
        for state in ("differ", "closed")
    }
    kinds = [(KINDS[folder], found[folder]) for folder in KINDS]
    said = ["带了 " + "、".join(f"{len(of['copied'])} 个{kind}" for kind, of in kinds) + "。"]
    if any(of["there"] for _, of in kinds):
        said.append("、".join(f"{len(of['there'])} 个{kind}" for kind, of in kinds) + "那里已经有了，没有动。")
    if names["differ"]:
        said.append(f"没有带，因为桌面版里有编号相同、内容不同的：{'、'.join(names['differ'])}。")
        said.append("两边都想留着，请先在 Python 版里把它另存成别的名字，再导出一次。")
    if names["closed"]:
        said.append(f"没有带成，因为系统现在不让读，或者写不进去：{'、'.join(names['closed'])}。")
    if found["unreadable"]:
        said.append(f"原样留在桌面版的数据目录里，但是桌面版读不出来：{'；'.join(found['unreadable'])}。")
    if not asked and any(of["copied"] or of["there"] for _, of in kinds):
        said.append("没有核对桌面版能不能读：没有编译好的 wq，或者它没有回答；可以用 --wq 指定。")
    return "".join(said)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.library", description=__doc__.split("\n\n")[0])
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home to read (never written)")
    parser.add_argument("--app", type=Path, required=True, help="an App data directory, exported before")
    parser.add_argument("--wq", type=Path, default=WQ, help="the App's command, which reads the copies to check them")
    args = parser.parse_args(argv)
    try:
        with appfmt.writing(args.app):
            print(put(args.home, args.app, args.wq)["said"])
    except ValueError as error:
        parser.error(f"--app is no App data directory this version writes: {error}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
