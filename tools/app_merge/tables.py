"""stock_basic, index bars and member lists in the App's merge, done with wequant's own with_basic, parse_index and
member_rows; around them the App's checks, as crates/wq-data's merge::{names, indexes, members} make them.

- stock_basic: a held stock with a date that is no date, or listed twice with different rows, keeps its stored values
  (basic_malformed / stored_kept).
- Index bars: rows without a close and rows of other days are not read; a date that is no date (counted on the last
  day), another code, a number that is none, or two different rows of a day drop the row (index_row_malformed /
  row_dropped), one row per index and day.
- Member lists: an empty list and one with a date that is no date are not used (members_unusable / spans_kept, one for a
  run of days without a usable list); the members of the version's last day stay members, where wequant's update leaves
  the days without any. An empty list from before the index's first is none at all. A code that is no stock is left
  out (invalid_member_code / span_dropped, once per code); a list whose stocks are over 1% more or fewer than the index
  has is used all the same (member_count_off / flagged, on the day the list counts from).
"""

from __future__ import annotations

import datetime as dt
import re

import polars as pl

from tools.app_merge.flags import checked, issue
from tools.app_merge.screen import NUMBER_TEXT, _code_check
from wequant.data.indexes import MEMBERS_SINCE, stored_as
from wequant.data.members import member_rows
from wequant.data.names import basic_rows, with_basic
from wequant.data.sources.baostock import from_baostock, parse_index, to_baostock
from wequant.panel.coverage import NOMINAL

BASIC_FIELDS = ("code", "code_name", "ipoDate", "outDate", "type", "status")
INDEX_FIELDS = ("date", "code", "open", "high", "low", "close", "volume", "amount")
MEMBER_FIELDS = ("updateDate", "code", "code_name")
DATE_TEXT = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")
CODE_TEXT = re.compile(r"s[hz][.][0-9]{6}")


def names(securities: pl.DataFrame, rows: list[dict], day: dt.date, source: str) -> tuple[pl.DataFrame, list[dict]]:
    """securities with stock_basic applied; the issues of the held stocks it could not apply to."""
    held = set(securities["code"])
    by_code: dict[str, list[dict]] = {}
    for row in rows:
        if row["type"] == "1" and CODE_TEXT.fullmatch(row["code"]):
            by_code.setdefault(from_baostock(row["code"]), []).append(row)
    good, issues = [], []
    for code, found in sorted(by_code.items()):
        if code not in held:
            continue
        if any(r != found[0] for r in found):
            issues.append(
                issue("basic_malformed", "stored_kept", code, day, checked("basic_malformed", "unique", {}), source)
            )
        elif not all(found[0][f] == "" or _day(found[0][f]) for f in ("ipoDate", "outDate")):
            detail = checked("basic_malformed", "date", found[0])
            issues.append(issue("basic_malformed", "stored_kept", code, day, detail, source))
        else:
            good.append(found[0])
    frame = pl.DataFrame(good, schema=dict.fromkeys(BASIC_FIELDS, pl.String))
    return with_basic(securities, basic_rows(frame)), issues


def index_bars(index: str, rows: list[dict], days: list[dt.date], source: str) -> tuple[pl.DataFrame, list[dict]]:
    """index_bars rows of the index on days; the issues of the rows dropped."""
    wanted, found, issues = to_baostock(index), {}, {}

    def record(check: str, day: dt.date, row: dict) -> None:
        detail = checked("index_row_malformed", check, row)
        issues.setdefault(day, issue("index_row_malformed", "row_dropped", index, day, detail, source))

    for row in (r for r in rows if r["close"] != ""):
        day = _day(row["date"])
        if day is None:
            record("date", days[-1], row)
        elif day not in days:
            continue
        elif row["code"] != wanted:
            record("code", day, row)
        else:
            found.setdefault(day, []).append(row)
    good = []
    for day, same in sorted(found.items()):
        numbers = [same[0][f] for f in INDEX_FIELDS[2:]]
        if any(r != same[0] for r in same):
            record("unique", day, {})
        elif not all(t != "" and NUMBER_TEXT.fullmatch(t) for t in numbers):
            record("number", day, same[0])
        else:
            good.append(same[0])
    frame = pl.DataFrame(good, schema=dict.fromkeys(INDEX_FIELDS, pl.String))
    return parse_index(frame, source), list(issues.values())


def member_spans(
    spans: pl.DataFrame, index: str, rows: list[dict], before: dt.date, days: list[dt.date], source: str
) -> tuple[pl.DataFrame, list[dict]]:
    """index_members rows to upsert from the index's member list; the issues of the list (a code in two lists gives
    the same row twice, and the store keeps one). A version that ends without a usable list has its last days' members
    told anew by the App's next list, but not here (crates/wq-data's members.rs tests it)."""
    listed, members, issues = member_list(index, rows, days[-1], source)
    if listed is None:
        current = spans.filter((pl.col("index_code") == stored_as(index)) & (pl.col("end_date") == before))
        found = unusable(index, rows, days[-1])
        kept = not current.is_empty()
        issues += unlisted(index, days[0], found | {"kept": kept}, days[-1], source) if found else []
        return member_rows(spans, stored_as(index), current["code"].to_list(), before, before, days), issues
    issues += member_count(index, min(listed, days[-1]), members, source)
    return member_rows(spans, stored_as(index), sorted(members), listed, before, days), issues


def member_list(index: str, rows: list[dict], day: dt.date, source: str) -> tuple[dt.date | None, set[str], list[dict]]:
    """A member list's newest date (None: an empty list, or one not used), its stocks and its issues, on day."""
    if not rows or unusable(index, rows, day):
        return None, set(), []
    issues, members = [], set()
    for row in rows:
        if _code_check(row["code"]) is None:
            members.add(from_baostock(row["code"]))
        else:
            detail = checked("invalid_member_code", "code", row)
            issues.append(issue("invalid_member_code", "span_dropped", row["code"], day, detail, source))
    return max((_day(row["updateDate"]) for row in rows), default=None), members, issues


def unusable(index: str, rows: list[dict], day: dt.date) -> dict | None:
    """The check the list asked for as of day fails, with its text; None for one to use, and for an empty one from
    before the index had any."""
    wrong = [row["updateDate"] for row in rows if _day(row["updateDate"]) is None]
    if wrong:
        return {"check": "date", "updateDate": wrong[0]}
    return {"check": "empty"} if not rows and day >= MEMBERS_SINCE[index] else None


def unlisted(index: str, day: dt.date, found: dict, last: dt.date, source: str) -> list[dict]:
    """The issue of the days from day, the first after the last usable list, to last: found of the first list that was
    not usable, and kept, whether they have the members of an earlier one."""
    detail = checked("members_unusable", found["check"], found | {"last": last.isoformat()})
    return [issue("members_unusable", "spans_kept", index, day, detail, source)]


def member_count(index: str, day: dt.date, members: set[str], source: str) -> list[dict]:
    """The issue of a list that counts from day, where the number of its members is over 1% off the index's."""
    count, nominal = len(members), NOMINAL[index]
    if abs(count - nominal) <= nominal / 100:
        return []
    detail = checked("member_count_off", "count", {"members": count, "nominal": nominal})
    return [issue("member_count_off", "flagged", index, day, detail, source)]


def _day(text: str) -> dt.date | None:
    """The day of YYYY-MM-DD text; None for text that is no date, empty text included."""
    if not DATE_TEXT.fullmatch(text):
        return None
    try:
        return dt.date.fromisoformat(text)
    except ValueError:
        return None
