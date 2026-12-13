"""tools.app_raw: a raw layer's snapshots as the text tables the App's refill reads."""

import datetime as dt
import json

import polars as pl
import pytest

from tools.app_raw import convert
from wequant.data.raw import BaoStockRaw


def _snapshot(raw: BaoStockRaw, day: dt.date, version: str, close: str | None = "10.1000") -> None:
    frame = pl.DataFrame(
        {"date": [day.isoformat()], "code": ["sh.600000"], "close": [close]},
        schema=dict.fromkeys(("date", "code", "close"), pl.String),
    )
    meta = {"_request": pl.lit("r"), "_fetched_at": pl.lit("t"), "_baostock_version": pl.lit(version)}
    raw.write(raw.daily(day), frame.with_columns(**meta))


def test_each_day_becomes_its_text_rows_and_merge_json_names_the_days_and_the_newest_client(tmp_path):
    raw = BaoStockRaw(tmp_path / "raw")
    days = [dt.date(2026, 11, 9), dt.date(2026, 11, 10), dt.date(2026, 11, 11)]
    for day, version in zip(days, ("0.9.4", "0.10.1", "0.9.10")):
        _snapshot(raw, day, version)

    assert convert(raw.root, tmp_path / "out", start=days[1]) == 2

    spec = json.loads((tmp_path / "out" / "merge.json").read_text())
    assert (spec["days"], spec["client"], spec["refill"]) == (["2026-11-10", "2026-11-11"], "0.10.1", True)
    table = json.loads((tmp_path / "out" / "raw" / "daily" / "2026-11-10.json").read_text())
    assert table == {"fields": ["date", "code", "close"], "rows": [["2026-11-10", "sh.600000", "10.1000"]]}
    assert not (tmp_path / "out" / "raw" / "daily" / "2026-11-09.json").exists()


def test_a_null_cell_stops_the_conversion(tmp_path):
    raw = BaoStockRaw(tmp_path / "raw")
    _snapshot(raw, dt.date(2026, 11, 9), "0.9.4", close=None)

    with pytest.raises(SystemExit, match="null cell"):
        convert(raw.root, tmp_path / "out")
