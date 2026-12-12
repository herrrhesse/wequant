"""The Rust test fixture crates/wq-store/tests/fixtures/demo-small: six weeks of four demo stocks across a year end,
exported to the App format, and expected.json, the Python panel's values over the same days and codes.

Run: python -m tools.app_export.fixture [--out DIR]

Synthetic data only (tools/demo_home, seed 7). The days hold a bonus issue (000071.SZ), a dropped bar that reads as
missing (000081.SZ), an ST stock (000031.SZ) and index membership. The same code writes the same data files; only
versions/1.json's source names the commit that wrote it.
"""

from __future__ import annotations

import argparse
import json
import shutil
import struct
import tempfile
from pathlib import Path

import numpy as np

from tools import demo_home
from tools.app_export import appfmt
from tools.app_export.export import _grid, export
from wequant.data.store import Store
from wequant.panel import load_panel

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "crates" / "wq-store" / "tests" / "fixtures" / "demo-small"
CODES = ["000031.SZ", "000071.SZ", "000081.SZ", "600030.SH"]
START, END = "2023-12-11", "2024-01-19"
STAMP = "2026-01-01T00:00:00+00:00"
KEPT = ("manifest.json", "versions", "axis", "grid", "meta", "issues")  # not .lock, tmp or readers


def bits(values: np.ndarray) -> list[str]:
    """float64 cells, column by column, as 16 hex digits of their bits."""
    data = np.asarray(values, dtype=np.float64).ravel(order="F")
    return [f"{struct.unpack('<Q', struct.pack('<d', float(v)))[0]:016x}" for v in data]


def ints(values: np.ndarray) -> list[int]:
    return [int(v) for v in np.asarray(values).ravel(order="F")]


def build(out: Path) -> None:
    """Write the fixture into out (replaced)."""
    with tempfile.TemporaryDirectory(prefix="wq-fixture-") as scratch:
        scratch = Path(scratch)
        home, cache, app = scratch / "home", scratch / "cache", scratch / "app"
        demo_home.build(home)
        export(home, app, cache=cache, codes=CODES, start=START, end=END, created_at=STAMP)
        panel = load_panel(START, END, CODES, store=Store(home), cache_dir=cache)
        rows = slice(panel.calendar_offset, panel.calendar_offset + len(panel.dates))
        cols = np.searchsorted(np.asarray(panel._src.array("codes")), panel.codes)
        stored = {
            name: np.asarray(_grid(panel._src, appfmt.FIELD[name]))[rows][:, cols]
            for name in ("tradestatus", "limit_state")
        }
        floats = {f: panel.raw(f) for f in ("open", "high", "low", "close", "preclose", "volume", "amount")}
        floats |= {"factor": panel.factor, "limit_up": panel.limit_up_price, "limit_down": panel.limit_down_price}
        floats |= {f"index_close:{c}": panel.index_close(c) for c in ("000300.SH",)}
        integers = {f: getattr(panel, f) for f in ("status", "list_days", "delisting")}
        integers |= {"st": np.asarray(panel._src.array("st"))[rows][:, cols], **stored}
        indexes = sorted(set(Store(home).read_table("index_members")["index_code"]))
        integers |= {f"member:{i}": panel.member(i) for i in indexes}
        expected = {
            "codes": panel.codes.tolist(),
            "dates": [str(d) for d in panel.dates],
            "f64": {name: bits(v) for name, v in floats.items()},
            "int": {name: ints(v) for name, v in integers.items()},
            "vectors": {
                "boards": panel.boards.tolist(),
                "exchanges": panel.exchanges.tolist(),
                "named": panel.named.tolist(),
                "list_days_bound": panel.list_days_bound.tolist(),
                "delisting_days": ints(panel.delisting_days),
            },
        }
        if out.exists():
            shutil.rmtree(out)
        (out / "data").mkdir(parents=True)
        for name in KEPT:
            source = app / name
            if source.is_dir():
                shutil.copytree(source, out / "data" / name)
            else:
                shutil.copy2(source, out / "data" / name)
        text = json.dumps(expected, indent=0, ensure_ascii=False) + "\n"
        (out / "expected.json").write_text(text, "utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.fixture", description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=OUT)
    args = parser.parse_args(argv)
    build(args.out)
    print(f"fixture at {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
