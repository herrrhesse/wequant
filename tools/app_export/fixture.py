"""The Rust test fixture crates/wq-store/tests/fixtures/demo-small: six weeks of four demo stocks across a year end,
exported to the App format, and expected.json: what the Python panel reads over the same days and codes, each matrix
as the sha256 of its cells column by column (little-endian float64, or int64 for integers and flags), so that the
repository holds no table of values (D20) and the Rust test still compares every cell bit for bit. scopes.json: how
wequant.data.scope reads a manifest's scope key (its layers and what they cover, or its ValueError), for the Rust
reader of a version's scope.

Run: uv run python -m tools.fixtures store

The fixture is generated, never committed (D20; the folder is in .gitignore): tools/fixtures registers build as store
and CI caches its output under a key of the generators; the Rust tests fail, naming this command, when it is missing.

Synthetic data only (tools/demo_home, seed 7). The days hold a bonus issue (000071.SZ), a dropped bar that reads as
missing (000081.SZ), an ST stock (000031.SZ) and index membership. The same code writes the same bytes, on every
system and at every commit: the version's created_at and every code_version it records are fixed values.
"""

from __future__ import annotations

import argparse
import datetime as dt
import gc
import hashlib
import json
import shutil
import tempfile
from pathlib import Path

import numpy as np

from tools import demo_home
from tools.app_export import appfmt, preclose
from tools.app_export.export import _grid, export
from wequant.data.indexes import OFFERED
from wequant.data.scope import ALL, Layer, Scope, as_meta, covers, layers
from wequant.data.store import Store
from wequant.panel import load_panel

REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "crates" / "wq-store" / "tests" / "fixtures" / "demo-small"
CODES = ["000031.SZ", "000071.SZ", "000081.SZ", "600030.SH"]
START, END = "2023-12-11", "2024-01-19"
STAMP = "2026-01-01T00:00:00+00:00"  # the version's created_at
STAMPED = "fixture"  # every code_version the version file records
KEPT = ("manifest.json", "versions", "axis", "grid", "meta", "issues", "trading_days.json")  # not .lock, tmp, readers


def keep(app: Path, into: Path) -> None:
    """Copy what a fixture keeps of the data exported to app into a new directory."""
    into.mkdir(parents=True)
    for name in KEPT:
        source = app / name
        if source.is_dir():
            shutil.copytree(source, into / name)
        elif source.exists():
            shutil.copy2(source, into / name)


def digest(values: np.ndarray, dtype: str) -> str:
    """sha256 of the cells, column by column, as little-endian float64 ("<f8") or int64 ("<i8")."""
    return hashlib.sha256(np.asarray(values).astype(dtype).ravel(order="F").tobytes()).hexdigest()


def _expected(home: Path, cache: Path) -> dict:
    """The Python panel's values over the fixture's days and codes: digests of each matrix, and the small vectors."""
    panel = load_panel(START, END, CODES, store=Store(home), cache_dir=cache)
    rows = slice(panel.calendar_offset, panel.calendar_offset + len(panel.dates))
    cols = np.searchsorted(np.asarray(panel._src.array("codes")), panel.codes)
    floats = {f: panel.raw(f) for f in ("open", "high", "low", "close", "preclose", "volume", "amount")}
    floats |= {"factor": panel.factor, "limit_up": panel.limit_up_price, "limit_down": panel.limit_down_price}
    floats |= {f"index_close:{c}": panel.index_close(c) for c in ("000300.SH",)}
    integers = {f: getattr(panel, f) for f in ("status", "list_days", "delisting")}
    integers["st"] = np.asarray(panel._src.array("st"))[rows][:, cols]
    found = preclose.sources(panel._src.scan("bars"), panel._src.scan("adj_factor"))
    for name in ("tradestatus", "limit_state", "preclose_source"):  # not panel fields: placed as the exporter does
        integers[name] = np.asarray(_grid(panel._src, appfmt.FIELD[name], found))[rows][:, cols]
    indexes = sorted(set(Store(home).read_table("index_members")["index_code"]))
    integers |= {f"member:{i}": panel.member(i) for i in indexes}
    status = np.asarray(panel.status)
    if not ((status == 3).any() and (np.asarray(panel.st)).any() and len(indexes)):
        raise AssertionError("the fixture's days no longer hold a missing bar, an ST stock and an index")
    return {
        "codes": panel.codes.tolist(),
        "dates": [str(d) for d in panel.dates],
        "f64": {name: digest(v, "<f8") for name, v in floats.items()},
        "i64": {name: digest(v, "<i8") for name, v in integers.items()},
        "vectors": {
            "boards": panel.boards.tolist(),
            "exchanges": panel.exchanges.tolist(),
            "named": panel.named.tolist(),
            "list_days_bound": panel.list_days_bound.tolist(),
            "delisting_days": [int(v) for v in panel.delisting_days],
        },
    }


def build(out: Path = OUT) -> None:
    """Write the fixture into out (replaced): crates/wq-store/tests/fixtures/demo-small by default. The generator that
    tools/fixtures registers as store."""
    # Windows cannot delete the panel cache's files while they are mapped: drop the arrays before the folder goes,
    # and leave behind what is still held rather than fail.
    with tempfile.TemporaryDirectory(prefix="wq-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        home, cache, app = scratch / "home", scratch / "cache", scratch / "app"
        demo_home.build(home)
        export(home, app, cache=cache, codes=CODES, start=START, end=END, created_at=STAMP, code_version_as=STAMPED)
        expected = _expected(home, cache)
        gc.collect()
        if out.exists():
            shutil.rmtree(out)
        keep(app, out / "data")
        text = json.dumps(expected, indent=0, ensure_ascii=False) + "\n"
        (out / "expected.json").write_text(text, "utf-8", newline="\n")
        text = json.dumps(_scopes(), indent=0, ensure_ascii=False) + "\n"
        (out / "scopes.json").write_text(text, "utf-8", newline="\n")


def _scopes() -> list[dict]:
    """Each case's manifest (its scope key, if any), the first trading day, and what layers and covers make of them."""
    first, days = "2023-12-11", [dt.date(2023, 12, 11), dt.date(2024, 3, 1), dt.date(2025, 7, 1)]
    written = lambda **layer: {"layers": [{**layer, "since": first}]}  # noqa: E731
    scopes = {
        "every stock": as_meta([Layer(ALL, days[0])])["scope"],
        "every stock from a later day": as_meta([Layer(ALL, days[2])])["scope"],
        "one index": as_meta([Layer(Scope(indexes=("000300.SH",)), days[0])])["scope"],
        "layers with since": as_meta(
            [
                Layer(ALL, days[2]),
                Layer(Scope(indexes=OFFERED, stocks=("600000.SH",)), days[1]),
                Layer(Scope(indexes=("000905.SH",)), days[0]),
            ]
        )["scope"],
        "every stock later than the indexes": as_meta([Layer(ALL, days[1]), Layer(Scope(indexes=OFFERED), days[0])])[
            "scope"
        ],
        "written out of order": written(
            indexes=["000905.SH", "000300.SH", "000905.SH"], stocks=["600030.SH", "000001.SZ", "600030.SH"]
        ),
        "keys left out": written(indexes=["000905.SH"]),
        "no layer": {"layers": []},
        "every stock and an index": written(all=True, indexes=["000300.SH"], stocks=[]),
        "no stock at all": written(all=False, indexes=[], stocks=[]),
        "an index not offered": written(indexes=["000300.SH", "000906.SH", "000852.SH"]),
        "codes that are not codes": written(stocks=["600000", "1", "2", "3", "4", "5"]),
        **{f"a falsy key {json.dumps(key)}": key for key in (None, {}, [], False, 0, "")},
    }
    manifests = {"no scope key": {}, **{name: {"scope": key} for name, key in scopes.items()}}
    return [{"case": name, "manifest": m, "first": first, **_read(m, first)} for name, m in manifests.items()]


def _read(manifest: dict, first: str) -> dict:
    try:
        found = layers(manifest, dt.date.fromisoformat(first))
    except ValueError as error:
        return {"error": str(error)}
    return {
        "layers": [{**layer.scope.as_json(), "since": layer.since.isoformat()} for layer in found],
        "covers": [[code, since.isoformat()] for code, since in covers(found).items()],
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.fixture", description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=OUT)
    args = parser.parse_args(argv)
    build(args.out)
    print(f"fixture at {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
