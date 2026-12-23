"""The App's first build done with wequant's own functions: the Python answer crates/wq-data's merge::build has to match
byte for byte. It is wequant.data.build's first segment without its downloads (needed, spans_from_lists,
plan_merge(first=True)), with the App's rules of tools.app_merge.reference around it.

The rules of a stock's history are a snapshot row's. A row with a date that is no date (on the last day) or of another
code is dropped (row_malformed / row_dropped), one row per stock and day; rows of other days are not read. The
calendar is the days some stock has a row for, whatever the row holds.
"""

from __future__ import annotations

import datetime as dt
import tempfile
from collections.abc import Iterable
from pathlib import Path

import polars as pl

from tools.app_merge import preclose, tables
from tools.app_merge.flags import checked, issue
from tools.app_merge.reference import (
    Inputs,
    Stop,
    _cells,
    _daily,
    _factor_issue,
    _finish,
    _flagged,
    _newest,
    _other_tables,
    _rows,
    _sanitized,
    _table,
    _unusable,
    check_overrides,
)
from tools.app_merge.screen import Screened, _code_check, _row, _unique
from wequant.data.build import _through
from wequant.data.indexes import OFFERED, stored_as
from wequant.data.members import spans_from_lists
from wequant.data.merge.plan import apply_merge, plan_merge
from wequant.data.raw import BaoStockRaw
from wequant.data.schema import TABLES
from wequant.data.scope import Layer, Scope, as_meta, needed
from wequant.data.sources.baostock import HISTORY_FIELDS, from_baostock, to_baostock
from wequant.data.store import Store
from wequant.rules.tables import check_store

FIELDS = tuple(HISTORY_FIELDS.split(","))


def stocks(raw_root: Path, days: Iterable[dt.date], scope: Scope) -> list[str]:
    """The stocks scope picks over the days (600000.SH), in the order a build downloads them: wequant's needed, each
    once and without the codes that are no stock's."""
    raw, days = BaoStockRaw(raw_root), _days(days)
    members, _ = _spans(raw, days, "")
    basic = _table(raw.stock_basic, tables.BASIC_FIELDS)
    found = needed(scope, days[0], days[-1], basic, members)
    return [from_baostock(code) for code in dict.fromkeys(found) if _code_check(code) is None]


def build(store: Store, raw_root: Path, days: Iterable[dt.date], scope: Scope) -> pl.DataFrame:
    """Make store's first version of the stocks scope picks over the days, then commit the limit check; Stop when an
    input cannot be used. Returns (code, date, preclose_source) of each derived preclose, as reference.merge does."""
    check_overrides(store)
    raw, days = BaoStockRaw(raw_root), _days(days)
    inputs, histories = _read(raw, days, stocks(raw_root, days, scope))
    source = f"baostock@{inputs.version}"
    members, member_issues = _spans(raw, days, source)
    screened = {code: _screen(code, rows, days, source) for code, rows in histories.items()}
    fetched = sorted({day for _, seen in screened.values() for day in seen})
    codes = sorted(code for code, (_, seen) in screened.items() if seen)
    found = [s for s, _ in screened.values()]
    if not any(row["volume"] not in ("", "0") for s in found for row in s.rows):
        raise Stop("no_bars", "no stock has a bar in the days")
    bad = _unusable(inputs, codes)
    factor_issues = [_factor_issue(code, check, row, fetched[-1], source) for code, (check, row) in bad.items()]
    daily = _daily(found, source, FIELDS).sort("date", "code")
    with tempfile.TemporaryDirectory(prefix="app-build-raw-", ignore_cleanup_errors=True) as scratch:
        usable = _sanitized(Path(scratch), inputs, [], bad, codes)
        plan = plan_merge(store, usable, days=fetched, factor_codes=codes, first=True, daily=daily)
    derived = preclose.derive(plan, store, {}, source)
    other = _other_tables(plan, inputs, fetched, source) + member_issues
    plan.upsert["index_members"] = _through(members, fetched[-1])
    dropped = _on_trading_days([row for s in found for row in s.issues], fetched)
    rows = dropped + factor_issues + other + _flagged(plan, source)
    _finish(plan, rows, _cells(s.dropped for s in found), _cells(s.no_status for s in found))
    plan.meta |= as_meta([Layer(scope, fetched[0])])
    apply_merge(store, plan, reason="first_build", params={"days": len(fetched)})
    check_store(store, commit=True)
    return derived


def _on_trading_days(rows: list[dict], calendar: list[dt.date]) -> list[dict]:
    """The issues of the histories' rows, each on a day of the calendar: the last one up to its own, else the first.
    One per stock, day and kind stays, the first."""
    placed = {}
    for row in rows:
        day = max((day for day in calendar if day <= row["date"]), default=calendar[0])
        placed.setdefault((row["table"], row["code"], day, row["kind"]), row | {"date": day})
    return list(placed.values())


def _days(days: Iterable[dt.date]) -> list[dt.date]:
    """The days in order, each once; Stop when there is none."""
    if not (found := sorted(set(days))):
        raise Stop("no_days", "no day to build")
    return found


def _read(raw: BaoStockRaw, days: list[dt.date], codes: list[str]) -> tuple[Inputs, dict[str, list[dict]]]:
    """The build's raw tables, and each stock's history rows (none without a file); Stop when a table's fields are not
    its request's."""
    histories, versions = {}, set()
    for code in codes:
        if (path := raw.history(code, days[0], days[-1])).exists():
            frame = _table(path, FIELDS)
            histories[code] = _rows(frame)
            versions |= set(frame["_baostock_version"])
    if not versions:
        raise Stop("no_bars", "no stock has a row")
    own = {c: _rows(_table(p)) if (p := raw.adjust_factor(c)).exists() else None for c in histories}
    inputs = Inputs({}, {}, own, _newest(versions), _rows(_table(raw.stock_basic, tables.BASIC_FIELDS)))
    for index in OFFERED:
        if (path := raw.index(index, days[0], days[-1])).exists():
            inputs.index_bars[index] = _rows(_table(path, tables.INDEX_FIELDS))
    return inputs, histories


def _spans(raw: BaoStockRaw, days: list[dt.date], source: str) -> tuple[pl.DataFrame, list[dict]]:
    """index_members of the member lists on disk, each asked for as of the day its file names; the lists' issues, a
    code that is no stock's once."""
    spans, issues, seen = [pl.DataFrame(schema=TABLES["index_members"].schema)], [], set()
    for index in OFFERED:
        lists = {}
        for day in days:
            if (path := raw.members(index, day)).exists():
                rows = _rows(_table(path, tables.MEMBER_FIELDS))
                listed, members, found = tables.member_list(index, rows, day, source)
                issues += [i for i in found if i["kind"] != "invalid_member_code" or i["code"] not in seen]
                seen |= {i["code"] for i in found}
                if listed is not None:
                    lists[min(listed, day)] = members
        spans.append(spans_from_lists(stored_as(index), lists, days))
    return pl.concat(spans), issues


def _screen(code: str, rows: list[dict], days: list[dt.date], source: str) -> tuple[Screened, list[dt.date]]:
    """A stock's history checked; the days it has a row for."""
    out, by_day = Screened(), {}
    for row in rows:
        day = tables._day(row["date"])
        if day is not None and day not in days:
            continue
        if day is None or row["code"] != to_baostock(code):
            detail = checked("row_malformed", "date" if day is None else "code", row)
            out.issues.append(issue("row_malformed", "row_dropped", code, day or days[-1], detail, source))
        else:
            by_day.setdefault(day, []).append(row)
    for day, group in sorted(by_day.items()):
        row = _unique(day, code, group, source, out)
        if row is not None:
            _row(day, code, row, source, out)
    first = {}  # one row per day and kind: the first
    for found in out.issues:
        first.setdefault((found["date"], found["kind"]), found)
    out.issues = list(first.values())
    return out, sorted(by_day)
