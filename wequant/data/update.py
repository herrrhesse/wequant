"""The daily update (S2.5): BaoStock's day snapshots after the store's last trading day, fetched into the raw layer and
merged as one version, with names, official dates, and the bars and members of the offered indexes (CSI 300 and CSI
500, round 3) refreshed; other indexes' stored rows stay as they are.

Each day costs two requests (the snapshot and its adjustment events); the calendar, stock_basic and each offered index's
bars and member list cost one per update, and a code new to the store or without a factor file one more. A day BaoStock has not published
yet ends the fetch, and the days before it are merged. A conflict the merge cannot settle becomes a proposed
resolution in the data root's file and stops the update with the store unchanged until the user decides.
"""

from __future__ import annotations

import datetime as dt
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from functools import partial
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path
from typing import NamedTuple

import polars as pl

from wequant.data.files import check_inside
from wequant.data.indexes import MEMBER_QUERIES, OFFERED, stored_as
from wequant.data.members import member_rows
from wequant.data.merge import apply_merge, plan_merge
from wequant.data.merge.daily import read_daily, read_history
from wequant.data.merge.propose import propose
from wequant.data.merge.resolutions import add, default_path
from wequant.data.merge.resolutions import load as load_resolutions
from wequant.data.names import basic_rows, with_basic
from wequant.data.pace import Shares, seconds_left
from wequant.data.raw import BaoStockRaw, raw_frame
from wequant.data.schema import TABLES
from wequant.data.scope import Scope, layers
from wequant.data.sources.baostock import (
    FIRST_DAY,
    HISTORY_FIELDS,
    INDEX_FIELDS,
    BaoStock,
    from_baostock,
    parse_index,
    to_baostock,
)
from wequant.data.store import Store, exclusive

SHANGHAI = dt.timezone(dt.timedelta(hours=8), "Asia/Shanghai")  # no daylight saving since 1991; Windows has no tz data
PUBLISHED = dt.time(18, 0)  # Shanghai time by which BaoStock has loaded a day's bars (about 17:30)
STAGES = (
    "update_calendar",
    "update_snapshot",
    "update_stocks",
    "update_factors",
    "update_indexes",
    "update_merge",
    "update_commit",
    "update_join",
)
SECONDS_PER_DAY = 60.0  # one day's cross-section of every stock (59.8 s, S2.11 probe of 2026-11-14)
SECONDS_PER_STOCK = 0.8  # one stock's days (0.3 to 1.5 s, the same probe)
FACTOR_SECONDS = 0.5  # one stock's factor history
FACTORS_PER_DAY = 20  # stocks with an adjustment event a trading day (21 a day over the year to 2026-11-06)
EXPECTED = {  # the seconds of the stages after the factors (the calendar, one request first, counts as none)
    "update_indexes": 5.0,  # stock_basic, two member lists, two indexes' bars
    "update_merge": 10.0,  # 3.5 to 4.4 s on a full-market copy (2026-12-12); more with factor rebuilds or slow disks
    "update_commit": 5.0,  # 0.7 to 6.4 s, the same measure
}


class Step(NamedTuple):
    """Where an update is: a STAGES code, the share done and the stage's params."""

    stage: str
    fraction: float
    params: dict


class Progress:
    """An update's say: each stage takes its part of the whole by its expected seconds, spread anew as the work ahead
    becomes known; the share done never goes back and each step carries the seconds left."""

    def __init__(self, say: Callable[[Step], None], clock: Callable[[], float] = time.monotonic):
        self.say, self.clock, self.began, self.done = say, clock, clock(), 0.0
        self.shares = Shares({STAGES[0]: 1.0})

    @classmethod
    def of(cls, progress: Callable[[Step], None] | Progress | None) -> Progress:
        """progress itself when it is one (an update and the join after it share one), else one telling it."""
        return progress if isinstance(progress, Progress) else cls(progress or (lambda step: None))

    def plan(self, expected: dict[str, float]) -> None:
        """Spread what is left among the stages ahead by their expected seconds."""
        self.shares = Shares(expected, start=self.done)

    def __call__(self, stage: str, part: float = 0.0, params: dict | None = None) -> None:
        self.done = max(self.done, self.shares.at(stage, part))
        left = seconds_left(self.done, self.clock() - self.began)
        self.say(Step(stage, self.done, {**(params or {}), "eta_seconds": left}))


@dataclass
class Rows:
    """The snapshot stage counted in rows: those fetched on the days done, and those a day is expected to have (the
    previous day's count) until its last page gives its own."""

    progress: Progress
    days: int
    expected: int
    fetched: int = 0

    def say(self, n: int, day: dt.date, rows: int, last: bool = False) -> None:
        """Day n (from 0) has rows so far; last once its last page is in."""
        per_day = rows if last else max(rows, self.expected)
        part = 1.0 if last else min(rows / max(self.expected, 1), 1.0)
        params = {
            "day": day.isoformat(),
            "day_n": n + 1,
            "days": self.days,
            "day_rows": rows,
            "day_total": per_day,
            "rows": self.fetched + rows,
            "rows_total": self.fetched + per_day * (self.days - n),
        }
        self.progress(STAGES[1], (n + part) / self.days, params)
        if last:
            self.fetched, self.expected = self.fetched + rows, rows


class UpdateCancelled(Exception):
    """The update stopped at its cancel signal; the store is unchanged."""


class RawRejected(ValueError):
    """BaoStock answered with rows dated other than the day asked for; nothing is written."""


@dataclass
class Outcome:
    """What one update did: updated, up_to_date, not_published or conflicts."""

    status: str
    base_version: int
    version: int | None = None  # the new version, when updated
    days: list[dt.date] = field(default_factory=list)  # merged, or held back by conflicts
    waiting: dt.date | None = None  # the first day BaoStock has not published
    proposed: int = 0  # resolutions proposed for conflicts
    unresolved: int = 0
    issues: dict[str, int] = field(default_factory=dict)  # this run's data_issues rows by kind
    indexes: dict[str, int] = field(default_factory=dict)  # index rows added, by code
    members: dict[str, int] = field(default_factory=dict)  # member spans grown or started, by index
    requests: int = 0
    joined: int = 0  # new members whose history was added after the update (S2.11)


def update(
    store: Store,
    source: BaoStock,
    now: dt.datetime,
    progress: Callable[[Step], None] | None = None,
    cancel: Callable[[], bool] | None = None,
) -> Outcome:
    """Fetch and merge the trading days after the store's last one up to the latest closed day as of now."""
    raw, say, cancel = BaoStockRaw.at(store.home), Progress.of(progress), cancel or (lambda: False)
    base = store.manifest()
    if base is None:
        raise ValueError(f"{store.home} has no committed version to update")
    check_inside(store.home, [raw.root, *(store.home / table for table in base["tables"]), store.home / "manifests"])
    raw.root.mkdir(parents=True, exist_ok=True)
    with exclusive(raw.root / ".lock"):  # one BaoStock session: the backfill and refetch hold it too
        say(STAGES[0])
        last = store.read_table("calendar", columns=["date"], manifest=base)["date"].max()
        due = due_days(refresh(source, raw, last, now), last, now)
        outcome = Outcome("up_to_date", base["version"])
        if due:
            outcome = _merge(store, source, raw, base, due, now, say, cancel)
    outcome.requests = source.requests
    return outcome


def due_days(trade_dates: pl.DataFrame, last: dt.date, now: dt.datetime) -> list[dt.date]:
    """Trading days after last up to the latest closed one: today only once PUBLISHED has passed in Shanghai."""
    local = now.astimezone(SHANGHAI)
    latest = local.date() if local.time() >= PUBLISHED else local.date() - dt.timedelta(days=1)
    days = trade_dates.filter(pl.col("is_trading_day") == "1")["calendar_date"].str.to_date()
    return sorted(d for d in days if last < d <= latest)


def refresh(source: BaoStock, raw: BaoStockRaw, last: dt.date, now: dt.datetime) -> pl.DataFrame:
    """BaoStock's trading calendar from the start of last's year to the end of next year, written into
    raw/baostock/meta/trade_dates.parquet over those days; earlier rows stay, each row naming the request it came from."""
    start, end = dt.date(last.year, 1, 1), dt.date(now.astimezone(SHANGHAI).year + 1, 12, 31)
    fresh = _response(source, "query_trade_dates", {"start_date": start.isoformat(), "end_date": end.isoformat()})
    if raw.trade_dates.exists():
        earlier = pl.read_parquet(raw.trade_dates).filter(pl.col("calendar_date") < start.isoformat())
        fresh = pl.concat([earlier, fresh], how="diagonal")
    raw.write(raw.trade_dates, fresh)
    return fresh


def _merge(store, source, raw, base, due, now, say, cancel) -> Outcome:
    """Fetch the due days (by stock for a small list, else by day), then plan, check and commit their merge."""
    stocks = _by_stock(store, base, due)
    if stocks is None:
        say.plan(_expected(STAGES[1], len(due) * SECONDS_PER_DAY, len(due) * FACTORS_PER_DAY))
        rows = Rows(say, len(due), _day_rows(store, base, raw))
        days, waiting = _fetch_days(source, raw, due, rows, cancel)
        daily = read_daily(raw, days) if days else None
    else:
        say.plan(_expected(STAGES[2], len(stocks) * SECONDS_PER_STOCK, len(due) * FACTORS_PER_DAY))
        days, waiting, daily = _fetch_stocks(source, raw, stocks, due, say, cancel)
    if not days:
        return Outcome("not_published", base["version"], waiting=waiting)
    basic = _fetch(source, raw, raw.stock_basic, "query_stock_basic", {}, force=True)
    members = _fetch_members(source, raw, store, base, days)
    kept = _in_scope(store, base, members, days[-1])
    listed = set(daily["code"])
    codes = [code for code in _factor_codes(store, base, raw, days, listed) if kept is None or code in kept]
    missing = [code for code in codes if not raw.adjust_factor(code).exists()]
    say.plan(_expected(None, 0.0, len(missing), _joining(store, base, members, days[-1])))
    _fetch_factors(source, raw, missing, now, say, cancel)
    indexes = _fetch_indexes(source, raw, days, say)
    say(STAGES[5])
    daily = daily if kept is None else daily.filter(pl.col("code").is_in(sorted(kept)))
    plan = plan_merge(store, raw, days=days, factor_codes=codes, daily=daily)
    if plan.unresolved.height:
        path = default_path(store.home)
        proposed = add(path, propose(store, raw, days, load_resolutions(path)))
        held = {"days": days, "waiting": waiting, "proposed": proposed, "unresolved": plan.unresolved.height}
        return Outcome("conflicts", base["version"], **held)
    plan.replace["securities"] = with_basic(plan.replace["securities"], basic_rows(basic))
    plan.upsert["index_bars"] = indexes
    plan.upsert["index_members"] = pl.concat(members.values())
    _check(cancel)
    say(STAGES[6])
    result = apply_merge(store, plan, reason="daily_update")
    say(STAGES[6], 1.0)
    added = dict(indexes.group_by("code").len().sort("code").rows())
    issues = dict(plan.issues.group_by("kind").len().sort("kind").rows())
    spans = {index: rows.height for index, rows in members.items() if rows.height}
    held = {"issues": issues, "indexes": added, "members": spans}
    return Outcome("updated", base["version"], result.version, days, waiting, **held)


def _in_scope(store: Store, base: dict, members: dict[str, pl.DataFrame], last: dt.date) -> set[str] | None:
    """The stocks an update keeps for a data root whose widest layer is not every stock (S2.11): those with bars, the
    members of its indexes on the last new day, and its listed stocks; None: every stock."""
    scope = _widest(store, base)
    if scope.all:
        return None
    held = set(store.read_table("securities", columns=["code"], manifest=base)["code"])
    return held | _picked(scope, members, last)


def _joining(store: Store, base: dict, members: dict[str, pl.DataFrame], last: dt.date) -> int:
    """How many stocks the join after the update adds (S2.11): those the widest layer picks on the last new day that
    have no bars yet."""
    scope = _widest(store, base)
    if scope.all:
        return 0
    had = set(store.scan("bars", columns=["code"], manifest=base).select(pl.col("code").unique()).collect()["code"])
    return len(_picked(scope, members, last) - had)


def _picked(scope: Scope, members: dict[str, pl.DataFrame], last: dt.date) -> set[str]:
    """The members of scope's indexes on day last, and its listed stocks."""
    current = {
        code
        for index in scope.indexes
        if index in members
        for code in members[index].filter(pl.col("end_date") == last)["code"]
    }
    return current | set(scope.stocks)


def _widest(store: Store, base: dict) -> Scope:
    """The scope of base's widest layer, the one reaching its first day."""
    first = store.read_table("calendar", columns=["date"], manifest=base)["date"].min()
    return layers(base, first)[0].scope


def _by_stock(store: Store, base: dict, due: list[dt.date]) -> list[str] | None:
    """The stocks of a data root whose widest layer is a list alone, short enough that fetching each stock's days costs
    less than each day's cross-section (S2.11); None otherwise."""
    scope = _widest(store, base)
    if scope.all or scope.indexes or len(scope.stocks) * SECONDS_PER_STOCK >= len(due) * SECONDS_PER_DAY:
        return None
    return list(scope.stocks)


def _fetch_stocks(source, raw, stocks, due, say, cancel) -> tuple[list[dt.date], dt.date | None, pl.DataFrame]:
    """Each stock's rows over the due days and each such day's adjustment events: (the days up to the last with a
    row, the first due day after it, the rows)."""
    window = {"start_date": due[0].isoformat(), "end_date": due[-1].isoformat(), "frequency": "d", "adjustflag": "3"}
    paths = []
    for n, code in enumerate(stocks):
        _check(cancel)
        say(STAGES[2], n / len(stocks), {"code": code, "done": n, "total": len(stocks)})
        paths.append(raw.history(code, due[0], due[-1]))
        params = {"code": to_baostock(code), "fields": HISTORY_FIELDS, **window}
        _fetch(source, raw, paths[-1], "query_history_k_data_plus", params, empty=True)
    daily = read_history(paths, due)
    last = daily["date"].max()
    days = [day for day in due if last is not None and day <= last]
    for day in days:
        _fetch(
            source,
            raw,
            raw.daily_factor(day),
            "query_daily_adjust_factor",
            {"date": day.isoformat()},
            empty=True,
            day=day,
        )
    say(STAGES[2], 1.0, {"code": stocks[-1], "done": len(stocks), "total": len(stocks)})
    return days, next((day for day in due if day not in days), None), daily.filter(pl.col("date").is_in(days))


def _fetch_days(source, raw, due, rows: Rows, cancel) -> tuple[list[dt.date], dt.date | None]:
    """(days whose snapshot and events are on disk, in order; the first day BaoStock has not published), rows told
    after each page."""
    days = []
    for n, day in enumerate(due):
        _check(cancel)
        rows.say(n, day, 0)
        params = {"date": day.isoformat()}
        found = _fetch(
            source,
            raw,
            raw.daily(day),
            "query_daily_history_k_AStock",
            params,
            day=day,
            on_page=partial(rows.say, n, day),
        )
        if found is None:
            return days, day
        _fetch(source, raw, raw.daily_factor(day), "query_daily_adjust_factor", params, empty=True, day=day)
        rows.say(n, day, found.height, last=True)
        days.append(day)
    return days, None


def _expected(fetch: str | None, seconds: float, factors: int, joining: int = 0) -> dict[str, float]:
    """Expected seconds of the stages ahead: the fetch's (none once done), factors histories', the rest, then the join
    of joining new members (its own fetch, merge and commit)."""
    ahead = {fetch: seconds} if fetch else {}
    rest = {stage: EXPECTED[stage] for stage in STAGES[4:7]}
    join = sum(join_expected(joining).values()) if joining else 0.0
    return ahead | {STAGES[3]: factors * FACTOR_SECONDS} | rest | {STAGES[7]: join}


def join_expected(stocks: int) -> dict[str, float]:
    """Expected seconds of a join of stocks new members: their histories, then their merge and commit."""
    return {STAGES[7]: stocks * SECONDS_PER_STOCK, STAGES[5]: EXPECTED[STAGES[5]], STAGES[6]: EXPECTED[STAGES[6]]}


def _day_rows(store, base, raw) -> int:
    """Rows the first due day's snapshot is expected to have: the last stored day's snapshot, else the stocks listed
    in the latest stock_basic, else those with bars on the last stored day."""
    last = store.read_table("calendar", columns=["date"], manifest=base)["date"].max()
    if raw.daily(last).exists():
        return pl.scan_parquet(raw.daily(last)).select(pl.len()).collect().item()
    if raw.stock_basic.exists():
        basic = pl.read_parquet(raw.stock_basic, columns=["type", "status"])
        return basic.filter((pl.col("type") == "1") & (pl.col("status") == "1")).height
    return store.scan("bars", columns=["code"], start=last, end=last).select(pl.len()).collect().item()


def _factor_codes(store, base, raw, days, listed: set[str]) -> list[str]:
    """Stocks whose factors the merge rebuilds: those with an event on the days, and those of the days' rows (listed)
    new to the store."""
    stored = set(store.read_table("securities", columns=["code"], manifest=base)["code"])
    events = {from_baostock(code) for day in days for code in _codes(raw.daily_factor(day))}
    return sorted((events & (listed | stored)) | (listed - stored))


def _fetch_factors(source, raw, missing, now, say, cancel) -> None:
    """Each code's factor history, for the codes without a factor file."""
    end = now.astimezone(SHANGHAI).date().isoformat()
    for n, code in enumerate(missing):
        _check(cancel)
        say(STAGES[3], n / len(missing), {"done": n, "total": len(missing)})
        params = {"code": to_baostock(code), "start_date": FIRST_DAY, "end_date": end}
        _fetch(source, raw, raw.adjust_factor(code), "query_adjust_factor", params, empty=True)


def _fetch_indexes(source, raw, days, say) -> pl.DataFrame:
    """index_bars rows of the days for each offered index."""
    say(STAGES[4])
    codes = OFFERED
    window = {"start_date": days[0].isoformat(), "end_date": days[-1].isoformat(), "frequency": "d", "adjustflag": "3"}
    frames = [pl.DataFrame(schema=TABLES["index_bars"].schema)]
    for code in codes:
        params = {"code": to_baostock(code), "fields": INDEX_FIELDS, **window}
        path = raw.index(code, days[0], days[-1])
        response = _fetch(source, raw, path, "query_history_k_data_plus", params, empty=True)
        if response.height:
            source_name = f"baostock@{response['_baostock_version'].first()}"
            frames.append(parse_index(response, source_name).filter(pl.col("date").is_in(days)))
    return pl.concat(frames)


def _fetch_members(source, raw, store, base, days) -> dict[str, pl.DataFrame]:
    """index_members rows to upsert for each offered index, from its member list as of the last day; an index whose
    list comes back empty keeps its spans as they are."""
    spans = store.read_table("index_members", manifest=base)
    before = store.read_table("calendar", columns=["date"], manifest=base)["date"].max()
    found = {}
    for index in OFFERED:
        params = {"date": days[-1].isoformat()}
        listed = _fetch(source, raw, raw.members(index, days[-1]), MEMBER_QUERIES[index], params, empty=True)
        if listed.height:
            day = dt.date.fromisoformat(listed["updateDate"].max())
            codes = [from_baostock(code) for code in listed["code"]]
            found[index] = member_rows(spans, stored_as(index), codes, day, before, days)
    return found or {"": pl.DataFrame(schema=TABLES["index_members"].schema)}


def _fetch(source, raw, path, method, params, force=False, empty=False, day=None, on_page=None) -> pl.DataFrame | None:
    """The response of one query, written to path; a file already there is read instead unless force. None for an
    empty answer unless empty; RawRejected for rows dated other than day. on_page: as BaoStock.query's."""
    if path.exists() and not force:
        return pl.read_parquet(path)
    frame = _response(source, method, params, on_page)
    if not frame.height and not empty:
        return None
    dated = next((c for c in ("date", "dividOperateDate") if c in frame.columns), None)
    if day is not None and dated and (frame[dated] != day.isoformat()).any():
        raise RawRejected(f"{method} for {day}: rows dated other days")
    raw.write(path, frame)
    return frame


def _response(source: BaoStock, method: str, params: dict, on_page=None) -> pl.DataFrame:
    """One query's answer as the raw layer keeps it: string columns plus the request, time and BaoStock version."""
    fields, rows = source.query(method, on_page=on_page, **params)
    frame = pl.DataFrame(rows, schema={f: pl.String for f in fields}, orient="row")
    request = f"{method}({', '.join(f'{key}={value}' for key, value in params.items())})"
    return raw_frame(frame, request, _baostock_version())


def _codes(path: Path) -> list[str]:
    frame = pl.read_parquet(path)
    return frame["code"].to_list() if "code" in frame.columns else []


def _check(cancel: Callable[[], bool]) -> None:
    if cancel():
        raise UpdateCancelled("update cancelled; the store is unchanged")


def _baostock_version() -> str:
    try:
        return version("baostock")
    except PackageNotFoundError:
        return "unknown"
