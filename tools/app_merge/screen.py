"""The App's checks of one day's snapshot rows: a row or a stock breaking a convention is skipped and recorded, never
a reason to stop. What passes goes to wequant's merge as text; a dropped bar's prices are blanked so the row still
merges its status, a malformed status is blanked so the bar still merges, an empty or zero preclose is blanked for the
reference to derive."""

from __future__ import annotations

import datetime as dt
import re
from dataclasses import dataclass, field

from tools.app_merge.flags import checked, issue
from wequant.data import codes
from wequant.data.sources.baostock import from_baostock

PRICES = ("open", "high", "low", "close")
CODE_TEXT = re.compile(r"s[hz][.][0-9]{6}")  # as wequant.data.merge.daily.TEXT_CHECKS
PRICE_TEXT = re.compile(r"([0-9]+[.][0-9]{2}(00)?)?")  # whole fen
PRECLOSE_TEXT = re.compile(r"([0-9]+[.][0-9]{2}([0-9]0?)?)?")  # whole 厘
VOLUME_TEXT = re.compile(r"[0-9]*")
NUMBER_TEXT = re.compile(r"([0-9]+([.][0-9]+)?)?")
FLAGS = ("0", "1")
BAR = (*PRICES, "preclose", "volume", "amount", "turn")  # blanked when the bar is dropped


@dataclass
class Screened:
    rows: list[dict] = field(default_factory=list)  # the rows to merge, as text
    issues: list[dict] = field(default_factory=list)
    dropped: set[tuple[str, dt.date]] = field(default_factory=set)  # cells whose bar the checks dropped
    no_status: set[tuple[str, dt.date]] = field(default_factory=set)  # cells merging a bar without its status row


def screen(day: dt.date, rows: list[dict], source: str) -> Screened:
    """The day's rows checked in order: code, duplicates, then each row's status, volume, prices and turn."""
    out = Screened()
    stocks = _codes(day, rows, source, out)
    for code, group in stocks.items():
        row = _unique(day, code, group, source, out)
        if row is not None:
            _row(day, code, row, source, out)
    return out


def li(text: str, decimals: int) -> int:
    """Price text in 厘, rounded to decimals places as wequant.data.sources.baostock.parse_daily rounds it."""
    return int(round(float(text) * 10**decimals) * 10 ** (3 - decimals))


def _codes(day, rows, source, out) -> dict[str, list[dict]]:
    """{stock code: its rows} in first-seen order; other codes recorded, one row per text, and skipped."""
    stocks, bad = {}, {}
    for row in rows:
        text = row["code"]
        check = _code_check(text)
        if check is None:
            stocks.setdefault(from_baostock(text), []).append(row)
        else:
            bad.setdefault(text, [check, 0])[1] += 1
    for text, (check, n) in bad.items():
        detail = checked("code_malformed", check, {}, n)
        out.issues.append(issue("code_malformed", "row_dropped", text, day, detail, source))
    return stocks


def _code_check(text: str) -> str | None:
    """None for a stock's BaoStock code, else the failing check: code (the form) or stock (not a stock)."""
    if not CODE_TEXT.fullmatch(text):
        return "code"
    try:
        return None if codes.security_type(from_baostock(text)) == "stock" else "stock"
    except ValueError:
        return "stock"


def _unique(day, code, group, source, out) -> dict | None:
    """The code's one row; of identical rows the first, of differing rows none (its bar dropped)."""
    if len(group) == 1:
        return group[0]
    detail = checked("duplicate_row", "unique", {}, len(group))
    if all(row == group[0] for row in group):
        out.issues.append(issue("duplicate_row", "duplicate_dropped", code, day, detail, source))
        return group[0]
    out.issues.append(issue("duplicate_row", "row_dropped", code, day, detail, source))
    out.dropped.add((code, day))
    return None


def _row(day, code, row, source, out) -> None:
    """One row's status, volume, prices and turn checked; what passes is appended to out.rows."""
    status = row["tradestatus"] in FLAGS and row["isST"] in FLAGS
    if not status:
        detail = checked("status_malformed", "status", row)
        out.issues.append(issue("status_malformed", "status_dropped", code, day, detail, source))
    found = _bar_check(row)
    if found is not None:
        kind, check = found
        out.issues.append(issue(kind, "row_dropped", code, day, checked(kind, check, row), source))
        out.dropped.add((code, day))
        if status:
            out.rows.append(row | dict.fromkeys(BAR, ""))
        return
    traded = row["volume"] != "" and int(row["volume"]) > 0
    if traded:
        row = _kept(day, code, row, source, out)
    else:
        row = row | dict.fromkeys(BAR, "")  # no bar: whatever its prices say is not read
    if status:
        out.rows.append(row)
    elif traded:
        out.rows.append(row | {"tradestatus": "", "isST": ""})
        out.no_status.add((code, day))


def _bar_check(row: dict) -> tuple[str, str] | None:
    """(kind, check) of the first check dropping the row's bar: the volume, then on a traded row the price texts and
    missing or non-positive prices and amount (a missing preclose is derived instead)."""
    if not VOLUME_TEXT.fullmatch(row["volume"]):
        return "row_malformed", "volume"
    if row["volume"] == "" or int(row["volume"]) == 0:
        return None
    if not all(PRICE_TEXT.fullmatch(row[p]) for p in PRICES):
        return "row_malformed", "price"
    if not PRECLOSE_TEXT.fullmatch(row["preclose"]):
        return "row_malformed", "preclose"
    if not NUMBER_TEXT.fullmatch(row["amount"]):
        return "row_malformed", "amount"
    if any(row[f] == "" for f in (*PRICES, "amount")):
        return "price_missing", "price_missing"
    if min(li(row[p], 2) for p in PRICES) <= 0:
        return "price_missing", "price_missing"
    return None


def _kept(day, code, row, source, out) -> dict:
    """A traded row whose bar is kept: an empty or zero preclose blanked, price_order flagged, a malformed turn
    recorded and blanked."""
    if row["preclose"] == "" or li(row["preclose"], 3) <= 0:
        row = row | {"preclose": ""}
    o, h, low, c = (li(row[p], 2) for p in PRICES)
    if not (low <= min(o, c) and max(o, c) <= h):
        out.issues.append(
            issue("price_order", "flagged", code, day, checked("price_order", "price_order", row), source)
        )
    if not NUMBER_TEXT.fullmatch(row["turn"]):
        out.issues.append(
            issue("turn_malformed", "value_dropped", code, day, checked("turn_malformed", "turn", row), source)
        )
        return row | {"turn": ""}
    return row
