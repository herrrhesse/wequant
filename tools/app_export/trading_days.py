"""The App's trading calendar (docs/app-format.md, 交易日历): the trading days BaoStock has published, from the raw layer
of a WeQuant home, as trading_days.json of an App data directory. An export writes it; this command writes it alone,
into a directory exported before.

Run: python -m tools.app_export.trading_days --home H --app DIR

Only reads the home. A calendar already there that was fetched later stays.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
from pathlib import Path

import polars as pl

from tools.app_export import appfmt
from wequant.data.raw import BaoStockRaw

NAME = "trading_days.json"
FORMAT = 1


def published(home: Path) -> dict | None:
    """The calendar of home's raw layer, as the App keeps it; None without one."""
    path = BaoStockRaw.at(home).trade_dates
    if not path.exists():
        return None
    rows = pl.read_parquet(path, columns=["calendar_date", "is_trading_day", "_fetched_at"])
    return {
        "format": FORMAT,
        "source": "baostock",
        "fetched_at": max(rows["_fetched_at"], key=dt.datetime.fromisoformat),
        "until": rows["calendar_date"].max(),
        "days": rows.filter(pl.col("is_trading_day") == "1")["calendar_date"].sort().to_list(),
    }


def put(found: dict | None, app: Path) -> str:
    """Write a home's published calendar into app, whose write lock the caller holds; what was done, in one sentence."""
    if found is None:
        return f"the home has no published calendar: {NAME} is left as it is"
    there = _fetched_at(app / NAME)
    if there is not None and there > dt.datetime.fromisoformat(found["fetched_at"]):
        return f"kept the {NAME} there: it was fetched at {there.isoformat()}, the home's at {found['fetched_at']}"
    appfmt.write_atomic(app, app / NAME, (json.dumps(found) + "\n").encode())
    return f"wrote {NAME}: {len(found['days'])} trading days, up to {found['until']}"


def _fetched_at(path: Path) -> dt.datetime | None:
    """When the calendar at path was fetched; None for none, or one that does not read."""
    try:
        return dt.datetime.fromisoformat(json.loads(path.read_text("utf-8"))["fetched_at"]).astimezone(dt.UTC)
    except (OSError, ValueError, KeyError, TypeError):
        return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python -m tools.app_export.trading_days", description=__doc__.split("\n\n")[0]
    )
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home to read (never written)")
    parser.add_argument("--app", type=Path, required=True, help="an App data directory, exported before")
    args = parser.parse_args(argv)
    try:
        manifest = appfmt.read_manifest(args.app)
    except ValueError as error:  # no JSON, the Python version's data, or of another format
        parser.error(f"--app is no App data directory this version reads: {error}")
    if manifest is None:
        parser.error(f"--app is no App data directory: {args.app} has no manifest.json")
    found = published(args.home)
    with appfmt.exclusive(args.app / ".lock") as taken:
        if not taken:
            raise appfmt.Locked(f"{args.app / '.lock'} is held by another writer")
        appfmt.in_place(args.app)
        appfmt.in_use(args.app)
        print(put(found, args.app))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
