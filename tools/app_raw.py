"""python -m tools.app_raw RAW OUT [--start DAY] [--end DAY]: a WeQuant home's BaoStock snapshots (RAW: its
raw/baostock) as the text tables the App's refill reads (crates/wq-data/examples/refill.rs): OUT/merge.json (the days,
the newest client version, refill), OUT/raw/daily/<day>.json ({"fields", "rows"}: the snapshot's fields as text, rows
in the file's order) and OUT/raw/daily_factor/<day>.json for each day with a daily factor table.

The App's own cache keeps BaoStock's replies as they came over the wire; this one-off carries the user's existing raw
layer over for the refill. Only raw/baostock/daily is read: refetch/ holds second fetches kept for comparison. A null
cell stops the conversion (the raw layer stores text, empty when BaoStock sent nothing)."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import re
from pathlib import Path

import polars as pl

from wequant.data.raw import META_COLUMNS, BaoStockRaw


def convert(raw_root: Path, out: Path, start: dt.date | None = None, end: dt.date | None = None) -> int:
    """Write the snapshots of the days from start to end into out; the number of days."""
    raw = BaoStockRaw(raw_root)
    days = [d for d in _days(raw) if (start is None or d >= start) and (end is None or d <= end)]
    if not days:
        raise SystemExit(f"{raw_root}: no snapshot between {start} and {end}")
    versions = set()
    for day in days:
        versions |= _write(raw.daily(day), out / "raw" / "daily" / f"{day}.json")
        if (factor := raw.daily_factor(day)).exists():
            _write(factor, out / "raw" / "daily_factor" / f"{day}.json")
    spec = {"days": [d.isoformat() for d in days], "factor_codes": [], "client": _newest(versions)}
    _json(out / "merge.json", spec | {"stop": None, "refill": True})
    return len(days)


def _newest(versions: set[str]) -> str:
    """The highest version, compared number by number."""
    return max(versions, key=lambda v: [int(n) for n in re.findall(r"[0-9]+", v)])


def _days(raw: BaoStockRaw) -> list[dt.date]:
    return sorted(dt.date.fromisoformat(p.stem) for p in (raw.root / "daily").glob("*/*.parquet"))


def _write(path: Path, to: Path) -> set[str]:
    """The raw file as a text table at to; the client versions it was fetched with."""
    frame = pl.read_parquet(path)
    text = frame.drop(META_COLUMNS, strict=False)
    if text.null_count().sum_horizontal().item():
        raise SystemExit(f"{path}: a null cell; the raw layer holds text, so this file is not one it wrote")
    _json(to, {"fields": text.columns, "rows": text.rows()})
    return set(frame["_baostock_version"])


def _json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_raw", description=__doc__.split("\n\n")[0])
    parser.add_argument("raw", type=Path, help="a home's raw/baostock")
    parser.add_argument("out", type=Path, help="the folder to write (examples/refill.rs reads it)")
    parser.add_argument("--start", type=dt.date.fromisoformat, help="the first day (default: the first snapshot)")
    parser.add_argument("--end", type=dt.date.fromisoformat, help="the last day (default: the last snapshot)")
    args = parser.parse_args(argv)
    print(f"{convert(args.raw, args.out, args.start, args.end)} days -> {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
