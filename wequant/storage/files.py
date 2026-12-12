"""Runs, data versions and strategies as single files, to move between data roots: a run (.wqrun) and a version
(.wqver) as zip files whose bytes depend only on their content, strategies as a plain JSON file (S4.10) that the code
window and an agent read as they are."""

from __future__ import annotations

import datetime as dt
import io
import json
import re
import zipfile
from pathlib import Path

from wequant.canonical import canonical
from wequant.data.files import atomic_write
from wequant.data.store import Store, version_files, version_name
from wequant.runs.archive import Archive
from wequant.strategy.library import Library

RUN, VERSION, STRATEGY = ".wqrun", ".wqver", ".wqstrategy"  # a .wqstrategy (round 2) is read, never written (S4.10)
UNSAFE = re.compile(r'[<>:"/\\|?*\x00-\x1f]')  # characters some system refuses in a file name
DEVICES = {"CON", "PRN", "AUX", "NUL", *(f"COM{n}" for n in range(1, 10)), *(f"LPT{n}" for n in range(1, 10))}
EPOCH = (1980, 1, 1, 0, 0, 0)  # every entry's time, so the same content gives the same bytes


def export_run(archive: Archive, run_id: str, path: Path) -> int:
    """Write the run's archive files and its strategy (strategy.json) to path; its size."""
    files = archive.files(run_id)
    strategy = json.loads(files["run.json"])["inputs"]["description"]["strategy"]
    return _zip(path, files | {"strategy.json": canonical(strategy).encode() + b"\n"})


def import_run(archive: Archive, path: Path) -> tuple[str, bool]:
    """(the run's id, whether it was added) of the run in path; one archived with the same content is kept."""
    files = _unzip(path)
    files.pop("strategy.json", None)
    run_id = json.loads(files["run.json"])["id"]
    return run_id, archive.add(run_id, files)


def export_version(store: Store, version: int, path: Path) -> int:
    """Write the version's manifest and every file it reads to path; its size."""
    manifest = store.manifest(version)
    files = {entry["path"]: (store.home / entry["path"]).read_bytes() for entry in version_files(manifest)}
    return _zip(path, files | {"manifest.json": json.dumps(manifest, indent=1, ensure_ascii=False).encode()})


def import_version(store: Store, path: Path) -> int:
    """Add the version in path to the store as a new version, not the current one (reason version_import, its name
    then kept as a param); the new version."""
    files = _unzip(path)
    manifest = json.loads(files.pop("manifest.json"))
    return store.add(manifest, files, "version_import", {"name": version_name(manifest)})


def strategy_file(library: Library, ids: list[str], history: bool = False) -> bytes:
    """The strategy file of ids (S4.10): one strategy without history as itself, a strategy written as code as its text
    byte for byte; else an array of {name, mode, note, strategy, history}, history oldest first."""
    if len(ids) == 1 and not history:
        current = library.entry(ids[0]).current.n
        code = library.code(ids[0], current)
        if code is not None:
            return (code if code.endswith("\n") else code + "\n").encode("utf-8")
        return _json(written(library, ids[0], current))
    return _json([_wrapped(library, id, history) for id in ids])


def written(library: Library, id: str, n: int) -> object:
    """Version n of id as a strategy file writes it: the object its code reads as, else its form without the trees
    its formulas' text compiles to."""
    code = library.code(id, n)
    return json.loads(code) if code is not None else _without_trees(library.load(id, n)[2].form)


def strategy_file_name(names: list[str], history: bool, today: dt.date) -> str:
    """<name>.json for one strategy without history, else 策略-<today>.json."""
    stem = names[0] if len(names) == 1 and not history else f"策略-{today.isoformat()}"
    return f"{safe_name(stem)}.json"


def safe_name(stem: str) -> str:
    """stem as a file name every system takes: unsafe characters as _, no trailing dot or blank, no device name."""
    found = UNSAFE.sub("_", stem).rstrip(". ") or "策略"
    return f"_{found}" if found.split(".")[0].upper() in DEVICES else found


def _wrapped(library: Library, id: str, history: bool) -> dict:
    entry = library.entry(id)
    current = entry.current
    found = {"name": entry.name, "mode": library.mode(id, current.n)}
    found |= {"note": current.note} if current.note else {}
    found["strategy"] = written(library, id, current.n)
    earlier = [_noted(v.note, written(library, id, v.n)) for v in entry.versions[:-1]] if history else []
    return found | ({"history": earlier} if earlier else {})


def _noted(note: str | None, strategy: object) -> dict:
    return ({"note": note} if note else {}) | {"strategy": strategy}


def _without_trees(value: object) -> object:
    """value with the tree of each formula written as text left out."""
    if isinstance(value, dict):
        return {k: _without_trees(v) for k, v in value.items() if not (k == "tree" and "text" in value)}
    if isinstance(value, list):
        return [_without_trees(v) for v in value]
    return value


def _json(value: object) -> bytes:
    return (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def _zip(path: Path, files: dict[str, bytes]) -> int:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_STORED) as archive:
        for name in sorted(files):
            archive.writestr(zipfile.ZipInfo(name, date_time=EPOCH), files[name])
    atomic_write(Path(path), buffer.getvalue())
    return len(buffer.getvalue())


def _unzip(path: Path) -> dict[str, bytes]:
    with zipfile.ZipFile(Path(path)) as archive:
        return {name: archive.read(name) for name in archive.namelist()}
