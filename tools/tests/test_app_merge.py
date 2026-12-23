"""tools.app_merge: the App's rules around wequant's merge, each at its own layer."""

import datetime as dt

import polars as pl

from tools.app_merge.factors import unusable
from tools.app_merge.histories import _screen as screen_history
from tools.app_merge.reference import _finish
from tools.app_merge.screen import screen
from wequant.data.merge.plan import MergePlan
from wequant.data.schema import DAILY_STATUS, DATA_ISSUES

DAY = dt.date(2026, 11, 9)
SOURCE = "baostock@0.9.4"


def _row(code: str = "sh.600000", **text) -> dict:
    row = {
        "date": "2026-11-09",
        "code": code,
        "open": "10.0000",
        "high": "10.2000",
        "low": "9.9000",
        "close": "10.1000",
        "preclose": "10.0000",
        "volume": "1000",
        "amount": "10050.0000",
        "adjustflag": "3",
        "turn": "0.500000",
        "tradestatus": "1",
        "pctChg": "",
        "peTTM": "",
        "pbMRQ": "",
        "psTTM": "",
        "pcfNcfTTM": "",
        "isST": "0",
    }
    return row | text


def _kinds(found) -> list[tuple[str, str, str]]:
    return [(i["code"], i["kind"], i["action"]) for i in found.issues]


def test_identical_duplicates_keep_one_row_and_differing_ones_none():
    rows = [_row(), _row(), _row("sz.000001"), _row("sz.000001", volume="2000")]
    found = screen(DAY, rows, SOURCE)
    assert [r["code"] for r in found.rows] == ["sh.600000"]
    assert _kinds(found) == [
        ("600000.SH", "duplicate_row", "duplicate_dropped"),
        ("000001.SZ", "duplicate_row", "row_dropped"),
    ]
    assert found.dropped == {("000001.SZ", DAY)}


def test_a_traded_row_missing_a_price_drops_its_bar_and_still_merges_its_status():
    found = screen(DAY, [_row(close="")], SOURCE)
    assert _kinds(found) == [("600000.SH", "price_missing", "row_dropped")]
    assert [(r["volume"], r["close"], r["tradestatus"]) for r in found.rows] == [("", "", "1")]


def test_the_prices_of_a_row_without_trades_are_not_read():
    found = screen(DAY, [_row(volume="0", open="x", turn="x")], SOURCE)
    assert (_kinds(found), [(r["open"], r["tradestatus"]) for r in found.rows]) == ([], [("", "1")])


def test_a_zero_amount_on_a_traded_row_is_left_to_the_flags():
    found = screen(DAY, [_row(amount="0.0000", tradestatus="0")], SOURCE)
    assert found.issues == [] and found.rows[0]["amount"] == "0.0000"


def test_a_malformed_status_keeps_the_bar_without_a_status_row():
    found = screen(DAY, [_row(tradestatus="2")], SOURCE)
    assert _kinds(found) == [("600000.SH", "status_malformed", "status_dropped")]
    assert found.rows[0]["tradestatus"] == "" and found.no_status == {("600000.SH", DAY)}


def test_a_factor_clash_between_the_own_table_and_a_daily_row_makes_the_code_unusable():
    own = [{"code": "sh.600000", "dividOperateDate": "2026-11-09", "backAdjustFactor": "1.100000"}]
    daily = [
        {"code": "sh.600000", "dividOperateDate": "2026-11-09", "backAdjustFactor": "1.200000"},
        {"code": "sz.000001", "dividOperateDate": "x", "backAdjustFactor": "x"},  # another code's: not read
    ]
    assert unusable("600000.SH", own, daily) == ("clash", own[0])
    assert unusable("600000.SH", own, daily[1:]) is None


def test_a_beijing_factor_code_is_unusable_before_anything_else():
    assert unusable("830010.BJ", None, []) == ("beijing", {})


def test_a_dropped_bar_gets_no_status_conflict_or_before_first_bar_row():
    issue = {"table": "daily_status", "date": DAY, "action": "no_bar", "detail": None, "source": SOURCE}
    rows = [
        issue | {"code": "600000.SH", "kind": "tradestatus_conflict"},
        issue | {"code": "000001.SZ", "kind": "tradestatus_conflict"},
        issue | {"code": "600000.SH", "kind": "before_first_bar", "action": "status_dropped"},
    ]
    plan = MergePlan(
        0, [DAY], [], {"daily_status": pl.DataFrame(schema=DAILY_STATUS.schema)}, {}, {}, None, None, {}, {}
    )
    plan.replace["data_issues"] = pl.DataFrame(rows, schema=DATA_ISSUES.schema)
    plan.unresolved = pl.DataFrame({"code": []}, schema={"code": pl.String})
    dropped = pl.DataFrame({"code": ["600000.SH"], "date": [DAY]})
    _finish(plan, [], dropped, pl.DataFrame(schema={"code": pl.String, "date": pl.Date}))
    assert plan.replace["data_issues"]["code"].to_list() == ["000001.SZ"]


def test_a_history_counts_every_day_it_has_a_row_for_and_reads_no_other():
    days = [DAY - dt.timedelta(days=3), DAY]
    rows = [_row(date="2026-11-06", close=close) for close in ("10.1000", "10.2000")] + [_row(date="2026-11-07")]
    found, seen = screen_history("600000.SH", rows, days, SOURCE)
    assert (seen, found.rows) == ([days[0]], [])
    assert _kinds(found) == [("600000.SH", "duplicate_row", "row_dropped")]


def test_a_history_records_a_kind_once_a_day_with_the_row_that_raised_it_first():
    rows = [_row("sz.000001"), _row("sz.000002"), _row(date="2026/11/09")]
    found, seen = screen_history("600000.SH", rows, [DAY], SOURCE)
    assert (seen, found.rows) == ([], [])
    assert [i["detail"] for i in found.issues] == ['{"check": "code", "code": "sz.000001"}']
