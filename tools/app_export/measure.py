"""Disk use of an App data directory by field and year, what blocks holding only the codes with data that year would
take instead, and how long opening and reading it takes, cold (page cache emptied for its files) and warm.

Run: python -m tools.app_export.measure --app DIR [--bench BIN] [--home H --cache C] [--out FILE]

Cold runs drop the directory's files from the page cache with posix_fadvise(DONTNEED) (Linux, no root needed) and
check with fincore that they are out. With --home and --cache, the Python panel is timed the same way for reference.
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

import numpy as np

from tools.app_export import appfmt

REPO = Path(__file__).resolve().parents[2]
MB = 1e6


def sizes(app: Path) -> dict:
    """Per field and year: rows, cols, bytes; and with only the columns holding data that year (their column numbers
    stored as u32 beside them), the bytes that layout would take."""
    manifest = appfmt.read_manifest(app)
    doc = appfmt.read_version(app, manifest["current"])
    out = {}
    for name, grid in doc["grid"].items():
        field = appfmt.FIELD[name]
        dtype = appfmt.DTYPES[field.dtype][1]
        out[name] = {}
        for block in grid["blocks"]:
            r, c = block["rows"], block["cols"]
            active = 0
            if c:
                data = np.memmap(app / block["path"], dtype, "r", appfmt.HEADER, (c, r))
                fill = np.isnan(data) if field.dtype == "f64" else data == field.fill
                active = int((~fill.all(axis=1)).sum())
            out[name][block["year"]] = {
                "rows": r,
                "cols": c,
                "active": active,
                "bytes": block["bytes"],
                "sparse_bytes": appfmt.HEADER + r * active * dtype.itemsize + 4 * active,
            }
    whole = sum(e["bytes"] for e in doc["files"].values())
    return {"codes": doc["codes"], "days": doc["calendar"]["days"], "grid": out, "other_files": whole}


def files(root: Path) -> list[Path]:
    return [p for p in root.rglob("*") if p.is_file()]


def evict(paths: list[Path]) -> int:
    """Drop the files from the page cache; the bytes fincore still finds cached."""
    for path in paths:
        fd = os.open(path, os.O_RDONLY)
        try:
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        finally:
            os.close(fd)
    cached = 0
    for start in range(0, len(paths), 500):
        found = subprocess.run(
            ["fincore", "--bytes", "--noheadings", "--raw", "-o", "RES", *map(str, paths[start : start + 500])],
            capture_output=True,
            text=True,
            check=True,
        )
        cached += sum(int(line) for line in found.stdout.split())
    return cached


def _runs(command: list[str], paths: list[Path], cold: int, warm: int) -> dict:
    """cold runs, each after dropping paths from the page cache, then warm runs; each in a new process."""
    left, colds = 0, []
    for _ in range(cold):
        left = max(left, evict(paths))
        colds.append(json.loads(subprocess.run(command, capture_output=True, text=True, check=True).stdout))
    warms = [
        json.loads(subprocess.run(command, capture_output=True, text=True, check=True).stdout) for _ in range(warm)
    ]
    return {"cached_after_eviction": left, "cold": colds, "warm": warms}


def bench(app: Path, binary: Path) -> dict:
    return _runs([str(binary), str(app)], files(app), cold=5, warm=5)


PANEL_SCRIPT = """
import json, sys, time
import numpy as np
from pathlib import Path
from wequant.data.store import Store
from wequant.panel import RAW_FIELDS, load_panel
t = time.perf_counter(); panel = load_panel(store=Store(Path(sys.argv[1])), cache_dir=Path(sys.argv[2])); opened = time.perf_counter() - t
t = time.perf_counter(); first = float(panel.raw("close")[-1, 0]); first_s = time.perf_counter() - t
t = time.perf_counter(); close = np.array(panel.raw("close")); close_s = time.perf_counter() - t
t = time.perf_counter()
arrays = [np.array(panel.raw(f)) for f in RAW_FIELDS]
arrays += [np.array(a) for a in (panel.factor, panel.status, panel.list_days, panel.delisting, panel.limit_up_price, panel.limit_down_price)]
every = time.perf_counter() - t
print(json.dumps({"load_panel_ms": opened * 1e3, "first_cell_ms": first_s * 1e3, "close_copy_ms": close_s * 1e3, "fields_copy_ms": every * 1e3, "fields": len(arrays)}))
"""


def panel_bench(home: Path, cache: Path) -> dict:
    """The Python panel over its own cache for reference, each run in a new process: load_panel, the first cell of
    raw('close'), and copying out 13 full matrices (the 7 raw fields, factor, status, list_days, delisting and the
    two limit prices: float64 in the cache); cold after dropping the cache's files from the page cache."""
    run = [sys.executable, "-c", PANEL_SCRIPT, str(home), str(cache)]
    subprocess.run(run, capture_output=True, check=True)  # builds whatever the cache lacks
    return _runs(run, files(cache), cold=3, warm=3)


def tables(found: dict) -> str:
    grid = found["grid"]
    years = sorted({y for blocks in grid.values() for y in blocks})
    lines = ["| field | type | MB | MB, only codes with data that year | saved |", "| --- | --- | ---: | ---: | ---: |"]
    total = sparse = 0
    for name, blocks in grid.items():
        b = sum(e["bytes"] for e in blocks.values())
        s = sum(e["sparse_bytes"] for e in blocks.values())
        total, sparse = total + b, sparse + s
        lines.append(
            f"| {name} | {appfmt.FIELD[name].dtype} | {b / MB:.1f} | {s / MB:.1f} | {1 - s / b if b else 0:.0%} |"
        )
    lines.append(f"| all grids | | {total / MB:.1f} | {sparse / MB:.1f} | {1 - sparse / total:.0%} |")
    lines.append(f"| other files | | {found['other_files'] / MB:.1f} | | |")
    lines += [
        "",
        "| year | days | codes in block (close) | codes with data | all grids MB | i32 price field MB | sparse MB |",
    ]
    lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for y in years:
        close = grid["close"][y]
        b = sum(blocks[y]["bytes"] for blocks in grid.values())
        s = sum(blocks[y]["sparse_bytes"] for blocks in grid.values())
        lines.append(
            f"| {y} | {close['rows']} | {close['cols']} | {close['active']} | {b / MB:.1f} | {close['bytes'] / MB:.2f} | {s / MB:.1f} |"
        )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.measure", description=__doc__.splitlines()[0])
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--bench", type=Path, help="the built bench_open example (default: cargo build)")
    parser.add_argument("--home", type=Path, help="with --cache: time the Python panel too")
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--out", type=Path, help="write everything as JSON here")
    args = parser.parse_args(argv)
    binary = args.bench
    if binary is None:
        subprocess.run(
            ["cargo", "build", "--release", "-q", "-p", "wq-store", "--example", "bench_open"], cwd=REPO, check=True
        )
        binary = REPO / "target" / "release" / "examples" / "bench_open"
    began = time.perf_counter()
    found = {"sizes": sizes(args.app)}
    print(tables(found["sizes"]))
    found["rust"] = bench(args.app, binary)
    for kind in ("cold", "warm"):
        runs = found["rust"][kind]
        print(kind, {k: statistics.median(r[k] for r in runs) for k in ("open_ms", "first_cell_ms", "total_ms")})
    if args.home and args.cache:
        found["python"] = panel_bench(args.home, args.cache)
        for kind in ("cold", "warm"):
            runs = found["python"][kind]
            print("python", kind, {k: round(statistics.median(r[k] for r in runs), 2) for k in runs[0]})
    found["seconds"] = round(time.perf_counter() - began, 1)
    if args.out:
        args.out.write_text(json.dumps(found, indent=1), "utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
