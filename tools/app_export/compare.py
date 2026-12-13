"""Compare, cell by cell, what the Rust reader (crates/wq-store) reads from an App data directory with what the Python
panel reads from the WeQuant home it was exported from.

Run: python -m tools.app_export.compare --home H --app DIR [--cache C] [--work W] [--dump BIN] [--out FILE]

The Rust side is the dump example (built with cargo unless --dump names a binary); it writes each matrix as .npy into
--work, one at a time. Floats must be equal bit for bit (NaN equals NaN); integers and flags equal. Prices are compared
after the Rust reader turns 厘 back into yuan (v / 1000.0), as the panel does. Reads the home, writes only --work, the
panel cache (--cache) and --out.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import tempfile
import time
from collections.abc import Callable
from dataclasses import asdict, dataclass
from pathlib import Path

import numpy as np

from tools.app_export import appfmt
from tools.app_export.export import _grid
from wequant.data.store import Store
from wequant.panel import Panel, load_panel

REPO = Path(__file__).resolve().parents[2]


@dataclass
class Row:
    field: str
    python: str  # what it is compared with
    cells: int
    equal: int
    nan: int  # cells NaN on both sides (counted in equal)
    first: str  # the first differing cell, if any

    @property
    def ok(self) -> bool:
        return self.equal == self.cells


def same(rust: np.ndarray, python: np.ndarray) -> tuple[int, int, np.ndarray]:
    """(equal cells, NaN-on-both cells, mask of differing cells): bit for bit, NaN equal to NaN."""
    if rust.shape != python.shape:
        raise ValueError(f"shapes differ: Rust {rust.shape}, Python {python.shape}")
    if rust.dtype.kind == "f" or python.dtype.kind == "f":
        a, b = np.asarray(rust, dtype=np.float64), np.asarray(python, dtype=np.float64)
        nan = np.isnan(a) & np.isnan(b)
        eq = (a.view(np.uint64) == b.view(np.uint64)) | nan
        return int(eq.sum()), int(nan.sum()), ~eq
    eq = np.asarray(rust) == np.asarray(python)
    return int(eq.sum()), 0, ~eq


class Dump:
    """The Rust reader's matrices, through the dump example."""

    def __init__(self, app: Path, work: Path, binary: Path | None) -> None:
        self.app, self.work = app, work
        if binary is None:
            subprocess.run(
                ["cargo", "build", "--release", "-q", "-p", "wq-store", "--example", "dump"], cwd=REPO, check=True
            )
            binary = REPO / "target" / "release" / "examples" / "dump"
        self.binary = binary
        self.seconds: dict[str, float] = {}

    def __call__(self, item: str, stem: str) -> np.ndarray:
        began = time.perf_counter()
        subprocess.run([str(self.binary), str(self.app), str(self.work), item], check=True)
        self.seconds[item] = round(time.perf_counter() - began, 2)
        path = self.work / f"{stem}.npy"
        found = np.load(path)
        path.unlink()
        return found


def compare(home: Path, app: Path, cache: Path, work: Path, binary: Path | None) -> tuple[list[Row], dict]:
    began = time.perf_counter()
    panel = load_panel(store=Store(home), cache_dir=cache)
    dump = Dump(app, work, binary)
    calendar = dump("axes", "calendar")  # also writes vectors.json
    vectors = json.loads((work / "vectors.json").read_text("utf-8"))
    rows: list[Row] = []

    def check(field: str, python: str, rust: np.ndarray, expected: np.ndarray) -> None:
        equal, nan, differ = same(rust, expected)
        first = ""
        if differ.any():
            at = tuple(int(i) for i in np.argwhere(differ)[0])
            where = f"{panel.dates[at[0]]} {panel.codes[at[1]]}" if len(at) == 2 else str(at)
            first = f"{where}: Rust {rust[at]!r}, Python {expected[at]!r}"
        rows.append(Row(field, python, int(differ.size), equal, nan, first))

    check("calendar", "panel.dates", calendar, appfmt.days(panel.dates))
    axis = vectors["codes"]
    column = {code: j for j, code in enumerate(axis)}
    missing = [code for code in panel.codes if code not in column]
    if missing:
        raise ValueError(f"codes of the panel not on the App axis: {missing[:5]}")
    take = np.array([column[code] for code in panel.codes])
    extra = np.setdiff1d(np.arange(len(axis)), take)  # axis codes this version does not hold

    def on_panel(matrix: np.ndarray) -> np.ndarray:
        return matrix[:, take]

    for name in ("boards", "exchanges", "named", "list_days_bound", "delisting_days"):
        rust = np.asarray([vectors[name][j] for j in take])
        check(name, f"panel.{name}", rust, np.asarray(getattr(panel, name)))
    grids: list[tuple[str, str, str, Callable[[], np.ndarray]]] = [
        *[
            (f"{f} (yuan)", f"yuan:{f}", f"yuan-{f}", lambda f=f: panel.raw(f))
            for f in ("open", "high", "low", "close", "preclose")
        ],
        ("volume (shares)", "shares", "shares-volume", lambda: panel.raw("volume")),
        ("amount", "raw:amount", "raw-amount", lambda: panel.raw("amount")),
        ("factor", "factor", "factor", lambda: panel.factor),
        ("status", "raw:status", "raw-status", lambda: panel.status),
        ("st", "raw:st", "raw-st", lambda: np.asarray(panel._src.array("st"))),
        ("list_days", "raw:list_days", "raw-list_days", lambda: panel.list_days),
        ("delisting", "raw:delisting", "raw-delisting", lambda: panel.delisting),
        ("limit_up (yuan)", "limit:up", "limit-up", lambda: panel.limit_up_price),
        ("limit_down (yuan)", "limit:down", "limit-down", lambda: panel.limit_down_price),
        *[(f"member {i}", f"member:{i}", f"member-{i}", lambda i=i: panel.member(i)) for i in vectors["indexes"]],
    ]
    python_names = {
        "factor": "panel.factor",
        "status": "panel.status",
        "st": "panel st grid",
        "list_days": "panel.list_days",
        "delisting": "panel.delisting",
        "limit_up (yuan)": "panel.limit_up_price",
        "limit_down (yuan)": "panel.limit_down_price",
    }
    for field, item, stem, python in grids:
        rust = dump(item, stem)
        described = python_names.get(
            field, f"panel.member({field[7:]})" if field.startswith("member") else f"panel.raw({field.split()[0]!r})"
        )
        check(field, described, on_panel(rust), python())
        if field == "st":
            check("st flag", "panel.st", on_panel(rust) == 1, panel.st)
            check("st_known", "panel.st_known", on_panel(rust) != -1, panel.st_known)
    for code in vectors["index_codes"]:
        check(
            f"index_close {code}",
            f"panel.index_close({code!r})",
            dump(f"index_close:{code}", f"index_close-{code}"),
            panel.index_close(code),
        )
    # Fields the panel does not read: against the store's tables, placed as the exporter places them.
    for name in ("tradestatus", "turn", "limit_state"):
        rust = dump(f"raw:{name}", f"raw-{name}")
        check(name, f"store ({name})", on_panel(rust), _grid(panel._src, appfmt.FIELD[name]))
    # Raw grids: the codes the version does not hold read as the field's fill.
    if extra.size:
        for field in appfmt.FIELDS:
            rust = dump(f"raw:{field.name}", f"raw-{field.name}")[:, extra]
            check(f"{field.name} of codes not held", "fill", rust, np.full_like(rust, field.fill))
    (work / "vectors.json").unlink(missing_ok=True)
    return rows, {
        "seconds": round(time.perf_counter() - began, 1),
        "dump_seconds": dump.seconds,
        "panel": _shape(panel),
    }


def _shape(panel: Panel) -> dict:
    return {
        "days": len(panel.dates),
        "codes": len(panel.codes),
        "first": str(panel.dates[0]),
        "last": str(panel.dates[-1]),
    }


def table(rows: list[Row]) -> str:
    lines = ["| field | Python | cells | equal | NaN both | result |", "| --- | --- | ---: | ---: | ---: | --- |"]
    for r in rows:
        result = "bit for bit" if r.ok else f"{r.cells - r.equal} differ; first {r.first}"
        lines.append(f"| {r.field} | {r.python} | {r.cells:,} | {r.equal:,} | {r.nan:,} | {result} |")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.compare", description=__doc__.splitlines()[0])
    parser.add_argument("--home", type=Path, required=True)
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--cache", type=Path, help="panel cache folder (default: a temporary one)")
    parser.add_argument("--work", type=Path, help="folder for the Rust reader's .npy files (default: a temporary one)")
    parser.add_argument("--dump", type=Path, help="the built dump example (default: cargo build)")
    parser.add_argument("--out", type=Path, help="write the rows as JSON here")
    args = parser.parse_args(argv)
    with tempfile.TemporaryDirectory(prefix="app-compare-", ignore_cleanup_errors=True) as scratch:
        cache = args.cache or Path(scratch) / "cache"
        work = args.work or Path(scratch) / "work"
        work.mkdir(parents=True, exist_ok=True)
        rows, info = compare(args.home, args.app, cache, work, args.dump)
    print(table(rows))
    print(json.dumps(info))
    if args.out:
        args.out.write_text(
            json.dumps({"rows": [asdict(r) for r in rows], **info}, indent=1, ensure_ascii=False), "utf-8"
        )
    return 0 if all(r.ok for r in rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
