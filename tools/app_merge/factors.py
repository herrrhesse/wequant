"""The App's checks of the factor data to rebuild: a stock whose factor rows break a convention keeps its stored
factors (a new stock gets only its first-day row), recorded as factor_unusable; BaoStock does not update Beijing."""

from __future__ import annotations

import datetime as dt
import re

from wequant.data.sources.baostock import to_baostock

FACTOR_TEXT = re.compile(r"[0-9]+([.][0-9]+)?")
DATE_TEXT = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")


def unusable(code: str, table: list[dict] | None, daily: list[dict]) -> tuple[str, dict] | None:
    """(check, the offending row) of the first problem in code's factor rows (its own table, then the daily tables'
    rows of it), or None when they are usable."""
    if code.endswith(".BJ"):
        return "beijing", {}
    if table is None:
        return "missing", {}
    wanted = to_baostock(code)
    rows = table + [row for row in daily if row["code"] == wanted]
    for row in rows:
        check = _row_check(row, wanted)
        if check is not None:
            return check, row
    return _clash(rows)


def _row_check(row: dict, wanted: str) -> str | None:
    if row["code"] != wanted:
        return "code"
    if not _is_date(row["dividOperateDate"]):
        return "ex_date"
    if not FACTOR_TEXT.fullmatch(row["backAdjustFactor"]) or float(row["backAdjustFactor"]) <= 0:
        return "factor"
    return None


def _clash(rows: list[dict]) -> tuple[str, dict] | None:
    """("clash", the first row of the first ex_date given two factors), or None."""
    factors: dict[str, set[float]] = {}
    for row in rows:
        factors.setdefault(row["dividOperateDate"], set()).add(float(row["backAdjustFactor"]))
    for ex_date, found in factors.items():
        if len(found) > 1:
            return "clash", next(row for row in rows if row["dividOperateDate"] == ex_date)
    return None


def _is_date(text: str) -> bool:
    if not DATE_TEXT.fullmatch(text):
        return False
    try:
        dt.date.fromisoformat(text)
    except ValueError:
        return False
    return True
