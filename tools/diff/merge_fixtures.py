"""Fixtures for wq-data's merge: synthetic WeQuant homes merged by the App's Python reference (tools.app_merge), each
version exported to the App format, so the files the Rust merge writes can be compared byte for byte.

One directory per case: base/ (the home exported as the App's version 1), scope.json (the home manifest's scope key,
null without one), expected/ (version 1 again, then one version per step), steps/<k>/merge.json ({"days",
"factor_codes", "client", "stop"}) and steps/<k>/raw/ (the step's raw tables as {"fields", "rows"}: daily/<day>.json,
daily_factor/<day>.json, adjust_factor/<code>.json). A step whose stop names a kind is refused with it and has no
version. flags.json at the root is the reference's flag table.

A step may merge histories (tools.app_merge.histories): its merge.json then has "histories": {"kind", "scope", "name",
"stocks"}, the kind first_build, backfill (both of the step's days), extend (from its first day on) or join (after an
update of the days after its last) and the stocks as {"code", "first", "last"} in the order they are downloaded. Its
raw/ holds history/<code>.json, with rows of other days too, and members_on/<index>/<day>.json instead of daily/ and
members/. A case may start with a first build: base/ is then empty and expected/ has no version before it.

Cases: plain days, factors, the adjustment check, limits, flagged rows, skipped rows and stocks, a chain of two
updates, derived precloses, updates of narrower data scopes, first builds, earlier history, new members' history, and
one per stop. Every home but a build's holds a Beijing stock the merge leaves alone; some have a data scope (SCOPES),
which every version after them keeps or widens.

Synthetic data only, fixed seeds; generated, not committed (D20): uv run python -m tools.fixtures merge.
"""

from __future__ import annotations

import datetime as dt
import json
import shutil
import tempfile
from collections.abc import Callable
from dataclasses import dataclass, field, replace
from pathlib import Path

import numpy as np
import polars as pl

from tools.app_export.export import export
from tools.app_merge import flags, histories, tables
from tools.app_merge.preclose import half_up_fen
from tools.app_merge.reference import FACTOR_FIELDS, SNAPSHOT_FIELDS, Stop, merge
from tools.app_merge.refill import refill
from tools.app_merge.tables import MEMBER_FIELDS
from wequant.data.codes import board
from wequant.data.delistings import OVERRIDES
from wequant.data.indexes import OFFERED
from wequant.data.raw import BaoStockRaw
from wequant.data.schema import TABLES
from wequant.data.scope import ALL, Layer, Scope, as_meta
from wequant.data.store import Store
from wequant.rules.tables import check_store

STAMP = "2026-01-01T00:00:00+00:00"  # every version's created_at and every manifest's clock
STAMPED = "fixture"  # every code_version a version file records
CLIENT = "0.9.4"
KEY = ["code", "date"]
BASE = [d for d in pl.date_range(dt.date(2026, 10, 12), dt.date(2026, 11, 6), eager=True).to_list() if d.weekday() < 5]
NEW = [dt.date(2026, 11, 9), dt.date(2026, 11, 10), dt.date(2026, 11, 11)]
BJ = "830010.BJ"
NAME = "我的股票"  # what the user calls a scope added


@dataclass
class Bar:
    open: int
    high: int
    low: int
    close: int
    preclose: int | None
    volume: int
    amount: float
    turn: float


@dataclass
class Table:
    rows: list[dict]
    fields: tuple[str, ...] = SNAPSHOT_FIELDS


@dataclass
class Step:
    days: list[dt.date]
    factor_codes: list[str] = field(default_factory=list)
    daily: dict[dt.date, Table] = field(default_factory=dict)
    daily_factor: dict[dt.date, Table] = field(default_factory=dict)
    adjust_factor: dict[str, Table] = field(default_factory=dict)
    stock_basic: Table | None = None
    index_bars: dict[str, Table] = field(default_factory=dict)
    members: dict[str, Table] = field(default_factory=dict)
    overrides: str | None = None  # the overrides file's new text, put in both homes before the step
    stop: str | None = None
    refill: bool = False  # the days are the version's: refill them (tools.app_merge.refill)
    histories: str | None = None  # a merge of histories: first_build, backfill, extend or join
    scope: Scope | None = None  # that of a first build, or the one an extend adds
    history: dict[str, Table] = field(default_factory=dict)  # each stock's rows, of any days
    members_on: dict[str, dict[dt.date, Table]] = field(default_factory=dict)  # each index's lists by the day asked for


def write(out: Path) -> None:
    """Every case under out, and flags.json."""
    out.mkdir(parents=True, exist_ok=True)
    flags.write_json(out / "flags.json")
    with tempfile.TemporaryDirectory(prefix="wq-merge-", ignore_cleanup_errors=True) as scratch:
        for name, (seed, case) in CASES.items():
            _case(out / name, Path(scratch) / name, seed, case)


def _case(out: Path, scratch: Path, seed: int, case: Callable[[Market], list[Step]]) -> None:
    """Build the base home, export it, then run each step and export the version it makes. An export keeps the last
    versions only: expected/ gathers the files of every one."""
    store = Store(scratch / "home", clock=lambda: STAMP)
    app = scratch / "app"
    market = Market(seed)
    steps = case(market)
    if steps[0].histories != "first_build":
        market.commit(store, SCOPES.get(out.name))
        _json(out / "scope.json", store.manifest().get("scope"))
        _export(store, out / "base", scratch)
        _export(store, app, scratch)
        shutil.copytree(app, out / "expected")
    else:
        (out / "base").mkdir(parents=True)
    derived = []  # (code, date, preclose_source) of every preclose the reference derived so far
    for k, step in enumerate(steps, start=1):
        raw = scratch / f"raw-{k}"
        task = _write_step(step, store, raw, out / "steps" / str(k))
        if step.overrides is not None:
            for home in (store.home, app, out / "expected"):
                _put_overrides(home, step.overrides)
        try:
            if step.histories:
                derived.append(histories.merge(store, raw, task or _task(step, store, raw)))
            elif step.refill:
                derived.append(refill(store, raw, step.days))
            else:
                derived.append(merge(store, raw, step.days, step.factor_codes))
        except Stop as stop:
            if stop.kind != step.stop or k != len(steps):
                raise
            continue
        if step.stop is not None:
            raise AssertionError(f"{out.name} step {k} should stop with {step.stop}")
        _export(store, app, scratch, pl.concat(derived).unique(KEY, keep="last", maintain_order=True))
        shutil.copytree(app, out / "expected", dirs_exist_ok=True)


def _put_overrides(home: Path, text: str) -> None:
    path = home / OVERRIDES
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def _export(store: Store, to: Path, scratch: Path, derived: pl.DataFrame | None = None) -> None:
    cache = Path(tempfile.mkdtemp(prefix="cache-", dir=scratch))
    export(store.home, to, cache=cache, created_at=STAMP, code_version_as=STAMPED, preclose_sources=derived)


def _write_step(step: Step, store: Store, raw_root: Path, out: Path) -> histories.Task | None:
    """The step's raw tables as the raw layer's files (for the reference) and as JSON (for Rust), and merge.json. The
    merge of histories it asks for, if one does not stop before it."""
    raw = BaoStockRaw(raw_root)
    tables = [
        *((raw.daily(d), out / "raw" / "daily" / f"{d}.json", t) for d, t in step.daily.items()),
        *((raw.daily_factor(d), out / "raw" / "daily_factor" / f"{d}.json", t) for d, t in step.daily_factor.items()),
        *(
            (raw.adjust_factor(c), out / "raw" / "adjust_factor" / f"{c}.json", t)
            for c, t in step.adjust_factor.items()
        ),
        *([(raw.stock_basic, out / "raw" / "stock_basic.json", step.stock_basic)] if step.stock_basic else []),
        *(
            (raw.index(c, step.days[0], step.days[-1]), out / "raw" / "index_bars" / f"{c}.json", t)
            for c, t in step.index_bars.items()
        ),
        *((raw.members(i, step.days[-1]), out / "raw" / "members" / f"{i}.json", t) for i, t in step.members.items()),
        *(
            (raw.members(i, day), out / "raw" / "members_on" / i / f"{day}.json", t)
            for i, asked in step.members_on.items()
            for day, t in asked.items()
        ),
    ]
    for parquet, text, table in tables:
        _write_table(raw, parquet, text, table)
    task = None
    if step.histories:
        try:
            task = _task(step, store, raw_root)
        except Stop:  # the merge stops there too
            pass
        for code, table in step.history.items():
            days = task.wanted.get(code) if task else None
            asked = raw.history(code, days[0], days[-1]) if days else None
            _write_table(raw, asked, out / "raw" / "history" / f"{code}.json", table)
    if step.overrides is not None:
        out.mkdir(parents=True, exist_ok=True)
        (out / "overrides.toml").write_text(step.overrides, encoding="utf-8", newline="\n")
    params = {"days": [d.isoformat() for d in step.days], "factor_codes": step.factor_codes, "client": CLIENT}
    if step.histories:
        wanted = task.wanted.items() if task else ()
        stocks = [{"code": c, "first": d[0].isoformat(), "last": d[-1].isoformat()} for c, d in wanted]
        scope = step.scope.as_json() if step.scope else None
        params["histories"] = {"kind": step.histories, "scope": scope, "name": NAME, "stocks": stocks}
    _json(out / "merge.json", params | {"stop": step.stop, "refill": step.refill})
    return task


def _write_table(raw: BaoStockRaw, parquet: Path | None, text: Path, table: Table) -> None:
    """A table as a raw file (None: BaoStock is not asked for it) and as JSON."""
    rows = [[row[f] for f in table.fields] for row in table.rows]
    if parquet is not None:
        frame = pl.DataFrame(rows, schema=dict.fromkeys(table.fields, pl.String), orient="row")
        raw.write(
            parquet,
            frame.with_columns(_request=pl.lit("fixture"), _fetched_at=pl.lit(STAMP), _baostock_version=pl.lit(CLIENT)),
        )
    _json(text, {"fields": list(table.fields), "rows": rows})


def _task(step: Step, store: Store, raw_root: Path) -> histories.Task:
    match step.histories:
        case "first_build":
            return histories.first_build(raw_root, step.days, step.scope)
        case "backfill":
            return histories.backfill(store, raw_root, step.days)
        case "extend":
            return histories.extend(store, raw_root, step.days[0], step.scope, NAME)
        case "join":
            return histories.join(store, raw_root, step.days[-1])
    raise ValueError(step.histories)


def _json(path: Path, value: dict | None) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, sort_keys=True) + "\n", encoding="utf-8", newline="\n")


# ------------------------------------------------------------------ the market a case builds


def fen(li: float) -> int:
    """A price in 厘 rounded to the fen."""
    return int(round(li / 10)) * 10


def price(li: int | None) -> str:
    """厘 as BaoStock prints a price: 10.0300."""
    return "" if li is None else f"{li // 1000}.{li % 1000:03d}0"


class Market:
    """The base home's rows, then the snapshot rows of later days, each stock's prices walking on from its last close."""

    def __init__(self, seed: int):
        self.rng = np.random.default_rng(seed)
        names = ("securities", "bars", "daily_status", "adj_factor", "data_issues", "index_bars", "index_members")
        self.rows = {name: [] for name in names}
        self.close: dict[str, int] = {}
        self.last: dict[str, Bar] = {}
        self.overrides: str | None = None  # the base home's overrides file

    def walk(self, pre: int) -> Bar:
        """A bar after an exchange preclose of pre 厘, inside its limits, its amount between low and high."""
        rng = self.rng
        close, open_ = fen(pre * (1 + rng.uniform(-0.02, 0.02))), fen(pre * (1 + rng.uniform(-0.01, 0.01)))
        high = max(open_, close) + 10 * int(rng.integers(0, 4))
        low = min(open_, close) - 10 * int(rng.integers(0, 4))
        volume = 100 * int(rng.integers(1_000, 100_000))
        return Bar(
            open_, high, low, close, pre, volume, round(volume * (low + high) / 2000, 2), round(rng.uniform(0.1, 5), 6)
        )

    def stock(self, code: str, close: int = 10_000, first: int = 0, **options) -> None:
        """A stock of the base from BASE[first]. Options: events ({index: factor}; at first, the first row's factor),
        adj_start ((index, factor) of a first adj_factor row placed elsewhere, the prices left alone), early (indexes
        before first with a suspended status row), suspended (indexes), unknown (indexes of an unknown preclose),
        breach (indexes of a high far above the limit), st (bool)."""
        events = options.get("events", {})
        factor, bar_days = events.get(first, 1.0), []
        start, start_factor = options.get("adj_start", (first, factor))
        self.rows["adj_factor"].append({"code": code, "ex_date": BASE[start], "factor": start_factor})
        for t in options.get("early", ()):
            self._status(code, BASE[t], 0, False)
        for t in range(first, len(BASE)):
            day = BASE[t]
            if t in options.get("suspended", ()):
                self._status(code, day, 0, options.get("st", False))
                continue
            if t in events and t != first:
                self.rows["adj_factor"].append({"code": code, "ex_date": day, "factor": events[t]})
            pre = fen(close * factor / events.get(t, factor))
            factor = events.get(t, factor)
            bar = self.walk(pre)
            if t in options.get("unknown", ()):
                bar = replace(bar, preclose=None)
            if t in options.get("breach", ()):
                bar = replace(bar, high=fen(pre * 1.4))
            self._bar(code, day, bar, options.get("st", False))
            close, bar_days = bar.close, [*bar_days, day]
        self.close[code] = close
        self._security(code, bar_days[0], bar_days[-1], BASE[first])

    def odd_fen(self, code: str) -> None:
        """Move the code's last base close up a fen when its fen count is even, so that half of it ends in 5 厘."""
        bar = next(r for r in reversed(self.rows["bars"]) if r["code"] == code)
        close = bar["close"] + 10 * (bar["close"] // 10 % 2 == 0)
        bar |= {"close": close, "high": max(bar["high"], close)}
        self.close[code] = close

    def index(self, code: str, close: int = 3_500_000) -> None:
        """An index of the base with a bar on every day."""
        for t, day in enumerate(BASE):
            price = close + 1_000 * t
            bar = {"open": price, "high": price + 500, "low": price - 500, "close": price}
            self.rows["index_bars"].append({"code": code, "date": day, **bar, "volume": 10**9, "amount": 1.5e10})

    def span(self, index_code: str, code: str, start: int, end: int) -> None:
        """A member span of the base from BASE[start] to BASE[end]."""
        self.rows["index_members"].append(
            {"index_code": index_code, "code": code, "start_date": BASE[start], "end_date": BASE[end]}
        )

    def unbarred(self, code: str, days: tuple[int, ...]) -> None:
        """A stock of the base with suspended status rows on those days and no bar at all."""
        for t in days:
            self._status(code, BASE[t], 0, False)
        self.rows["adj_factor"].append({"code": code, "ex_date": BASE[days[0]], "factor": 1.0})
        self._security(code, BASE[days[0]], BASE[days[-1]], BASE[days[0]])

    def _security(self, code: str, first: dt.date, last: dt.date, listed: dt.date) -> None:
        listing = {"list_date": listed, "delist_date": None, "name": f"股票{code[:6]}"}
        span = {"first_date": first, "last_date": last}
        self.rows["securities"].append({"code": code, "exchange": code[-2:], "board": board(code), **span, **listing})

    def issue(self, table: str, code: str, day: dt.date, kind: str, action: str, detail: dict | None) -> None:
        """A data_issues row of the base."""
        text = None if detail is None else json.dumps(detail, sort_keys=True)
        cell = {"table": table, "code": code, "date": day}
        self.rows["data_issues"].append({**cell, "kind": kind, "action": action, "detail": text})

    def commit(self, store: Store, scope: list[Layer] | None = None) -> None:
        """The base as one version (with scope's layers in its manifest), its limits checked; limit_breach rows asked
        for come after the check, as voids it did not make."""
        voids = [r for r in self.rows["data_issues"] if r["kind"] == "limit_breach"]
        rows = self.rows | {"data_issues": [r for r in self.rows["data_issues"] if r not in voids]}
        frames = {"calendar": pl.DataFrame({"date": BASE}), **{n: _frame(n, r) for n, r in rows.items()}}
        meta = {"source": "fixture", "last_trade_date": BASE[-1].isoformat()} | (as_meta(scope) if scope else {})
        store.commit(meta, replace={n: _typed(n, f) for n, f in frames.items()}, reason="demo")
        check_store(store, commit=True)
        if voids:
            table = pl.concat([store.read_table("data_issues"), _typed("data_issues", _frame("data_issues", voids))])
            store.commit({}, replace={"data_issues": table.sort(list(TABLES["data_issues"].key))}, reason="demo")
        if self.overrides is not None:
            _put_overrides(store.home, self.overrides)

    def traded(self, code: str, day: dt.date, pre: int | None = None, isST: str = "0", **text) -> dict:
        """A snapshot row of a traded day after the stock's last close (pre: another exchange preclose); text
        replaces fields' text."""
        bar = self.walk(self.close[code] if pre is None else pre)
        self.close[code], self.last[code] = bar.close, bar
        return row(code, day, bar, "1", isST) | text

    def idle(self, code: str, day: dt.date, tradestatus: str = "0", isST: str = "0") -> dict:
        """A snapshot row without trades (suspended by default) at the stock's last close."""
        pre = self.close[code]
        bar = Bar(pre, pre, pre, pre, pre, 0, 0.0, 0.0)
        return row(code, day, bar, tradestatus, isST) | {"amount": "0.0000", "turn": ""}

    def _bar(self, code: str, day: dt.date, bar: Bar, st: bool) -> None:
        values = {k: getattr(bar, k) for k in ("open", "high", "low", "close", "preclose", "volume", "amount", "turn")}
        self.rows["bars"].append({"code": code, "date": day, **values, "preclose_derived": False, "tradestatus": 1})
        self._status(code, day, 1, st)
        self.last[code] = bar

    def _status(self, code: str, day: dt.date, tradestatus: int, st: bool) -> None:
        if not code.endswith(".BJ"):  # BaoStock has no Beijing stock, the store no status of one
            self.rows["daily_status"].append({"code": code, "date": day, "tradestatus": tradestatus, "is_st": st})


def row(code: str, day: dt.date, bar: Bar, tradestatus: str, isST: str) -> dict:
    """A query_daily_history_k_AStock row of the bar, as text."""
    change = "" if not bar.preclose else f"{(bar.close / bar.preclose - 1) * 100:.6f}"
    prices = {k: price(getattr(bar, k)) for k in ("open", "high", "low", "close", "preclose")}
    money = {"volume": str(bar.volume), "amount": f"{bar.amount:.4f}", "adjustflag": "3", "turn": f"{bar.turn:.6f}"}
    ratios = dict.fromkeys(("peTTM", "pbMRQ", "psTTM", "pcfNcfTTM"), "")
    status = {"tradestatus": tradestatus, "pctChg": change, "isST": isST}
    return {"date": day.isoformat(), "code": _bs(code), **prices, **money, **status, **ratios}


def factor_row(code: str, ex_date: dt.date | str, factor: str) -> dict:
    """An adjust factor row (code in either form, the date as a date or as text)."""
    day = ex_date if isinstance(ex_date, str) else ex_date.isoformat()
    return {
        "code": _bs(code),
        "dividOperateDate": day,
        "foreAdjustFactor": "1.000000",
        "backAdjustFactor": factor,
        "adjustFactor": factor,
    }


def factors(*rows: dict) -> Table:
    return Table(list(rows), FACTOR_FIELDS)


def basic(*rows: tuple) -> Table:
    """stock_basic of (code, name, ipoDate, outDate[, type]) rows."""
    full = [(*r, "1")[:5] for r in rows]
    return Table(
        [dict(zip(tables.BASIC_FIELDS, (_bs(c), n, i, o, t, "1"))) for c, n, i, o, t in full], tables.BASIC_FIELDS
    )


def index_table(code: str, *rows: dict) -> Table:
    """An index's daily rows: index_row dicts."""
    return Table(list(rows), tables.INDEX_FIELDS)


def index_row(code: str, day: dt.date | str, at: int, **text) -> dict:
    """An index's daily row closing at at 厘 (three decimals of a point); text replaces fields' text."""
    points = {k: f"{(at + d) / 1000:.4f}" for k, d in (("open", -300), ("high", 800), ("low", -900), ("close", 0))}
    day = day if isinstance(day, str) else day.isoformat()
    return {"date": day, "code": _bs(code), **points, "volume": "1234567800", "amount": "15678901234.5600"} | text


def member_list(updated: str, *codes: str, older: str | None = None) -> Table:
    """A member list dated updated (text) naming codes (wequant codes, or other text as it is), its first row dated
    older when given."""
    rows = [{"updateDate": updated, "code": _bs(code), "code_name": f"成分{i}"} for i, code in enumerate(codes)]
    if older is not None and rows:
        rows[0]["updateDate"] = older
    return Table(rows, tables.MEMBER_FIELDS)


def _bs(code: str) -> str:
    """A wequant code in BaoStock's form (Beijing too, for rows BaoStock would never send); other text as it is."""
    digits, _, exchange = code.partition(".")
    return f"{exchange.lower()}.{digits}" if exchange in ("SH", "SZ", "BJ") else code


def _frame(name: str, rows: list[dict]) -> pl.DataFrame:
    return pl.DataFrame(rows) if rows else pl.DataFrame(schema=TABLES[name].schema)


def _typed(name: str, frame: pl.DataFrame) -> pl.DataFrame:
    """frame in its table's columns and types (a missing source "fixture", other missing columns null), by key."""
    table = TABLES[name]

    def column(c: str, t):
        return pl.col(c).cast(t) if c in frame.columns else pl.lit("fixture" if c == "source" else None, t).alias(c)

    frame = frame.select(column(c, t) for c, t in table.schema.items())
    frame = frame.sort(list(table.key)) if table.key else frame
    table.validate(frame)
    return frame


# ------------------------------------------------------------------ the cases

SHSZ = ("600010.SH", "600020.SH", "000010.SZ", "000020.SZ")


def plain(m: Market) -> list[Step]:
    """Traded, suspended and unreported days, ST changes, tradestatus against the bars both ways; stored status rows
    before a first bar and of a stock without bars; new stocks: two first trading on the first day, two on the second
    (one with a smaller code than the first day's), one before its first bar, one never trading."""
    for code in (*SHSZ, BJ):
        m.stock(code)
    m.stock("000030.SZ", first=5, early=(2, 3))
    m.unbarred("000040.SZ", (6, 7))
    m.close |= {"300005.SZ": 5_000, "300010.SZ": 25_000, "300020.SZ": 8_000, "300030.SZ": 12_000, "300040.SZ": 7_000}
    d1, d2 = NEW[:2]
    day1 = [
        m.traded("600010.SH", d1),
        m.idle("600020.SH", d1),
        m.traded("000020.SZ", d1, tradestatus="0"),  # a bar on a day reported suspended: bar_kept
        m.traded("300040.SZ", d1),
        m.traded("300010.SZ", d1),
        m.idle("300020.SZ", d1),  # before its first bar
        m.idle("300030.SZ", d1),
    ]
    day2 = [
        m.traded("600010.SH", d2, isST="1"),
        m.traded("600020.SH", d2),
        m.traded("000010.SZ", d2, isST="1"),
        m.idle("000020.SZ", d2, tradestatus="1"),  # reported traded without trades: no_bar
        m.traded("300010.SZ", d2),
        m.traded("300040.SZ", d2),
        m.traded("300020.SZ", d2),
        m.traded("300005.SZ", d2),
        m.idle("300030.SZ", d2, tradestatus="1"),
    ]
    tables = {"300010.SZ": factors(factor_row("300010.SZ", d1, "1.000000"))}
    tables |= {code: factors() for code in ("300005.SZ", "300020.SZ", "300040.SZ")}
    return [Step([d1, d2], sorted(tables), _days({d1: day1, d2: day2}), _quiet(d1, d2), tables)]


def factor_case(m: Market) -> list[Step]:
    """BaoStock's six-decimal factors: a new ex-date, an event it no longer lists, one it lists anew and one at
    another step. A code outside the factor codes keeps its events, another its late first row, moved back to its
    first day; a rebuilt code's file has a row on its first day and one before."""
    events = {
        "600010.SH": {0: 12.653722, 8: 13.104311},
        "600020.SH": {0: 2.104871, 10: 3.180944},
        "000010.SZ": {0: 3.217841, 6: 3.539625},
        "000020.SZ": {5: 1.3},
    }
    codes = ("600010.SH", "600020.SH", "600030.SH", "000010.SZ", "000020.SZ")
    for code in codes:
        m.stock(code, events=events.get(code, {}))
    m.stock("000030.SZ", adj_start=(4, 1.3))
    m.stock("600040.SH", first=3)
    m.stock(BJ)
    d1, d2 = NEW[:2]
    traded = (*codes, "000030.SZ", "600040.SH")
    day1 = [m.traded(code, d1) for code in traded]
    stepped = ("12.653722", "13.104311", "13.571244")  # 600010's factors; the last one new on d2
    day2 = [m.traded("600010.SH", d2, pre=fen(m.close["600010.SH"] * 13.104311 / 13.571244))]
    day2 += [m.traded(code, d2) for code in traded[1:]]
    tables = {
        "600010.SH": factors(*(factor_row("600010.SH", d, f) for d, f in zip((BASE[0], BASE[8], d2), stepped))),
        "600020.SH": factors(factor_row("600020.SH", BASE[0], "2.104871")),  # the event of BASE[10] gone
        "600030.SH": factors(factor_row("600030.SH", BASE[12], "1.347291")),
        "000010.SZ": factors(
            factor_row("000010.SZ", BASE[0], "3.217841"), factor_row("000010.SZ", BASE[6], "3.612077")
        ),
        "600040.SH": factors(
            factor_row("600040.SH", BASE[1], "1.100000"), factor_row("600040.SH", BASE[3], "1.234567")
        ),
    }
    daily = {d1: factors(), d2: factors(factor_row("600010.SH", d2, stepped[-1]))}
    return [Step([d1, d2], sorted(tables), _days({d1: day1, d2: day2}), daily, tables)]


def adjustment(m: Market) -> list[Step]:
    """New prev closes against the base's last closes: one fen off on every SH stock but one without a preclose,
    whose derived one is not checked (close_preclose_off, and the base's last SH day snapshot_truncated), 5% off
    without an event on one SZ stock; an unknown prev close; state rows of the base that no longer hold."""
    sh = [f"{600010 + 10 * i}.SH" for i in range(22)]
    sz = ["000010.SZ", "000020.SZ", "000030.SZ"]
    for code in sh:
        m.stock(code)
    m.stock("000010.SZ")
    m.stock("000020.SZ", unknown={5})
    m.stock("000030.SZ")
    m.stock(BJ)
    m.issue("bars", "600010.SH", BASE[3], "close_preclose_off", "flagged", {"close": 1, "next_preclose": 2})
    m.issue("adj_factor", "000030.SZ", BASE[4], "event_missing", "flagged", {"factor_step": 1.0})
    d1, d2 = NEW[:2]
    day1 = [m.traded(code, d1, pre=m.close[code] + 10) for code in sh[:-1]] + [m.traded(sh[-1], d1, preclose="")]
    day1 += [m.traded("000010.SZ", d1, pre=fen(m.close["000010.SZ"] * 0.95))]
    day1 += [m.traded(code, d1) for code in sz[1:]]
    day2 = [m.traded(code, d2) for code in sh + sz]
    return [Step([d1, d2], [], _days({d1: day1, d2: day2}), _quiet(d1, d2))]


def limits(m: Market) -> list[Step]:
    """New bars above their limits (one after a suspension, one of an ST stock); base breaches the check keeps (one
    on an ex-date, one on a first bar, one of a Beijing stock without a status); a base void without a breach, which
    it drops."""
    m.stock("600010.SH")
    m.stock("600020.SH")
    m.stock("600050.SH", breach={0})  # on its first bar, the exchange's first day: limits apply
    m.stock("600030.SH", suspended={len(BASE) - 1})
    m.stock("600040.SH", st=True)
    m.stock("000010.SZ", breach={7})
    m.stock("000020.SZ", events={9: 1.1}, breach={9})
    m.stock(BJ, breach={9})
    m.issue("bars", "600020.SH", BASE[5], "limit_breach", "limits_voided", None)
    d1 = NEW[0]
    day1 = [_above(m, "600010.SH", d1), _above(m, "600030.SH", d1), _above(m, "600040.SH", d1, isST="1")]
    day1 += [m.traded(code, d1) for code in ("600020.SH", "000010.SZ", "000020.SZ")]
    return [Step([d1], [], _days({d1: day1}), _quiet(d1))]


def _above(m: Market, code: str, day: dt.date, isST: str = "0") -> dict:
    """A snapshot row whose high lies 15% above its prev close."""
    snapshot = m.traded(code, day, isST=isST)
    return snapshot | {"high": price(fen(m.last[code].preclose * 1.15))}


def flagged(m: Market) -> list[Step]:
    """Conflicts the App keeps as flagged rows: a suspended day's volume, an amount carried from the previous bar (a
    stored one and a new one), an average outside high and low, a prev close not whole fen, a price order broken. Not
    flagged: a bar repeating the previous bar's volume as well as its amount."""
    codes = ("600010.SH", "600020.SH", "600030.SH", "000010.SZ", "000020.SZ", "000030.SZ")
    for code in (*codes, "600040.SH"):
        m.stock(code)
    m.stock(BJ)
    d1, d2 = NEW[:2]
    stored = m.last["600020.SH"]
    day1 = [
        m.traded("600010.SH", d1, tradestatus="0", amount="0.0000"),
        m.traded("600020.SH", d1, amount=f"{stored.amount:.4f}"),
        _outside(m, m.traded("000010.SZ", d1), "000010.SZ"),
        m.traded("000020.SZ", d1, pre=m.close["000020.SZ"] + 5),
        m.traded("000030.SZ", d1) | {"high": price(m.last["000030.SZ"].close - 10)},
        _outside(m, m.traded("600030.SH", d1, pre=m.close["600030.SH"] + 5), "600030.SH"),
    ]
    carried = day1[-1]["amount"]
    day2 = [m.traded("600030.SH", d2, amount=carried)] + [m.traded(code, d2) for code in codes if code != "600030.SH"]
    repeated = m.traded("600040.SH", d1)
    day1.append(repeated)
    day2.append(repeated | {"date": d2.isoformat(), "preclose": repeated["close"]})
    return [Step([d1, d2], [], _days({d1: day1, d2: day2}), _quiet(d1, d2))]


def skipped(m: Market) -> list[Step]:
    """Every check that skips a row or a stock: codes, duplicates, status, volume, price texts, missing prices, turn,
    and the factor checks for stored and new stocks."""
    sh = ["600010.SH", "600020.SH", "600030.SH", "600040.SH", "600050.SH", "600060.SH"]
    sz = [f"0000{i}0.SZ" for i in range(1, 9)]
    for code in (*sh, *sz, BJ):
        m.stock(code)
    m.close |= {"300010.SZ": 20_000, "300020.SZ": 15_000, "300030.SZ": 9_000}
    d = NEW[0]
    twin, same = m.traded("600020.SH", d), m.traded("000020.SZ", d)
    junk = row("600010.SH", d, m.walk(10_000), "1", "0")
    rows = [
        m.traded("600010.SH", d),
        twin,
        twin | {"volume": str(int(twin["volume"]) + 100)},  # differing duplicates: neither kept
        m.traded("600030.SH", d, tradestatus="2"),  # a malformed status: the bar kept, no status row
        same,
        dict(same),  # identical duplicates: one kept
        m.traded("000010.SZ", d),
        m.traded("000030.SZ", d, volume="12.5"),
        m.traded("000040.SZ", d, open="10.123"),
        m.traded("000050.SZ", d, preclose="10.12345"),
        m.traded("000060.SZ", d, amount="1e6"),
        m.traded("600040.SH", d, close=""),  # traded, a price missing: one price_missing row and nothing else
        m.traded("600050.SH", d, preclose="0.0000"),
        m.traded("000070.SZ", d, turn="abc"),
        m.idle("000080.SZ", d, isST=""),  # a malformed status without trades: nothing merged
        m.traded("600060.SH", d, tradestatus="x", close=""),
        m.traded("300010.SZ", d),
        m.traded("300020.SZ", d),
        m.traded("300030.SZ", d, close=""),  # a new stock's only row dropped: no security, no before_first_bar
        junk | {"code": "sh.60001"},
        junk | {"code": "sh.60001"},
        junk | {"code": "bj.830010"},
        junk | {"code": "sh.000001"},
        junk | {"code": "sz.159001"},
    ]
    tables = {
        "600020.SH": factors(factor_row("sh.600021", BASE[0], "1.000000")),
        "600030.SH": factors(factor_row("600030.SH", "2026/11/09", "1.100000")),
        "000010.SZ": factors(factor_row("000010.SZ", d, "0.000000")),
        "000020.SZ": factors(factor_row("000020.SZ", d, "1.100000")),
        "000030.SZ": factors(),
        "300010.SZ": factors(factor_row("300010.SZ", d, "1.000000")),
    }
    events = [factor_row(c, d, f) for c, f in (("000020.SZ", "1.200000"), ("300010.SZ", "1.100000"))]
    events += [factor_row("000070.SZ", d, "1.500000"), factor_row(BJ, d, "1.100000")]  # not read: not to rebuild
    codes = sorted([BJ, "600010.SH", "300020.SZ", *tables])
    return [Step([d], codes, _days({d: rows}), {d: factors(*events)}, tables)]


def chain(m: Market) -> list[Step]:
    """Two updates: record rows of the first stay, its state rows are recomputed, an amount carried from its bars,
    a new stock in each."""
    for code in (*SHSZ, BJ):
        m.stock(code)
    m.close |= {"300010.SZ": 30_000, "300020.SZ": 6_000}
    d1, d2, d3 = NEW
    kept = m.close["000010.SZ"]
    day1 = [
        m.traded("600010.SH", d1),
        m.idle("600020.SH", d1, tradestatus="1"),
        m.traded("000010.SZ", d1, close=""),
        m.traded("000020.SZ", d1, pre=m.close["000020.SZ"] + 10),
        m.traded("300010.SZ", d1),
    ]
    m.close["000010.SZ"] = kept  # its dropped bar's close never was
    first = m.traded("600010.SH", d2)
    day2 = [first | {"high": price(fen(m.last["600010.SH"].preclose * 1.15))}]
    day2 += [m.traded(code, d2) for code in (*SHSZ[1:], "300010.SZ")]
    carried = f"{m.last['600010.SH'].amount:.4f}"
    day3 = [m.traded("600010.SH", d3, amount=carried)]
    day3 += [m.traded(code, d3) for code in (*SHSZ[1:], "300010.SZ", "300020.SZ")]
    first_step = Step([d1, d2], ["300010.SZ"], _days({d1: day1, d2: day2}), _quiet(d1, d2), {"300010.SZ": factors()})
    return [first_step, Step([d3], ["300020.SZ"], _days({d3: day3}), _quiet(d3), {"300020.SZ": factors()})]


def preclose(m: Market) -> list[Step]:
    """Snapshot rows without a preclose, each derived from the bar before: its close (two days running; after a
    suspension; a zero preclose; a bar above its limit; after an event on the bar before's own day), its close over a
    new factor step rounded half-up from a tie at 5 厘, its close on a day a daily factor table lists an event the unusable factors lack; none on a new stock's
    first bar. A later update rebuilds those factors with the event: the derived preclose stays as it was."""
    for code in ("600010.SH", "600020.SH", "600040.SH", "000010.SZ", "000020.SZ", BJ):
        m.stock(code)
    m.stock("600030.SH", suspended={len(BASE) - 1})
    m.stock("600050.SH", events={len(BASE) - 1: 1.1})
    m.odd_fen("600020.SH")
    m.close["300010.SZ"] = 12_000
    d1, d2, d3 = NEW
    half = m.close["600020.SH"] // 20 * 10  # half its close, cut to the fen
    empty = {"preclose": ""}
    day1 = [
        m.traded("600010.SH", d1) | empty,
        m.traded("600020.SH", d1, pre=half) | empty,
        m.traded("600030.SH", d1) | empty,
        m.traded("600040.SH", d1, preclose="0.000"),
        m.traded("600050.SH", d1) | empty,
        m.traded("000010.SZ", d1) | empty,
        _above(m, "000020.SZ", d1) | empty,
        m.traded("300010.SZ", d1) | empty,
    ]
    day2 = [m.traded("600010.SH", d2) | empty]
    day2 += [m.traded(code, d2) for code in ("600020.SH", "600030.SH", "600040.SH", "000010.SZ", "000020.SZ")]
    tables = {
        "600020.SH": factors(factor_row("600020.SH", BASE[0], "1.000000"), factor_row("600020.SH", d1, "2.000000")),
        "300010.SZ": factors(),
    }
    listed = factors(factor_row("600020.SH", d1, "2.000000"), factor_row("000010.SZ", d1, "1.100000"))
    codes = sorted([*tables, "000010.SZ"])  # 000010.SZ without its own table: unusable, its factors kept
    first = Step([d1, d2], codes, _days({d1: day1, d2: day2}), {d1: listed, d2: factors()}, tables)
    day3 = [m.traded(code, d3) for code in ("600010.SH", "600020.SH", "000010.SZ", "300010.SZ")]
    rebuilt = factors(factor_row("000010.SZ", BASE[0], "1.000000"), factor_row("000010.SZ", d1, "1.100000"))
    return [first, Step([d3], ["000010.SZ"], _days({d3: day3}), _quiet(d3), {"000010.SZ": rebuilt})]


def other_tables(m: Market) -> list[Step]:
    """Two updates with stock_basic, index bars and member lists. stock_basic: a new name and listing date, an empty
    name, a name with 退 and a delisting date, a date that is no date, a stock listed twice with different rows and
    one listed twice alike, a new stock's name, an index row and an index row of a held stock's code, a row of a code
    not held. Index bars: kept rows (one with a volume to truncate), a row without a close, a row of a stored day, two
    rows of other codes on one day (the first counts), a number that is none, a date that is no date, two different
    rows of a day; an index without a table in the second update. Members: a list dated after the last day (it counts
    as of the last day; one row has an older date and the newest counts) with a member staying, one leaving, one rejoining and a new one; a list dated before the first
    day with a member leaving (its span stays) and a new one; a code that is no stock in both lists (one row), text
    that is no code; then an empty list and a list dated with no date."""
    for code in ("600010.SH", "600020.SH", "600030.SH", "000010.SZ", "000020.SZ", "000030.SZ", BJ):
        m.stock(code)
    m.index("000300.SH")
    m.index("000905.SH", close=6_100_000)
    end = len(BASE) - 1
    for code, start, last in (("600010.SH", 0, end), ("600020.SH", 0, end), ("000010.SZ", 2, 5)):
        m.span("399300.SZ", code, start, last)
    m.span("000905.SH", "000020.SZ", 0, end)
    m.span("000905.SH", "600030.SH", 3, end)
    m.close["300010.SZ"] = 9_000
    d1, d2, d3 = NEW
    held = ("600010.SH", "600020.SH", "600030.SH", "000010.SZ", "000020.SZ", "000030.SZ")
    day1, day2 = [m.traded(code, d1) for code in held], [m.traded(code, d2) for code in (*held, "300010.SZ")]
    stocks = basic(
        ("600010.SH", "浦发银行", "1999-11-10", ""),
        ("600020.SH", "", "2001-01-01", ""),
        ("600030.SH", "退市三号", "2001-02-01", "2026-12-31"),
        ("000010.SZ", "深一号", "1991-13-01", ""),
        ("000020.SZ", "深二号", "1991-01-01", ""),
        ("000020.SZ", "深二号B", "1991-01-01", ""),
        ("000030.SZ", "深三号", "1991-01-02", ""),
        ("000030.SZ", "深三号", "1991-01-02", ""),
        ("300010.SZ", "新股份", d2.isoformat(), ""),
        ("000300.SH", "沪深300", "2005-04-08", "", "2"),
        ("600020.SH", "同码指数", "2001-01-01", "", "2"),
        ("600099.SH", "不在库", "bad", ""),
    )
    hs300 = index_table(
        "000300.SH",
        index_row("000300.SH", BASE[-1], 3_000_000),
        index_row("000300.SH", d1, 3_510_000),
        index_row("000905.SH", d1, 3_520_000),
        index_row("000016.SH", d1, 3_520_000),
        index_row("000300.SH", d2, 3_530_000, volume="1234567890.6"),
        index_row("000300.SH", "2026/11/10", 3_540_000),
        index_row("000300.SH", d2, 0, close=""),
    )
    zz500 = index_table(
        "000905.SH",
        index_row("000905.SH", d1, 6_110_000, volume="abc"),
        index_row("000905.SH", d2, 6_120_000),
        index_row("000905.SH", d2, 6_130_000),
    )
    lists = {
        "000300.SH": member_list(
            d3.isoformat(), "600010.SH", "000010.SZ", "000030.SZ", "000001.SH", older=BASE[-3].isoformat()
        ),
        "000905.SH": member_list(BASE[-2].isoformat(), "000020.SZ", "000030.SZ", "000001.SH", "sz.15900"),
    }
    days = _days({d1: day1, d2: day2})
    first = Step(
        [d1, d2],
        ["300010.SZ"],
        days,
        _quiet(d1, d2),
        {"300010.SZ": factors()},
        stocks,
        {"000300.SH": hs300, "000905.SH": zz500},
        lists,
    )
    day3 = [m.traded(code, d3) for code in (*held, "300010.SZ")]
    hs300 = index_table("000300.SH", index_row("000300.SH", d3, 3_550_000))
    later = {"000300.SH": member_list(""), "000905.SH": member_list("20261111", "000020.SZ")}
    later["000300.SH"].rows.clear()
    second = Step([d3], [], _days({d3: day3}), _quiet(d3), {}, None, {"000300.SH": hs300}, later)
    return [first, second]


def members_on_a_day(m: Market) -> list[Step]:
    """One update of three days with a member list dated its middle day: a member staying, one leaving (its span
    ends the day before) and a new one (its span starts that day)."""
    for code in ("600010.SH", "600020.SH", "600030.SH"):
        m.stock(code)
    end = len(BASE) - 1
    for code in ("600010.SH", "600020.SH"):
        m.span("399300.SZ", code, 0, end)
    d1, d2, d3 = NEW
    held = ("600010.SH", "600020.SH", "600030.SH")
    days = _days({d: [m.traded(code, d) for code in held] for d in NEW})
    lists = {"000300.SH": member_list(d2.isoformat(), "600010.SH", "600030.SH")}
    return [Step([d1, d2, d3], [], days, _quiet(d1, d2, d3), members=lists)]


def refilled(m: Market) -> list[Step]:
    """Three refills of base days, the base as the seed leaves it (no status row or turn, a first bar without a
    preclose, the others derived, holes inside spans). 600010.SH, a snapshot row every day: a missing preclose filled,
    derived ones replaced (one odd, one after an event), one left (empty in the snapshot), a source one equal and one
    other, a low, a close and high, a volume and an amount other, a volume within one lot, a big volume within its
    tolerance, an amount within its, an empty turn, a suspended row of a bar, a malformed status, a dropped row.
    600020.SH: holes filled (the bar after each re-derived where no snapshot row sources it, after an event too, not a source one), one without a
    preclose, two in a row, one amount carried, one off its prices, one odd preclose, one dropped row; a stored traded
    status row with its no_bar conflict on a hole. 600030.SH, ST: suspended days filled, a traded status without trades,
    a stale volume, a hole before a day whose daily factor table lists an event the factors lack. 000010.SZ: rows
    before its first bar (traded, suspended, dropped). 000020.SZ, stored turn and status kept: status rows after its last
    bar filled, a traded row after it. 600099.SH, not stored: a traded and a suspended row. The second refill repeats
    three days; the third names a day the version lacks."""
    for code, options in (
        ("600010.SH", {"events": {6: 1.1}}),
        ("600020.SH", {"events": {14: 1.2}}),
        ("600030.SH", {"suspended": (5, 6), "st": True}),
        ("000010.SZ", {"first": 8}),
        ("000020.SZ", {"suspended": tuple(range(13, len(BASE)))}),
        (BJ, {}),
    ):
        m.stock(code, **options)
    big = next(r for r in m.rows["bars"] if (r["code"], r["date"]) == ("600010.SH", BASE[9]))
    big |= {"volume": 2_000_000_000, "amount": big["amount"] * 20_000}
    truth = {(r["code"], r["date"]): r.copy() for r in m.rows["bars"]}
    _seeded(m, "600010.SH", sourced=(7, 8, 15))
    _seeded(m, "600020.SH", holes=(4, 8, 10, 11, 13, 16, 18), sourced=(9,))
    _seeded(m, "600030.SH", holes=(10, 12))
    _seeded(m, "000010.SZ")
    m.rows["daily_status"] = [
        r for r in m.rows["daily_status"] if (r["code"], r["date"] < BASE[13]) != ("000020.SZ", False)
    ]
    m._status("600020.SH", BASE[4], 1, False)
    m.issue("daily_status", "600020.SH", BASE[4], "tradestatus_conflict", "no_bar", {"tradestatus": 1, "volume": None})

    def raw(code: str, t: int, tradestatus: str = "1", isST: str = "0", **text) -> dict:
        bar = truth[(code, BASE[t])]
        return row(code, BASE[t], Bar(**{k: bar[k] for k in Bar.__dataclass_fields__}), tradestatus, isST) | text

    def idle(code: str, t: int, tradestatus: str = "0", isST: str = "0") -> dict:
        pre = 10_000
        bar = Bar(pre, pre, pre, pre, pre, 0, 0.0, 0.0)
        return row(code, BASE[t], bar, tradestatus, isST) | {"amount": "0.0000", "turn": ""}

    def walked(code: str, t: int) -> dict:
        return row(code, BASE[t], m.walk(10_000), "1", "0")

    a = {t: raw("600010.SH", t) for t in range(len(BASE))}
    pre = {t: truth[("600010.SH", BASE[t])]["preclose"] for t in range(len(BASE))}
    low = {t: truth[("600010.SH", BASE[t])]["low"] for t in range(len(BASE))}
    close = truth[("600010.SH", BASE[11])]
    a |= {
        3: raw("600010.SH", 3, preclose=""),
        4: raw("600010.SH", 4, preclose=price(pre[4] + 5)),
        8: raw("600010.SH", 8, preclose=price(pre[8] + 10)),
        9: raw("600010.SH", 9, volume=str(2_000_001_000)),
        10: raw("600010.SH", 10, low=price(low[10] - 10)),
        11: raw("600010.SH", 11, close=price(close["close"] + 10), high=price(max(close["high"], close["close"] + 10))),
        12: raw("600010.SH", 12, volume=str(truth[("600010.SH", BASE[12])]["volume"] + 1_000)),
        13: raw("600010.SH", 13, volume=str(truth[("600010.SH", BASE[13])]["volume"] + 100)),
        14: raw("600010.SH", 14, amount=f"{truth[('600010.SH', BASE[14])]['amount'] * (1 + 2e-5):.4f}"),
        15: raw("600010.SH", 15, amount=f"{truth[('600010.SH', BASE[15])]['amount'] * (1 + 5e-6):.4f}"),
        16: raw("600010.SH", 16, turn=""),
        17: raw("600010.SH", 17, tradestatus="0"),
        18: raw("600010.SH", 18, isST="x"),
        19: raw("600010.SH", 19, close=""),
    }
    hole = truth[("600020.SH", BASE[9])]
    b = {t: raw("600020.SH", t) for t in (0, 3, 4, 7, 8, 9, 10, 11, 13, 16, 18, 19)}  # no row after most holes
    b |= {
        8: raw("600020.SH", 8, preclose=""),
        10: raw("600020.SH", 10, amount=f"{hole['amount']:.4f}"),
        13: raw("600020.SH", 13, preclose=price(truth[("600020.SH", BASE[13])]["preclose"] + 5)),
        16: raw("600020.SH", 16, amount=f"{truth[('600020.SH', BASE[16])]['amount'] * 3:.4f}"),
        18: raw("600020.SH", 18, close=""),
    }
    c = {t: raw("600030.SH", t, isST="1") for t in (4, 7, 11, 12)}
    c |= {
        5: idle("600030.SH", 5, isST="1"),
        6: idle("600030.SH", 6, tradestatus="1", isST="1"),
        10: raw("600030.SH", 10, tradestatus="0", isST="1", amount="0.0000"),
    }
    d = {
        3: walked("000010.SZ", 3),
        5: idle("000010.SZ", 5),
        6: walked("000010.SZ", 6) | {"close": ""},
        9: raw("000010.SZ", 9),
    }
    e = {3: raw("000020.SZ", 3, turn="9.999999"), 4: raw("000020.SZ", 4, isST="1"), 14: idle("000020.SZ", 14)}
    e |= {16: walked("000020.SZ", 16)}
    new = {2: walked("600099.SH", 2), 3: idle("600099.SH", 3)}
    rows: dict[int, list[dict]] = {}
    for found in (a, b, c, d, e, new):
        for t, r in found.items():
            rows.setdefault(t, []).append(r)
    days = _days({BASE[t]: found for t, found in sorted(rows.items())})
    listed = {BASE[13]: factors(factor_row("600030.SH", BASE[13], "1.300000"))}
    first = Step(list(BASE), daily=days, daily_factor=listed, refill=True)
    again = Step(BASE[17:], daily={d: days[d] for d in BASE[17:]}, refill=True)
    absent = Step([BASE[18], NEW[0]], daily={BASE[18]: days[BASE[18]]}, refill=True, stop="day_absent")
    return [first, again, absent]


def _seeded(m: Market, code: str, holes: tuple[int, ...] = (), sourced: tuple[int, ...] = ()) -> None:
    """The code's base rows as the seed leaves them: no status row and no turn, a hole on each of holes, the first bar
    without a preclose and every other one derived by the user's rule, save those of sourced."""
    m.rows["daily_status"] = [r for r in m.rows["daily_status"] if r["code"] != code]
    gone = {BASE[t] for t in holes}
    m.rows["bars"] = [r for r in m.rows["bars"] if not (r["code"] == code and r["date"] in gone)]
    events = sorted((r["ex_date"], r["factor"]) for r in m.rows["adj_factor"] if r["code"] == code)
    factor = lambda day: ([f for d, f in events if d <= day] or [1.0])[-1]  # noqa: E731
    bars = sorted((r for r in m.rows["bars"] if r["code"] == code), key=lambda r: r["date"])
    kept = {BASE[t] for t in sourced}
    for before, bar in zip([None, *bars], bars):
        bar["turn"] = None
        if before is None:
            bar["preclose"] = None
        elif bar["date"] not in kept:
            step = factor(bar["date"]) / factor(before["date"])
            bar["preclose"] = before["close"] if step == 1 else half_up_fen(before["close"] / step)
            bar["preclose_derived"] = True


def refill_stopped(
    kind: str, days: Callable[[], list[dt.date]], overrides: str | None = None
) -> Callable[[Market], list[Step]]:
    """A case of one refill that stops with kind, days its days, overrides the overrides file's text put first."""

    def case(m: Market) -> list[Step]:
        m.stock("600010.SH")
        found = days()
        snapshots = {d: Table([m.traded("600010.SH", d)]) for d in found}
        return [Step(found, daily=snapshots, overrides=overrides, refill=True, stop=kind)]

    return case


def overrides(*entries: tuple[str, str]) -> str:
    """An overrides file of (code, kind) entries."""
    return "".join(f'["{code}"]\nkind = "{kind}"\nevidence = "公告"\nsource = "交易所"\n\n' for code, kind in entries)


def overridden(m: Market) -> list[Step]:
    """The overrides file: the base's classifies the Beijing stock (delisted once the calendar outgrows it) and a
    stock the first update leaves without a row; the first update's file drops the Beijing entry (the rule's kind
    again), changes the other's kind and names a listed stock (not used); a refill of that day changes the kind back
    and drops the listed stock's entry; the second update's file is malformed."""
    for code in ("600010.SH", "600020.SH", "000010.SZ", BJ):
        m.stock(code)
    m.overrides = overrides((BJ, "merger"), ("600020.SH", "forced"))
    d1, d2 = NEW[:2]
    day1 = [m.traded(code, d1) for code in ("600010.SH", "000010.SZ")]
    first = Step(
        [d1], [], _days({d1: day1}), _quiet(d1), overrides=overrides(("600020.SH", "merger"), ("000010.SZ", "forced"))
    )
    again = Step([d1], [], _days({d1: day1}), _quiet(d1), overrides=overrides(("600020.SH", "forced")), refill=True)
    day2 = [m.traded(code, d2) for code in ("600010.SH", "000010.SZ")]
    broken = overrides(("600020.SH", "delisted"))
    return [first, again, Step([d2], [], _days({d2: day2}), _quiet(d2), overrides=broken, stop="overrides")]


def stopped(kind: str, change: Callable[[Step], None]) -> Callable[[Market], list[Step]]:
    """A case of one step that stops with kind, change making its input unusable."""

    def case(m: Market) -> list[Step]:
        for code in ("600010.SH", "000010.SZ", BJ):
            m.stock(code)
        d1, d2 = NEW[:2]
        days = {d: [m.traded("600010.SH", d), m.traded("000010.SZ", d)] for d in (d1, d2)}
        step = Step([d1, d2], [], _days(days), _quiet(d1, d2), stop=kind)
        change(step)
        return [step]

    return case


def _no_days(step: Step) -> None:
    step.days, step.daily, step.daily_factor = [], {}, {}


def _present(step: Step) -> None:
    step.days = [BASE[-1], *step.days]
    step.daily[BASE[-1]] = replace(step.daily[NEW[0]])


def _hole(step: Step) -> None:
    before = dt.date(2026, 10, 9)  # the weekday before the base's first day
    step.days = [before, NEW[0]]
    step.daily = {before: step.daily[NEW[0]], NEW[0]: step.daily[NEW[0]]}


def _missing(step: Step) -> None:
    del step.daily[NEW[1]]


def _empty(step: Step) -> None:
    step.daily[NEW[0]] = Table([])


def _fields(step: Step) -> None:
    step.daily[NEW[0]] = Table(step.daily[NEW[0]].rows, tuple(f for f in SNAPSHOT_FIELDS if f != "turn"))


def _factor_fields(step: Step) -> None:
    step.factor_codes = ["600010.SH"]
    step.adjust_factor["600010.SH"] = Table([], FACTOR_FIELDS[:-1])


def _basic_fields(step: Step) -> None:
    step.stock_basic = Table([], tables.BASIC_FIELDS[:-1])


def _index_fields(step: Step) -> None:
    step.index_bars["000300.SH"] = Table([], tables.INDEX_FIELDS[:-1])


def _member_fields(step: Step) -> None:
    step.members["000905.SH"] = Table([], tables.MEMBER_FIELDS[1:])


def _wrong_date(step: Step) -> None:
    step.daily[NEW[0]].rows[0]["date"] = NEW[1].isoformat()


def _outside(m: Market, snapshot: dict, code: str) -> dict:
    """snapshot with an amount whose average lies 1% above the high."""
    bar = m.last[code]
    return snapshot | {"amount": f"{bar.volume * bar.high / 1000 * 1.01:.4f}"}


def _days(rows: dict[dt.date, list[dict]]) -> dict[dt.date, Table]:
    return {day: Table(found) for day, found in rows.items()}


def _quiet(*days: dt.date) -> dict[dt.date, Table]:
    """Daily factor tables without an event."""
    return {day: factors() for day in days}


def scoped(m: Market) -> list[Step]:
    """Two updates of a home of 沪深300's members and a list. Kept: the stocks it has (one of which leaves the index),
    a new member, a member of a stored span the list still names, a listed stock's first bar, two members without bars
    that left: 600040.SH now, 600060.SH before the days the wider layer holds. Left out without a trace: a stock of no
    scope, sound, malformed, listed twice, and with factors that are not usable; a new member of 中证500, which the
    scope does not name. A row whose code is no stock's stays recorded. In the second the list is empty. 000040.SZ has
    status rows alone, which the first update drops: its bar in the second is of a stock the home does not have."""
    for code in ("600010.SH", "600020.SH", "000010.SZ", BJ):
        m.stock(code)
    m.unbarred("000040.SZ", (6, 7))
    end = len(BASE) - 1
    for code in ("600010.SH", "600020.SH", "600030.SH", "600040.SH"):  # the last two without bars
        m.span("399300.SZ", code, 0, end)
    m.span("399300.SZ", "600060.SH", 0, 1)
    m.span("000905.SH", "000010.SZ", 0, end)
    m.close |= {c: 9_000 for c in ("600030.SH", "600040.SH", "600050.SH", "300010.SZ", "300020.SZ", "300030.SZ")}
    m.close |= {"600060.SH": 5_000, "000020.SZ": 7_000, "000030.SZ": 8_000, "000040.SZ": 6_000}
    d1, d2, d3 = NEW
    every = ("600010.SH", "600020.SH", "000010.SZ", "600030.SH", "600040.SH", "600050.SH", "300010.SZ", "000020.SZ")
    day1 = [m.traded(code, d1) for code in (*every, "600060.SH")]
    day1 += [m.traded("300020.SZ", d1, close="abc"), m.idle("300030.SZ", d1, isST="x")]
    day1 += [m.traded("000030.SZ", d1), m.traded("000030.SZ", d1)]
    day1 += [row("sh.60001", d1, m.last["600010.SH"], "1", "0"), row("000300.SH", d1, m.last["600010.SH"], "1", "0")]
    day2 = [m.traded(code, d2) for code in every]
    lists = {
        "000300.SH": member_list(d2.isoformat(), "600010.SH", "600030.SH", "600050.SH"),
        "000905.SH": member_list(d1.isoformat(), "000010.SZ", "000020.SZ"),
    }
    tables = {code: factors() for code in ("600030.SH", "600050.SH", "300010.SZ", "000020.SZ")}
    tables["300020.SZ"] = factors(factor_row("300020.SZ", d1, "-1"))
    first = Step([d1, d2], sorted(tables), _days({d1: day1, d2: day2}), _quiet(d1, d2), tables, members=lists)
    day3 = [m.traded(code, d3) for code in (*every, "300030.SZ", "000040.SZ")]
    empty = {"000300.SH": Table([], MEMBER_FIELDS)}
    second = Step([d3], ["300030.SZ"], _days({d3: day3}), _quiet(d3), {"300030.SZ": factors()}, members=empty)
    return [first, second]


HISTORY = [d for d in pl.date_range(dt.date(2026, 9, 21), BASE[-1], eager=True).to_list() if d.weekday() < 5]


def first_build(m: Market) -> list[Step]:
    """The first build of 沪深300 and a list over days in three months, then an update of it.

    Stocks: 600010.SH a member throughout, with an event, a preclose missing on its first bar, after the event and
    on a later day; 600020.SH leaves, suspended before its first bar and in between, one of those days with a
    dropped bar, one a traded status without trades, one malformed prices; 600030.SH joins in the last month and has
    bars from the first; 000010.SZ listed later, its factors not delivered; 000020.SZ suspended on every day;
    000030.SZ without a row; 300010.SZ listed, its rows malformed in every way a history can be; 300020.SZ listed,
    one row, its factors not usable. 600090.SH is a member of 中证500 alone and 600091.SH is on a list that is not
    used: neither is picked.
    Lists: one dated after the day asked for, one before it, an empty one, one dated with no date (twice), two of one
    day, a code that is no stock in two of them.
    Index bars: a day before the first, one malformed."""
    days, last = HISTORY, len(HISTORY) - 1
    m.close |= {"600010.SH": 10_000, "600020.SH": 20_000, "600030.SH": 8_000, "000010.SZ": 15_000, "000020.SZ": 5_000}
    m.close |= {"300010.SZ": 30_000, "300020.SZ": 12_000}
    event, empty = 12, {"preclose": ""}

    def rows(code: str, first: int = 0) -> dict[int, dict]:
        return {t: m.traded(code, days[t]) for t in range(first, len(days))}

    a = {}
    for t, day in enumerate(days):
        pre = fen(m.close["600010.SH"] * 1.0 / 1.25) if t == event else None
        a[t] = m.traded("600010.SH", day, pre=pre) | (empty if t in (0, event, 20) else {})
    b = {}
    for t, day in enumerate(days):
        idle = t < 4 or t in (9, 10)
        b[t] = m.idle("600020.SH", day) if idle else m.traded("600020.SH", day)
    b[2] = b[5] | {"date": days[2].isoformat(), "close": ""}  # dropped, before its first bar: one row for it
    b[9] |= {"tradestatus": "1"}
    b[10] |= {"open": "x", "turn": "x"}  # no bar: its prices are not read
    c, d = rows("600030.SH"), rows("000010.SZ", first=8)
    e = {t: m.idle("000020.SZ", day) for t, day in enumerate(days)}
    f = rows("300010.SZ", first=1)
    f[2] |= {"open": "10.123"}
    f[3] |= {"volume": "1e5"}
    f[4] |= {"high": ""}
    f[5] |= {"low": f[5]["high"], "high": f[5]["low"]}
    f[6] |= {"turn": "n/a"}
    f[7] |= {"isST": "?"}
    f[8] |= {"preclose": "10.1234"}
    f[9] |= {"amount": "12.x"}
    f[10] |= {"amount": f[11]["amount"], "tradestatus": "0"}
    f[13] |= {"amount": "0.0000", "tradestatus": "0"}
    f[14] |= {"preclose": f[14]["preclose"][:-2] + "50"}
    f[16] |= {"volume": ""}
    malformed = [*f.values(), f[17], f[18] | {"turn": "9.000000"}]
    malformed += [f[19] | {"code": "sz.300011"}, f[2] | {"code": "sz.300012"}, f[20] | {"date": "2026/10/19"}]
    malformed += [f[20] | {"date": "2026-10-10"}, f[20] | {"date": ""}]
    history = {
        "600010.SH": _history(a.values()),
        "600020.SH": _history(b.values()),
        "600030.SH": _history(reversed(c.values())),
        "000010.SZ": _history(d.values()),
        "000020.SZ": _history(e.values()),
        "000030.SZ": _history([]),
        "300010.SZ": _history(malformed),
        "300020.SZ": _history([m.traded("300020.SZ", days[last])]),
    }
    oct_, nov = next(d for d in days if d.month == 10), next(d for d in days if d.month == 11)
    lists = {
        "000300.SH": {
            days[0]: member_list("2026-06-15", "600010.SH", "600020.SH", "000001.SH"),
            oct_: member_list((oct_ + dt.timedelta(days=9)).isoformat(), "600010.SH", "000020.SZ", "000030.SZ"),
            nov: member_list(nov.isoformat(), "600010.SH", "600030.SH", "000001.SH", older="2026-06-15"),
            days[last]: member_list(nov.isoformat(), "600010.SH", "600030.SH", "000010.SZ"),
        },
        "000905.SH": {
            days[0]: member_list("2026/06/15", "600091.SH"),
            oct_: Table([], tables.MEMBER_FIELDS),
            nov: member_list("", "600091.SH"),
            days[last]: member_list(days[last].isoformat(), "600090.SH"),
        },
    }
    stepped = factors(
        factor_row("600010.SH", "2025-06-01", "2.000000"), factor_row("600010.SH", days[event], "2.500000")
    )
    own = {code: factors() for code in ("600020.SH", "600030.SH", "000020.SZ", "300010.SZ")}
    own |= {"600010.SH": stepped, "300020.SZ": factors(factor_row("300020.SZ", days[last], "0"))}
    bars = index_table(
        "000300.SH",
        index_row("000300.SH", "2026-09-18", 3_400_000),
        *(index_row("000300.SH", day, 3_500_000 + 1_000 * t) for t, day in enumerate(days)),
        index_row("000300.SH", "", 3_400_000),
    )
    stocks = basic(
        ("600010.SH", "浦发银行", "1999-11-10", ""),
        ("600020.SH", "二号", "2001-01-01", ""),
        ("600030.SH", "退市三号", "2001-02-01", "2026-12-31"),
        ("000010.SZ", "深一号", days[8].isoformat(), ""),
        ("300010.SZ", "", "2020-01-02", ""),
        ("300020.SZ", "坏日期", "2020-13-02", ""),
    )
    build_step = Step(
        list(days),
        adjust_factor=own,
        stock_basic=stocks,
        index_bars={"000300.SH": bars, "000905.SH": index_table("000905.SH")},
        histories="first_build",
        scope=Scope(indexes=("000300.SH",), stocks=("300020.SZ", "300010.SZ")),
        history=history,
        members_on=lists,
    )
    d1 = NEW[0]
    m.close |= {"600090.SH": 6_000, "600040.SH": 11_000}
    traded = ("600010.SH", "600020.SH", "600030.SH", "000010.SZ", "000020.SZ", "300010.SZ", "600090.SH", "600040.SH")
    update = Step(
        [d1],
        ["000020.SZ", "600040.SH"],
        _days({d1: [m.traded(code, d1) for code in traded]}),
        _quiet(d1),
        {"000020.SZ": factors(), "600040.SH": factors()},
        members={"000300.SH": member_list(d1.isoformat(), "600010.SH", "600040.SH", "000020.SZ")},
    )
    return [build_step, update]


def late_build(m: Market) -> list[Step]:
    """A build of two listed stocks with rows from the third day and none on the last (not published yet): the calendar,
    the index bars and the member spans end with them, and the scope starts on their first day. The two rows of that
    day differ, so neither is kept, and 688020.SH has no others: the day is in the calendar, the stock's factors are
    asked for. 600020.SH is out of the index on the second day, which is not in the calendar: it has two spans."""
    days = HISTORY[:12]
    m.close |= {"688010.SH": 40_000, "688020.SH": 50_000}
    rows = [m.traded("688010.SH", day) for day in days[3:-1]]
    differing = [m.traded("688020.SH", days[2]), m.traded("688020.SH", days[2])]
    bars = index_table("000300.SH", *(index_row("000300.SH", day, 3_500_000) for day in days))
    members = {
        days[0]: ("600010.SH", "600020.SH"),
        days[1]: ("600010.SH",),
        days[2]: ("600010.SH", "600020.SH"),
        days[-1]: ("600010.SH", "600030.SH"),
    }
    lists = {"000300.SH": {day: member_list(day.isoformat(), *codes) for day, codes in members.items()}}
    step = Step(
        days,
        adjust_factor={"688010.SH": factors()},
        stock_basic=basic(
            ("688010.SH", "新股", days[3].isoformat(), ""), ("688020.SH", "两样", days[2].isoformat(), "")
        ),
        index_bars={"000300.SH": bars},
        histories="first_build",
        scope=Scope(stocks=("688010.SH", "688020.SH")),
        history={"688010.SH": _history(rows), "688020.SH": _history(differing)},
        members_on=lists,
    )
    return [step]


def rows_of_no_day(m: Market) -> list[Step]:
    """A build with days nobody has a row for: the first, the sixth and the last. The sixth is a trading day all the
    same; the other two are not, and a row dropped for its date or its code is recorded on the trading day next to
    them; where a stock has two of them on one day then, the first one read. 688010.SH has another stock's row on each
    of the three days, and one without a date; 688020.SH one on the last day, after a malformed row of its own on the
    day before; 688030.SH has nothing but one. The member list of the last day, unusable, stays recorded on that day.
    """
    days = HISTORY[:12]
    quiet = (days[0], days[5], days[-1])
    m.close |= {"688010.SH": 40_000, "688020.SH": 50_000}
    a = [m.traded("688010.SH", day) for day in days if day not in quiet]
    b = [m.traded("688020.SH", day) for day in days if day not in quiet]
    b[-1] |= {"volume": "?"}
    other = {day: row("600000.SH", day, m.walk(9_000), "1", "0") for day in quiet}
    history = {
        "688010.SH": _history([*a, *(other[day] for day in quiet), other[days[5]] | {"date": "2026/11/02"}]),
        "688020.SH": _history([*b, other[days[-1]]]),
        "688030.SH": _history([other[days[5]]]),
    }
    step = Step(
        days,
        adjust_factor={code: factors() for code in history},
        stock_basic=basic(*((code, f"名{code[:6]}", "2020-01-02", "") for code in history)),
        histories="first_build",
        scope=Scope(stocks=tuple(history)),
        history=history,
        members_on={"000300.SH": {days[-1]: member_list("", "600010.SH")}},
    )
    return [step]


def whole_build(m: Market) -> list[Step]:
    """A build of every stock: those stock_basic lists at some time in the days, whatever the lists name. Listed before,
    on the last day, delisted on the first day and in between are; delisted before, listed after, without a listing
    date, an index, a B share and a Beijing stock are not. One is listed twice."""
    days = HISTORY[:8]
    before, after = (days[0] - dt.timedelta(days=1)).isoformat(), (days[-1] + dt.timedelta(days=1)).isoformat()
    stocks = basic(
        ("600010.SH", "一", "1999-11-10", ""),
        ("600010.SH", "一", "1999-11-10", ""),
        ("600020.SH", "二", days[-1].isoformat(), ""),
        ("600030.SH", "三", "2001-02-01", days[0].isoformat()),
        ("000010.SZ", "四", "1991-01-01", days[4].isoformat()),
        ("000020.SZ", "五", "1991-01-01", before),
        ("000030.SZ", "六", after, ""),
        ("000040.SZ", "七", "", ""),
        ("000300.SH", "沪深300", "2005-04-08", "", "2"),
        ("900901.SH", "云赛B股", "1992-02-21", ""),
        (BJ, "北交", "2021-11-15", ""),
    )
    m.close |= {"600010.SH": 10_000, "600020.SH": 20_000, "600030.SH": 30_000, "000010.SZ": 5_000}
    history = {
        "600010.SH": _history(m.traded("600010.SH", day) for day in days),
        "600020.SH": _history([m.traded("600020.SH", days[-1])]),
        "600030.SH": _history([m.traded("600030.SH", days[0])]),
        "000010.SZ": _history(m.traded("000010.SZ", day) for day in days[:5]),
    }
    step = Step(
        days,
        adjust_factor={code: factors() for code in history},
        stock_basic=stocks,
        histories="first_build",
        scope=ALL,
        history=history,
        members_on={"000300.SH": {days[0]: member_list(days[0].isoformat(), "600010.SH", "000020.SZ")}},
    )
    return [step]


WINTER = [
    d for d in pl.date_range(dt.date(2025, 12, 10), dt.date(2026, 1, 22), eager=True).to_list() if d.weekday() < 5
]


def in_pieces(m: Market) -> list[Step]:
    """A build of 沪深300 and a list from New Year's Day on, two backfills of the days before, then an update.

    Members throughout: 600010.SH with an event in each of the three spans, and one on the build's first day, where it
    has no preclose: derived once the day before is there; 600020.SH the same without an event; 600040.SH suspended over
    all of the first backfill and the build's first days; 000020.SZ with the events of 600010.SH and a factor table that
    is not usable in the first backfill: it keeps its factors until the second. Members of the first span alone:
    600030.SH; 600080.SH, suspended until the build's days; 600100.SH, suspended on every day until the update but
    one, whose bar is dropped.
    600050.SH leaves in the first span and comes back in the last. 600070.SH joins on the first day of the second span
    and leaves on the last one's. 600060.SH joins on the last day of the second, as the list of the day after says.
    600090.SH is delisted in the second. 000010.SZ joins once listed. 300010.SZ is in the list, with a dropped bar and a
    malformed row in the added days."""
    spans, d = [WINTER[:8], WINTER[8:16], WINTER[16:-1]], WINTER[-1]
    always = ("600010.SH", "600020.SH", "600040.SH", "000020.SZ")
    lists = {  # by the day asked for: the day it is dated, its members
        0: (0, *always, "600030.SH", "600050.SH", "600080.SH", "600090.SH", "600100.SH"),
        5: (5, *always, "600090.SH"),
        8: (8, *always, "600090.SH", "600070.SH"),
        16: (15, *always, "600060.SH"),
        20: (20, *always, "600060.SH", "600050.SH", "000010.SZ"),
        30: (20, *always, "600060.SH", "600050.SH", "000010.SZ"),
    }
    codes = sorted({code for _, *members in lists.values() for code in members} | {"300010.SZ"})
    m.close |= {code: 5_000 + 3_000 * n for n, code in enumerate(codes)}
    idle = {"600040.SH": range(8, 19), "600080.SH": range(16), "600100.SH": range(31)}
    listed = {"600090.SH": range(11), "000010.SZ": range(20, 31)}
    events, rows = {4: 1.25, 11: 1.6, 16: 2.0, 25: 2.5}, {code: {} for code in codes}
    for t, day in enumerate(WINTER[:-1]):
        step = events[t] / max([1.0, *(f for u, f in events.items() if u < t)]) if t in events else 1.0
        for code in codes:
            if t not in listed.get(code, range(31)):
                continue
            pre = fen(m.close[code] / step) if t in events and code in ("600010.SH", "000020.SZ") else None
            rows[code][t] = m.idle(code, day) if t in idle.get(code, ()) else m.traded(code, day, pre=pre)
    for code in ("600010.SH", "600020.SH"):
        rows[code][16] |= {"preclose": ""}
    rows["300010.SZ"][9] |= {"close": ""}
    rows["600100.SH"][3] = m.traded("600100.SH", WINTER[3]) | {"close": ""}
    rows["300010.SZ"][13] |= {"isST": "?"}
    table = [("2020-01-02", 1.0), *((WINTER[t].isoformat(), f) for t, f in events.items())]
    own = {code: factors() for code in codes}
    own |= {c: factors(*(factor_row(c, day, f"{f:.6f}") for day, f in table)) for c in ("600010.SH", "000020.SZ")}
    dates = {"600090.SH": ("2001-01-01", WINTER[11].isoformat()), "000010.SZ": (WINTER[20].isoformat(), "")}
    stocks = basic(*((code, f"名{code[:6]}", *dates.get(code, ("2001-01-01", ""))) for code in codes))
    steps = []
    for k, asked in ((2, (16, 20, 30)), (1, (8, 16)), (0, (0, 5, 8))):
        bad = {"000020.SZ": factors(factor_row("000020.SZ", spans[1][0], "-1"))} if k == 1 else {}
        steps.append(
            Step(
                list(spans[k]),
                adjust_factor=own | bad,
                stock_basic=stocks,
                index_bars={
                    "000300.SH": index_table("000300.SH", *(index_row("000300.SH", day, 3_500_000) for day in spans[k]))
                },
                histories="first_build" if k == 2 else "backfill",
                scope=Scope(indexes=("000300.SH",), stocks=("300010.SZ",)) if k == 2 else None,
                history={code: _history(found.values()) for code, found in rows.items()},
                members_on={
                    "000300.SH": {WINTER[t]: member_list(WINTER[lists[t][0]].isoformat(), *lists[t][1:]) for t in asked}
                },
            )
        )
    traded = _days({d: [m.traded(code, d) for code in codes if code != "600090.SH"]})
    return [*steps, Step([d], daily=traded, daily_factor=_quiet(d))]


def widened(m: Market) -> list[Step]:
    """A home of 沪深300 given 中证500 and a list from its thirteenth day on, then from its first, then a stock that did
    not trade; an update that adds a member, and its history.

    Members of 中证500 throughout: 600030.SH, with an event in both parts, and 600020.SH, which the home has, its two
    spans of 沪深300 next to each other. The stock that did not trade comes with a new name of 600010.SH's. 600040.SH
    left in the first part, 600050.SH too and came back in the second, 600060.SH joins on the second's first day,
    suspended on it. 300010.SZ is in the list."""
    end, day = len(BASE) - 1, NEW[0]
    for code in ("600010.SH", "600020.SH"):
        m.stock(code)
    for code, first, last in (("600010.SH", 0, end), ("600020.SH", 0, 9), ("600020.SH", 10, end)):
        m.span("399300.SZ", code, first, last)
    m.span("000905.SH", "600020.SH", 0, end)
    m.span("000905.SH", "600030.SH", 0, end)
    m.span("000905.SH", "600040.SH", 0, 5)
    m.span("000905.SH", "600050.SH", 0, 3)
    m.span("000905.SH", "600050.SH", 15, end)
    m.span("000905.SH", "600060.SH", 12, end)
    codes = ("600030.SH", "600040.SH", "600050.SH", "600060.SH", "600070.SH", "300010.SZ")
    m.close |= {code: 6_000 + 4_000 * n for n, code in enumerate(codes)}
    rows = {code: [] for code in codes}
    for t, x in enumerate(BASE):
        for code in codes:
            pre = fen(m.close[code] / 1.25) if code == "600030.SH" and t in (7, 16) else None
            idle = code == "600060.SH" and t == 12
            rows[code].append(m.idle(code, x) if idle else m.traded(code, x, pre=pre))
    own = {code: factors() for code in codes}
    own["600030.SH"] = factors(
        factor_row("600030.SH", "2020-01-02", "1.000000"),
        factor_row("600030.SH", BASE[7], "1.250000"),
        factor_row("600030.SH", BASE[16], "1.562500"),
    )
    every = ("600010.SH", "600020.SH", *codes)
    given = {
        "adjust_factor": own,
        "stock_basic": basic(*((code, f"名{code[:6]}", "2001-01-01", "") for code in (*every, "300020.SZ"))),
        "history": {code: _history(found) for code, found in rows.items()},
        "histories": "extend",
    }
    renamed = basic(*((code, f"新{code[:6]}", "2001-01-01", "") for code in (*every, "300020.SZ")))
    both = Scope(indexes=("000905.SH",), stocks=("300010.SZ",))
    update = Step([day], daily=_days({day: [m.traded(code, day) for code in every]}), daily_factor=_quiet(day))
    update.members = {
        "000300.SH": member_list(day.isoformat(), "600010.SH", "600020.SH"),
        "000905.SH": member_list(day.isoformat(), "600020.SH", "600030.SH", "600050.SH", "600060.SH", "600070.SH"),
    }
    return [
        Step(BASE[12:], scope=both, **given),
        Step(list(BASE), scope=both, **given),
        Step(list(BASE), scope=Scope(stocks=("300020.SZ",)), **given | {"stock_basic": renamed}),
        update,
        Step(list(BASE), histories="join", history=given["history"], adjust_factor=own),
    ]


def joined(m: Market) -> list[Step]:
    """An update that brings new members their first bars, or a further layer to owe theirs, their history up to it,
    then another update. The home holds 沪深300 from its first day on and 中证500 from its third.

    New to 沪深300: 600030.SH, with an event in its history, a suspended day and a bar dropped on a traded status;
    600040.SH suspended on every day before; 600050.SH, not asked for: listed on the update's day; 600070.SH without a
    row before; 600080.SH, which has bars before but no row on the update's day, and its name from the join; 600060.SH,
    which the home has from the third day on as a member of 中证500. New to 中证500 alone: 300010.SZ, a row malformed, one
    whose amount is not its volume's and one without a price; 300030.SZ, which has no row on the update's day. The
    home's 600020.SH has stored conflicts on the days, and a bar without a preclose, which stay, as do 600010.SH's first
    preclose, a derived one, and the suspension of a stock without a bar. The first bar the home has of 600060.SH has a derived preclose."""
    for code in ("600010.SH", "600020.SH", BJ):
        m.stock(code)
    m.stock("600060.SH", first=2)
    end = len(BASE) - 1
    for code in ("600010.SH", "600020.SH"):
        m.span("399300.SZ", code, 0, end)
    m.span("000905.SH", "600060.SH", 0, end)
    m.issue("daily_status", "600020.SH", BASE[5], "tradestatus_conflict", "no_bar", {"tradestatus": 1, "volume": None})
    m.issue("bars", "600020.SH", BASE[6], "price_missing", "row_dropped", {"check": "price"})
    next(r for r in m.rows["bars"] if r["code"] == "600010.SH")["preclose_derived"] = True
    never = {"first_date": None, "tradestatus": 0}
    m.issue("daily_status", "600090.SH", BASE[4], "before_first_bar", "status_dropped", never)
    next(r for r in m.rows["bars"] if (r["code"], r["date"]) == ("600020.SH", BASE[9]))["preclose"] = None
    d1, d2, _ = NEW
    new = ("600030.SH", "600040.SH", "600050.SH", "600070.SH", "300010.SZ")
    every = ("600010.SH", "600020.SH", "600060.SH", *new)
    updates = [m.traded(code, d1) for code in every[:3]]
    m.close |= {"600030.SH": 24_000, "600040.SH": 9_000, "600050.SH": 7_000, "300010.SZ": 6_000}
    m.close |= {"600070.SH": 12_000, "600080.SH": 13_000, "300030.SZ": 14_000}
    a = [
        m.idle("600030.SH", x)
        if t == 6
        else m.traded("600030.SH", x, pre=fen(m.close["600030.SH"] / 1.2) if t == 11 else None)
        for t, x in enumerate(BASE)
    ]
    a[8] |= {"high": ""}
    c = [m.traded("300010.SZ", x) for x in BASE]
    c[5] |= {"turn": "?"}
    c[7] |= {"amount": "5.0000"}
    c[9] |= {"high": ""}
    first = next(r for r in m.rows["bars"] if r["code"] == "600060.SH")
    early = [row("600060.SH", x, Bar(*[first["preclose"]] * 5, 1_000, 10_000.0, 1.0), "1", "0") for x in BASE[:2]]
    first |= {"preclose": first["preclose"] + 100, "preclose_derived": True}
    history = {
        "600030.SH": _history(a),
        "600040.SH": _history(m.idle("600040.SH", x) for x in BASE),
        "600060.SH": _history(early),
        "600070.SH": _history([]),
        "600080.SH": _history(m.traded("600080.SH", x) for x in BASE),
        "300010.SZ": _history(c),
        "300030.SZ": _history(m.traded("300030.SZ", x) for x in BASE),
    }
    own = {code: factors() for code in history}
    own["600030.SH"] = factors(
        factor_row("600030.SH", "2020-01-02", "1.000000"), factor_row("600030.SH", BASE[11], "1.200000")
    )
    updates += [m.traded(code, d1) for code in every[3:]]
    listed = {"600050.SH": d1.isoformat()}
    stocks = basic(*((c, f"名{c[:6]}", listed.get(c, "2001-01-01"), "") for c in (*every, "600080.SH", "300030.SZ")))
    update = Step([d1], sorted(own), _days({d1: updates}), _quiet(d1), own)
    update.members = {
        "000300.SH": member_list(d1.isoformat(), "600010.SH", "600060.SH", "600080.SH", *new[:-1]),
        "000905.SH": member_list(d1.isoformat(), "300010.SZ", "300030.SZ"),
    }
    join = Step(list(BASE), adjust_factor=own, stock_basic=stocks, histories="join", history=history)
    traded = [m.traded(code, d2) for code in (*every, "600080.SH")]
    after = Step([d2], daily=_days({d2: traded}), daily_factor=_quiet(d2))
    return [update, join, after]


def build_stopped(kind: str, change: Callable[[Step], None]) -> Callable[[Market], list[Step]]:
    """A build that stops with kind, change making its input unusable."""

    def case(m: Market) -> list[Step]:
        [step] = late_build(m)
        step.stop = kind
        change(step)
        return [step]

    return case


def _build_no_days(step: Step) -> None:
    step.days, step.index_bars, step.history, step.members_on = [], {}, {}, {}


def _suspended(step: Step) -> None:
    for row in step.history["688010.SH"].rows:
        row |= {"volume": "0", "tradestatus": "0"}


def _no_rows(step: Step) -> None:
    step.history["688010.SH"].rows.clear()


def _history_fields(step: Step) -> None:
    step.history["688010.SH"].fields = histories.FIELDS[:-1]


def _history_basic_fields(step: Step) -> None:
    step.stock_basic.fields = tables.BASIC_FIELDS[:-1]


def _lists_fields(step: Step) -> None:
    step.members_on["000300.SH"][step.days[-1]].fields = tables.MEMBER_FIELDS[1:]


def _build_overrides(step: Step) -> None:
    step.overrides = overrides(("688010.SH", "delisted"))


def _history(rows) -> Table:
    """A stock's rows as query_history_k_data_plus gives them: a snapshot's, with fewer fields."""
    return Table(list(rows), histories.FIELDS)


CSI300 = Scope(indexes=("000300.SH",))

SCOPES = {  # the data scope of a case's home: every stock, one index, and layers with since (four with a list)
    "factors": [Layer(ALL, BASE[0])],
    "chain": [Layer(Scope(indexes=("000300.SH",), stocks=("300010.SZ", "300020.SZ")), BASE[0])],
    "scoped": [
        Layer(Scope(indexes=("000300.SH",), stocks=("300010.SZ",)), BASE[2]),
        Layer(CSI300, BASE[0]),
    ],
    "join": [Layer(Scope(indexes=OFFERED), BASE[2]), Layer(CSI300, BASE[0])],
    "widened": [Layer(CSI300, BASE[0])],
    "refill": [Layer(ALL, BASE[5]), Layer(Scope(indexes=OFFERED, stocks=("600010.SH",)), BASE[0])],
    "overrides": [Layer(Scope(indexes=OFFERED), BASE[3]), Layer(Scope(indexes=("000905.SH",)), BASE[0])],
}

CASES = {  # name: seed, case
    "plain": (21, plain),
    "factors": (22, factor_case),
    "adjustment": (23, adjustment),
    "limits": (24, limits),
    "flagged": (25, flagged),
    "skipped": (26, skipped),
    "chain": (27, chain),
    "preclose": (28, preclose),
    "tables": (29, other_tables),
    "members-on-a-day": (30, members_on_a_day),
    "refill": (42, refilled),
    "stop-refill-no-days": (43, refill_stopped("no_days", list)),
    "stop-refill-absent": (44, refill_stopped("day_absent", lambda: [BASE[-1], NEW[0]])),
    "stop-refill-overrides": (
        46,
        refill_stopped("overrides", lambda: [BASE[-1]], overrides(("600010.SH", "delisted"))),
    ),
    "overrides": (45, overridden),
    "scoped": (46, scoped),
    "build": (47, first_build),
    "build-late": (48, late_build),
    "build-whole": (49, whole_build),
    "in-pieces": (57, in_pieces),
    "widened": (59, widened),
    "join": (58, joined),
    "build-no-day": (58, rows_of_no_day),
    "stop-build-no-days": (50, build_stopped("no_days", _build_no_days)),
    "stop-build-suspended": (51, build_stopped("no_bars", _suspended)),
    "stop-build-no-rows": (52, build_stopped("no_bars", _no_rows)),
    "stop-build-fields": (53, build_stopped("fields", _history_fields)),
    "stop-build-basic-fields": (54, build_stopped("fields", _history_basic_fields)),
    "stop-build-member-fields": (55, build_stopped("fields", _lists_fields)),
    "stop-build-overrides": (56, build_stopped("overrides", _build_overrides)),
    "stop-no-days": (31, stopped("no_days", _no_days)),
    "stop-day-present": (32, stopped("day_present", _present)),
    "stop-calendar-hole": (33, stopped("calendar_hole", _hole)),
    "stop-snapshot-missing": (34, stopped("snapshot_missing", _missing)),
    "stop-snapshot-empty": (35, stopped("snapshot_missing", _empty)),
    "stop-fields": (36, stopped("fields", _fields)),
    "stop-factor-fields": (37, stopped("fields", _factor_fields)),
    "stop-snapshot-date": (38, stopped("snapshot_date", _wrong_date)),
    "stop-basic-fields": (39, stopped("fields", _basic_fields)),
    "stop-index-fields": (40, stopped("fields", _index_fields)),
    "stop-member-fields": (41, stopped("fields", _member_fields)),
}
