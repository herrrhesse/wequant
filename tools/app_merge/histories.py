"""The App's merges of whole histories done with wequant's own functions: the Python answer crates/wq-data's
merge::Histories has to match byte for byte. They are wequant.data.build's build, backfill, extend and join without
their downloads (spans_from_lists, plan_merge), with the App's rules of tools.app_merge.reference around them.

Two things are not wequant's. In however many merges the days come, the data holds what one build of all of them holds:
tools.app_merge.scope says which days of which stocks a merge fetches. And every stock with a row brings its factor
table: wequant reads the tables only of stocks without stored factors (_new_codes), and so loses the events of the days
it adds to the others.

The rules of a stock's history are a snapshot row's. A row with a date that is no date (on the last day) or of another
code is dropped (row_malformed / row_dropped), one row per stock and day; rows of other days are not read. The days
merged run from the first some stock has a row for to the last, whatever the rows hold (_delivered).

plan_merge takes the rows of some stocks over days they share. A merge of stocks that lack different days of the
version is therefore several here, one after the other; the App's is one.
"""

from __future__ import annotations

import datetime as dt
import json
import tempfile
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

import polars as pl

from tools.app_merge import preclose, scope, tables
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
from tools.app_merge.screen import Screened, _row, _unique
from wequant.data.build import _reason, _through
from wequant.data.indexes import MEMBERS_SINCE, OFFERED, stored_as
from wequant.data.members import spans_from_lists
from wequant.data.merge.plan import apply_merge, plan_merge
from wequant.data.raw import BaoStockRaw
from wequant.data.schema import DATA_ISSUES, TABLES
from wequant.data.scope import Layer, Scope, as_meta, reach, widen
from wequant.data.sources.baostock import HISTORY_FIELDS, to_baostock
from wequant.data.store import Store
from wequant.rules.tables import check_store

FIELDS = tuple(HISTORY_FIELDS.split(","))
KEY = ["code", "date"]


@dataclass
class Task:
    """A merge of histories to do."""

    kind: str  # first_build, history_backfill, scope_extend or members_joined: the version's reason
    days: list[dt.date]  # the days it is about
    wanted: dict[str, list[dt.date]]  # the days of each stock's history, in the order they are downloaded
    layers: list[Layer] | None = None  # the data scope's after it; None: as they are
    spans: tuple[pl.DataFrame, list[dict]] | None = None  # the members its days' lists give, and the lists' issues
    name: str = ""  # what the user calls the scope added


def first_build(raw_root: Path, days: Iterable[dt.date], picked: Scope) -> Task:
    """The first version, of the stocks picked over the days; Stop when an input cannot be used."""
    raw, days = BaoStockRaw(raw_root), _days(days)
    basic, spans = _table(raw.stock_basic, tables.BASIC_FIELDS), _spans(raw, days, _source(raw))
    layers = [Layer(picked, days[0])]
    wanted = scope.owed({}, scope.due(layers, days[-1], basic, spans[0]), {}, days, basic)
    return Task("first_build", days, wanted, layers, spans)


def backfill(store: Store, raw_root: Path, days: Iterable[dt.date]) -> Task:
    """The days, all before store's first, for its oldest layer."""
    raw, days = BaoStockRaw(raw_root), _days(days)
    basic, held = _table(raw.stock_basic, tables.BASIC_FIELDS), scope.held(store)
    stored, calendar = store.read_table("index_members"), store.read_table("calendar")["date"].to_list()
    spans = _spans(raw, days, _source(raw), calendar[0])
    layers = [*held[:-1], Layer(held[-1].scope, days[0])]
    before = scope.due(held, calendar[-1], basic, stored)
    now = scope.due(layers, calendar[-1], basic, pl.concat([stored, spans[0]]))
    wanted = scope.owed(before, now, scope.first_bars(store), [*days, *calendar], basic)
    return Task("history_backfill", days, wanted, layers, spans)


def extend(store: Store, raw_root: Path, since: dt.date, added: Scope, name: str) -> Task:
    """The stocks of added over store's days from since on."""
    basic, held = _table(BaoStockRaw(raw_root).stock_basic, tables.BASIC_FIELDS), scope.held(store)
    members, calendar = store.read_table("index_members"), store.read_table("calendar")["date"].to_list()
    until = reach(held, added)
    days = [day for day in calendar if day >= since and (until is None or day < until)]
    layers = widen(held, added, days[0])
    before, now = (scope.due(found, calendar[-1], basic, members) for found in (held, layers))
    days_from = [day for day in calendar if day >= days[0]]
    return Task(
        "scope_extend", days, scope.owed(before, now, scope.first_bars(store), days_from, basic), layers, name=name
    )


def join(store: Store, raw_root: Path, before: dt.date) -> Task:
    """After an update of the days after before: the days up to it of the stocks picked since then alone."""
    path = BaoStockRaw(raw_root).stock_basic
    basic = _table(path, tables.BASIC_FIELDS) if path.exists() else scope.NO_STOCKS
    held, members = scope.held(store), store.read_table("index_members")
    days = store.read_table("calendar")["date"].to_list()
    was, now = (scope.due(held, day, basic, members) for day in (before, days[-1]))
    return Task("members_joined", days, scope.owed(was, now, scope.first_bars(store), days, basic))


def merge(store: Store, raw_root: Path, task: Task) -> pl.DataFrame:
    """Do the task and commit it, then the limit check; Stop when an input cannot be used. Returns (code, date,
    preclose_source) of each derived preclose, as reference.merge does."""
    check_overrides(store)
    inputs, histories = _read(BaoStockRaw(raw_root), task)
    source = f"baostock@{inputs.version}"
    screened = {code: _screen(code, rows, task.wanted[code], source) for code, rows in histories.items()}
    seen = {code: set(days) for code, (_, days) in screened.items() if days}
    first, extending = store.manifest() is None, task.kind == "scope_extend"
    fetched = _delivered(task, seen)
    traded = any(row["volume"] not in ("", "0") for found, _ in screened.values() for row in found.rows)
    if not (fetched or extending) or (first and not traded):
        raise Stop("no_bars", "no stock has a bar in the days")
    found = [s for s, _ in screened.values()]
    held = [] if first else store.read_table("calendar")["date"].to_list()
    calendar = sorted({*held, *fetched})
    rows = _on_trading_days([row for s in found for row in s.issues], calendar)
    if not seen:  # a scope whose stocks did not trade then
        years = {"first_year": task.days[0].year, "last_year": task.days[-1].year, "days": 0}
        store.commit(
            as_meta(task.layers),
            upsert={"data_issues": pl.DataFrame(rows, schema=DATA_ISSUES.schema)},
            reason=task.kind,
            reason_params={"name": task.name} | years,
        )
        return pl.DataFrame(schema=preclose.SOURCES)
    until = (fetched or task.days)[-1]
    codes, bad = sorted(seen), _unusable(inputs, sorted(seen))
    stored = set() if first else set(store.read_table("adj_factor", columns=["code"])["code"])
    rebuilt = [code for code in codes if code not in bad or code not in stored]
    rows += [_factor_issue(code, check, row, calendar[-1], source) for code, (check, row) in bad.items()]
    cells = _cells(s.dropped for s in found), _cells(s.no_status for s in found)
    daily = _daily(found, source, FIELDS).sort("date", "code")
    passes, derived = _passes(store, task, seen, fetched), []
    base = {} if first else {name: store.read_table(name) for name in ("adj_factor", "data_issues")}
    with tempfile.TemporaryDirectory(prefix="app-history-raw-", ignore_cleanup_errors=True) as scratch:
        usable = _sanitized(Path(scratch), inputs, [], bad, rebuilt)
        for n, (days, some) in enumerate(passes, start=1):
            part = daily.filter(
                pl.col("date").is_in(days) & (pl.lit(True) if some is None else pl.col("code").is_in(some))
            )
            plan = plan_merge(
                store, usable, days=days, codes=some, factor_codes=rebuilt, first=first and n == 1, daily=part
            )
            derived.append(preclose.derive(plan, store, {}, source, codes if some is None else some))
            reason, params = task.kind, {"count": len(codes)}
            other = []
            if n == len(passes):
                other = _other_tables(plan, inputs, fetched or task.days, source)
                other = [row | {"date": calendar[-1]} if row["table"] == "securities" else row for row in other]
                if task.spans:
                    new = _through(task.spans[0], until)
                    plan.replace["index_members"] = new if first else _members(store, new, held[0])
                    other += task.spans[1]
                    reason, params = _reason(first, fetched)
                if task.layers:
                    layers = task.layers if extending else [*task.layers[:-1], Layer(task.layers[-1].scope, fetched[0])]
                    plan.meta |= as_meta(layers)
            _finish(plan, rows + other + _flagged(plan, source), *cells)
            apply_merge(store, plan, reason=reason, params=params)
            _forget_factors(store, base, {code for _, later in passes[n:] for code in later})
    _early_rows(store, base.get("data_issues"))
    check_store(store, commit=True)
    return pl.concat(derived)


def _delivered(task: Task, seen: dict[str, set]) -> list[dt.date]:
    """The task's days from the first some stock has a row for to the last, or to the version's first: wequant leaves
    out those in between that no stock has a row for."""
    given = [day for day in task.days if any(day in days for days in seen.values())]
    last = task.days[-1] if task.kind == "history_backfill" else max(given, default=None)
    return [day for day in task.days if given and given[0] <= day <= last]


def _passes(
    store: Store, task: Task, seen: dict[str, set], fetched: list[dt.date]
) -> list[tuple[list[dt.date], list | None]]:
    """The merges a task takes: its new days (of every stock: None), then the version's days of the stocks with a row
    on them, those over the same days together."""
    stored = store.read_table("calendar")["date"].to_list() if store.manifest() else []
    new = [day for day in fetched if day not in stored]
    alike: dict[tuple, list[str]] = {}
    for code, days in sorted(seen.items()):
        window = tuple(day for day in stored if day in task.wanted[code])
        if days & set(window):
            alike.setdefault(window, []).append(code)
    return [*([(new, None)] if new else []), *((list(window), codes) for window, codes in alike.items())]


def _members(store: Store, new: pl.DataFrame, first: dt.date) -> pl.DataFrame:
    """The index_members of the version whose first day was first, with those new of the days before it: a member on
    that day and the trading day before it has one span over both. What the version had of days before its first, on
    which no stock had a row, new tells anew."""
    member, stored = ["index_code", "code"], store.read_table("index_members")
    stored = stored.filter(pl.col("end_date") >= first).with_columns(pl.col("start_date").clip(lower_bound=first))
    before = max(day for day in store.read_table("calendar")["date"] if day < first)
    on_first = stored.filter(pl.col("start_date") == first).select(*member, until="end_date")
    on_both = new.filter(pl.col("end_date") == before).join(on_first, on=member)
    grown = on_both.with_columns(end_date="until").select(new.columns)
    rest = stored.join(on_both.with_columns(start_date=pl.lit(first)), on=[*member, "start_date"], how="anti")
    return pl.concat([new.join(on_both, on=[*member, "start_date"], how="anti"), grown, rest]).sort(pl.all())


def _forget_factors(store: Store, base: dict[str, pl.DataFrame], codes: set[str]) -> None:
    """The factors and factor issues of codes as they were in base: their last merge alone, which has all their bars,
    says which events are new."""
    if not codes:
        return
    tables = {}
    for name, own in (("adj_factor", pl.lit(True)), ("data_issues", pl.col("table") == "adj_factor")):
        theirs = pl.col("code").is_in(codes) & own
        parts = [store.read_table(name).filter(~theirs), *([base[name].filter(theirs)] if base else [])]
        tables[name] = pl.concat(parts).sort(TABLES[name].key)
    store.commit({}, replace=tables, reason="limit_check")


def _early_rows(store: Store, base: pl.DataFrame | None) -> None:
    """before_first_bar rows as one merge leaves them: none of a status row that is there again, and the first bar
    each names the one its stock has in the end, base's rows apart."""
    known = set() if base is None else set(base.select("code", "date", "detail").rows())
    issues, status = store.read_table("data_issues"), store.read_table("daily_status", columns=KEY)
    early = pl.col("kind") == "before_first_bar"
    kept = issues.filter(early).join(status, on=KEY, how="anti").to_dicts()
    firsts = dict(store.read_table("securities").select("code", "first_date").rows())
    for row in kept:
        detail = json.loads(row["detail"])
        new = (row["code"], row["date"], row["detail"]) not in known
        if new and row["code"] in firsts:
            row["detail"] = json.dumps(detail | {"first_date": firsts[row["code"]].isoformat()})
    table = pl.concat([issues.filter(~early), pl.DataFrame(kept, schema=issues.schema)])
    store.commit({}, replace={"data_issues": table.sort(TABLES["data_issues"].key)}, reason="limit_check")


def _on_trading_days(rows: list[dict], calendar: list[dt.date]) -> list[dict]:
    """The issues of the histories' rows, each on a day of the calendar: the last one up to its own, else the first.
    One per stock, day and kind stays, the first."""
    placed = {}
    for row in rows:
        day = max((day for day in calendar if day <= row["date"]), default=calendar[0])
        placed.setdefault((row["table"], row["code"], day, row["kind"]), row | {"date": day})
    return list(placed.values())


def _source(raw: BaoStockRaw) -> str:
    [version] = pl.read_parquet(raw.stock_basic, columns=["_baostock_version"])["_baostock_version"].unique()
    return f"baostock@{version}"


def _days(days: Iterable[dt.date]) -> list[dt.date]:
    """The days in order, each once; Stop when there is none."""
    if not (found := sorted(set(days))):
        raise Stop("no_days", "no day to build")
    return found


def _read(raw: BaoStockRaw, task: Task) -> tuple[Inputs, dict[str, list[dict]]]:
    """The raw tables of a task, and each stock's history rows (none without a file); Stop when a table's fields are
    not its request's."""
    histories, versions = {}, set()
    for code, days in task.wanted.items():
        if (path := raw.history(code, days[0], days[-1])).exists():
            frame = _table(path, FIELDS)
            histories[code] = _rows(frame)
            versions |= set(frame["_baostock_version"])
    own = {c: _rows(_table(p)) if (p := raw.adjust_factor(c)).exists() else None for c in histories}
    inputs = Inputs({}, {}, own, _newest(versions or {"0"}))
    if raw.stock_basic.exists():
        inputs.basic = _rows(_table(raw.stock_basic, tables.BASIC_FIELDS))
    for index in OFFERED:
        if (path := raw.index(index, task.days[0], task.days[-1])).exists():
            inputs.index_bars[index] = _rows(_table(path, tables.INDEX_FIELDS))
    return inputs, histories


def _spans(
    raw: BaoStockRaw, days: list[dt.date], source: str, after: dt.date | None = None
) -> tuple[pl.DataFrame, list[dict]]:
    """index_members over days of the member lists on disk, each asked for as of the day its file names, one of days or
    after, the version's first day, whose list may date from before it; the lists' issues, a code that is no stock's
    once. A version that begins without a usable list has none of its days told anew (crates/wq-data's members.rs)."""
    spans, issues, seen = [pl.DataFrame(schema=TABLES["index_members"].schema)], [], set()
    for index in OFFERED:
        # sure: the last day with a usable list; begun: the first of days after it, where the next is none, and why
        lists, sure, begun = {}, dt.date.min, None
        for day in [*days, *([after] if after else [])]:
            if (path := raw.members(index, day)).exists():
                rows = _rows(_table(path, tables.MEMBER_FIELDS))
                listed, members, found = tables.member_list(index, rows, day, source)
                issues += [i for i in found if i["kind"] != "invalid_member_code" or i["code"] not in seen]
                seen |= {i["code"] for i in found}
                if listed is not None:
                    counts = min(listed, day)
                    lists[counts] = members
                    issues += _unlisted(index, begun, [d for d in days if d < counts], source)
                    sure, begun = day, None
                elif found := tables.unusable(index, rows, day):
                    kept = bool(lists) and bool(lists[max(lists)])
                    unsure = [d for d in days if d > sure and d >= min(day, MEMBERS_SINCE[index])]
                    if unsure and begun is None:
                        begun = unsure[0], found | {"kept": kept}
        issues += _unlisted(index, begun, days, source)
        for day, members in lists.items():
            issues += tables.member_count(index, day, members, source) if day <= days[-1] else []
        spans.append(spans_from_lists(stored_as(index), lists, days))
    return pl.concat(spans), issues


def _unlisted(index: str, begun: tuple[dt.date, dict] | None, days: list[dt.date], source: str) -> list[dict]:
    """The issue of the days without a usable list from the day begun names to the last of days, if there is one."""
    if begun is None or not days or days[-1] < begun[0]:
        return []
    return tables.unlisted(index, *begun, days[-1], source)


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
