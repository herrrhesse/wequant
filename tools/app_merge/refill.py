"""The App's refill, done in polars on a WeQuant home: the answer crates/wq-data's merge::Refill has to match byte for
byte once both are in the App format (tools.diff.merge_fixtures).

BaoStock's snapshots of days the version already has are written into their cells. A source value fills an empty cell
or replaces a derived preclose, never a stored source value: where they differ the stored one stays and a flagged row
records both. A traded row without a bar inside its stock's span becomes a bar (its preclose derived when the snapshot
gives none, and the derived preclose of the bar after it derived anew); one outside the span is left out and recorded.
Status rows fill empty cells from the first bar on; earlier ones are dropped as the merge drops them. Then the checks
every merge recomputes, and the limit check."""

from __future__ import annotations

import datetime as dt
from collections.abc import Iterable
from pathlib import Path

import polars as pl

from tools.app_merge import preclose
from tools.app_merge.flags import conflict, issue
from tools.app_merge.reference import (
    KEY,
    Stop,
    _cells,
    _daily,
    _newest,
    _rows,
    _snapshot,
    _table,
    check_overrides,
)
from tools.app_merge.screen import screen
from wequant.data.issues import encode
from wequant.data.merge.assemble import BJ, STATE
from wequant.data.merge.audit import check_adjustment
from wequant.data.merge.daily import paid
from wequant.data.merge.detect import close_flags
from wequant.data.raw import BaoStockRaw
from wequant.data.schema import DATA_ISSUES
from wequant.data.store import Store
from wequant.rules.tables import KIND as LIMIT_KIND
from wequant.rules.tables import check_store

PRICES = ("open", "high", "low", "close")
VOLUME_RTOL, VOLUME_ATOL, AMOUNT_RTOL = 1e-6, 100, 1e-5  # wequant.data.merge.audit's


def refill(store: Store, raw_root: Path, days: Iterable[dt.date]) -> pl.DataFrame:
    """Refill the days from raw_root's snapshots as one version, then commit the limit check; Stop when an input cannot
    be used. Returns (code, date, preclose_source) of each bar whose preclose the refill sourced or derived."""
    check_overrides(store)
    days = check_days(store, days)
    raw = BaoStockRaw(raw_root)
    source = f"baostock@{_newest(_versions(raw, days))}"
    listed = {day: _rows(_table(path)) for day in days if (path := raw.daily_factor(day)).exists()}
    parsed, records, dropped = _screened(raw, days, source)
    rows = _placed(parsed, store.read_table("bars"))
    bars, found, touched = _bars(store.read_table("bars"), rows, source)
    records += found
    bars, derived = _derived(bars, touched, store.read_table("adj_factor"), listed)
    records += _added_flags(bars, rows, touched, source)
    status, early = _statuses(store.read_table("daily_status"), rows, dropped, source)
    records += early + _conflicts(bars, status, days, dropped, source)
    issues = _assembled(store.read_table("data_issues"), records, _state(bars, store, source), days)
    store.commit({"refill": source}, replace={"bars": bars, "daily_status": status, "data_issues": issues})
    check_store(store, commit=True)
    return derived


def check_days(store: Store, days: Iterable[dt.date]) -> list[dt.date]:
    """The days sorted; Stop when there are none or one is not in the calendar."""
    days = sorted(set(days))
    if not days:
        raise Stop("no_days", "no day to refill")
    absent = sorted(set(days) - set(store.read_table("calendar")["date"]))
    if absent:
        raise Stop("day_absent", f"not in the version: {absent}")
    return days


def _versions(raw: BaoStockRaw, days: list[dt.date]) -> set[str]:
    """The BaoStock client versions of the days' snapshots; Stop on a missing or empty one, or one of other fields or
    days."""
    return {v for day in days for v in _snapshot(raw.daily(day), day)["_baostock_version"]}


def _screened(raw: BaoStockRaw, days: list[dt.date], source: str) -> tuple[pl.DataFrame, list[dict], pl.DataFrame]:
    """The days' snapshot rows screened one day at a time: the rows kept, parsed; the issues; the cells whose bar a
    check dropped."""
    parsed, issues, dropped = [], [], []
    for day in days:
        screened = screen(day, _rows(_snapshot(raw.daily(day), day)), source)
        parsed.append(_daily([screened], source))
        issues += screened.issues
        dropped.append(_cells([screened.dropped]))
    return pl.concat(parsed), issues, pl.concat(dropped)


def _placed(rows: pl.DataFrame, bars: pl.DataFrame) -> pl.DataFrame:
    """The parsed snapshot rows with traded (a bar), status (a status row) and position against the code's span."""
    spans = bars.filter(~BJ).group_by("code").agg(first=pl.col("date").min(), last=pl.col("date").max())
    position = (
        pl.when(pl.col("first").is_null())
        .then(pl.lit("new_code"))
        .when(pl.col("date") < pl.col("first"))
        .then(pl.lit("before_first"))
        .when(pl.col("date") > pl.col("last"))
        .then(pl.lit("after_last"))
        .otherwise(pl.lit("inside"))
    )
    return rows.join(spans, on="code", how="left").with_columns(
        traded=pl.col("volume").fill_null(0) > 0, status=pl.col("tradestatus").is_not_null(), position=position
    )


def _bars(bars: pl.DataFrame, rows: pl.DataFrame, source: str) -> tuple[pl.DataFrame, list[dict], pl.DataFrame]:
    """The bars with the snapshot's bars compared, filled and added; the rows recorded; (code, date, preclose_source,
    added) of each bar whose preclose was sourced or that was added."""
    traded = rows.filter(pl.col("traded"))
    records = [
        issue("outside_span", "row_dropped", r["code"], r["date"], {"position": r["position"]}, source)
        for r in traded.filter(pl.col("position") != "inside").iter_rows(named=True)
    ]
    inside = traded.filter(pl.col("position") == "inside")
    stored = bars.select(*KEY, pl.all().exclude(KEY).name.prefix("store_"))
    both = inside.join(stored, on=KEY, how="inner")
    records += _differences(both, source)
    sourced = pl.col("preclose").is_not_null() & (pl.col("store_preclose_derived") | pl.col("store_preclose").is_null())
    filled = both.select(
        *KEY,
        new_preclose=pl.when(sourced).then("preclose"),
        new_turn=pl.when(pl.col("store_turn").is_null()).then("turn"),
    )
    joined = bars.join(filled, on=KEY, how="left", maintain_order="left")
    hit = pl.col("new_preclose").is_not_null()
    updated = joined.with_columns(
        preclose=pl.coalesce("new_preclose", "preclose"),
        preclose_derived=pl.when(hit).then(False).otherwise("preclose_derived"),
        turn=pl.coalesce("new_turn", "turn"),
    ).select(bars.columns)
    new = inside.join(stored, on=KEY, how="anti")
    records += [
        issue("bar_added", "row_added", r["code"], r["date"], {"position": "inside"}, source)
        for r in new.iter_rows(named=True)
    ]
    added = new.select(
        *KEY, *PRICES, "volume", "amount", "turn", "preclose", preclose_derived=pl.lit(False), tradestatus="tradestatus"
    ).with_columns(is_st=new["is_st"], source=pl.lit(source))
    out = pl.concat([updated, added.select(bars.columns).cast(bars.schema)]).sort(KEY)
    touched = pl.concat(
        [
            both.filter(sourced).select(*KEY, preclose_source=pl.lit(0, pl.Int8), added=pl.lit(False)),
            new.select(*KEY, preclose_source=pl.lit(0, pl.Int8), added=pl.lit(True)),
        ]
    )
    return out, records, touched


def _differences(both: pl.DataFrame, source: str) -> list[dict]:
    """The flagged rows of snapshot bars against stored ones: prices, volume and amount differing, a raw preclose odd
    where it replaces a derived one, a raw preclose other than a stored source one."""
    gap = (pl.col("volume") - pl.col("store_volume")).abs()
    checks = {
        "price_differs": pl.any_horizontal(pl.col(p) != pl.col(f"store_{p}") for p in PRICES),
        "volume_differs": (gap / pl.col("store_volume").abs() > VOLUME_RTOL) & (gap > VOLUME_ATOL),
        "amount_differs": (pl.col("amount") - pl.col("store_amount")).abs() / pl.col("store_amount").abs()
        > AMOUNT_RTOL,
        "preclose_odd": pl.col("preclose").is_not_null()
        & (pl.col("store_preclose_derived") | pl.col("store_preclose").is_null())
        & (pl.col("preclose") % 10 != 0),
        "source_differs": pl.col("preclose").is_not_null()
        & ~pl.col("store_preclose_derived")
        & pl.col("store_preclose").is_not_null()
        & (pl.col("preclose") != pl.col("store_preclose")),
    }
    fields = {
        "price_differs": [*PRICES, *(f"store_{p}" for p in PRICES)],
        "volume_differs": ["volume", "store_volume"],
        "amount_differs": ["amount", "store_amount"],
        "preclose_odd": ["preclose"],
        "source_differs": ["preclose", "store_preclose"],
    }
    found = []
    for kind, check in checks.items():
        for r in both.filter(check.fill_null(False)).iter_rows(named=True):
            found.append(issue(kind, "flagged", r["code"], r["date"], {f: r[f] for f in fields[kind]}, source))
    return found


def _derived(
    bars: pl.DataFrame, touched: pl.DataFrame, adj: pl.DataFrame, listed: dict[dt.date, list[dict]]
) -> tuple[pl.DataFrame, pl.DataFrame]:
    """The bars with each added bar's missing preclose derived and the bar after it derived anew while its preclose is
    derived; touched with their preclose sources (later rows win)."""
    added = touched.filter(pl.col("added"))
    events = {code: list(zip(g["ex_date"], g["factor"])) for (code,), g in adj.sort("ex_date").group_by("code")}
    ex_dates = preclose._listed(listed)
    found = []
    for (code,), group in bars.filter(pl.col("code").is_in(added["code"].implode())).group_by("code"):
        series = group.sort("date").to_dicts()
        dates = [b["date"] for b in series]
        for day in added.filter(pl.col("code") == code)["date"]:
            at = dates.index(day)
            wanted = [at] if series[at]["preclose"] is None else []
            if at + 1 < len(series) and series[at + 1]["preclose_derived"]:
                wanted.append(at + 1)
            for i in wanted:
                before = series[i - 1] if i > 0 else None
                found.append(preclose._filled(series[i], before, events.get(code, []), ex_dates.get(code, [])))
    filled = pl.DataFrame(found, schema={**preclose.SOURCES, "preclose": pl.Int32}, orient="row")
    joined = bars.join(filled.select(*KEY, new="preclose", hit=pl.lit(True)), on=KEY, how="left", maintain_order="left")
    hit = pl.col("hit").fill_null(False)
    out = joined.with_columns(
        preclose=pl.when(hit).then("new").otherwise("preclose"),
        preclose_derived=pl.when(hit).then(pl.col("new").is_not_null()).otherwise("preclose_derived"),
    ).select(bars.columns)
    sources = pl.concat([touched.select(list(preclose.SOURCES)), filled.select(list(preclose.SOURCES))])
    return out, sources


def _added_flags(bars: pl.DataFrame, rows: pl.DataFrame, touched: pl.DataFrame, source: str) -> list[dict]:
    """The merge's flags on each added bar (merge::detect::flag): preclose_odd, then the first of stale_volume,
    amount_carried (against the code's bar before) and average_price."""
    added = touched.filter(pl.col("added")).select(KEY)
    raw = rows.filter(pl.col("traded")).select(*KEY, *PRICES, "preclose", "volume", "amount", "tradestatus")
    prior = bars.sort(KEY).select(
        *KEY,
        prior_volume=pl.col("volume").shift(1).over("code"),
        prior_amount=pl.col("amount").shift(1).over("code"),
    )
    found = []
    for r in added.join(raw, on=KEY).join(prior, on=KEY).with_columns(paid=paid()).sort(KEY).iter_rows(named=True):
        flag = lambda kind: issue(kind, "flagged", r["code"], r["date"], conflict(kind, r), source)  # noqa: E731
        if r["preclose"] is not None and r["preclose"] % 10 != 0:
            found.append(flag("preclose_odd"))
        carried = r["prior_volume"] is not None and _fen(r["prior_amount"]) == _fen(r["amount"])
        if r["tradestatus"] == 0 and r["amount"] == 0:
            found.append(flag("stale_volume"))
        elif carried and r["prior_volume"] != r["volume"]:
            found.append(flag("amount_carried"))
        elif not r["paid"]:
            found.append(flag("average_price"))
    return found


def _fen(amount: float) -> int:
    """The amount in whole fen, half to even (merge::detect::fen)."""
    return round(amount * 100)


def _statuses(
    status: pl.DataFrame, rows: pl.DataFrame, dropped: pl.DataFrame, source: str
) -> tuple[pl.DataFrame, list[dict]]:
    """daily_status with each status row from the code's first bar on filling an empty cell (a traded row outside the
    span left out); a before_first_bar row for each earlier one, unless a rule dropped that day's bar."""
    rows = rows.filter(pl.col("status") & ~(pl.col("traded") & (pl.col("position") != "inside")))
    kept = rows.filter(pl.col("position").is_in(["inside", "after_last"]))
    new = kept.join(status, on=KEY, how="anti").select(*KEY, "tradestatus", "is_st", source=pl.lit(source))
    early = rows.filter(pl.col("position").is_in(["new_code", "before_first"])).join(dropped, on=KEY, how="anti")
    found = [
        _row(
            "daily_status",
            r,
            "before_first_bar",
            "status_dropped",
            {"first_date": r["first"], "tradestatus": r["tradestatus"]},
            source,
        )
        for r in early.iter_rows(named=True)
    ]
    return pl.concat([status, new.cast(status.schema)]).sort(KEY), found


def _conflicts(
    bars: pl.DataFrame, status: pl.DataFrame, days: list[dt.date], dropped: pl.DataFrame, source: str
) -> list[dict]:
    """tradestatus_conflict on the days: bar_kept where a bar has a suspended status row, no_bar where a traded status
    row has no bar, unless a rule dropped that bar."""
    on_days = status.filter(pl.col("date").is_in(days)).select(*KEY, "tradestatus")
    joined = on_days.join(bars.select(*KEY, "volume", bar=pl.lit(True)), on=KEY, how="left")
    bar = pl.col("bar").fill_null(False)
    kept = joined.filter(bar & (pl.col("tradestatus") == 0)).with_columns(action=pl.lit("bar_kept"))
    lost = joined.filter(~bar & (pl.col("tradestatus") == 1)).join(dropped, on=KEY, how="anti")
    rows = pl.concat([kept, lost.with_columns(action=pl.lit("no_bar"))])
    return [
        _row(
            "daily_status",
            r,
            "tradestatus_conflict",
            r["action"],
            {"tradestatus": r["tradestatus"], "volume": r["volume"]},
            source,
        )
        for r in rows.iter_rows(named=True)
    ]


def _row(table: str, r: dict, kind: str, action: str, detail: dict, source: str) -> dict:
    return {"table": table, "code": r["code"], "date": r["date"], "kind": kind, "action": action,
            "detail": encode(detail), "source": source}  # fmt: skip


def _state(bars: pl.DataFrame, store: Store, source: str) -> pl.DataFrame:
    """The STATE rows recomputed over every bar, those without a source preclose left out of the checks."""
    after = bars.filter(~BJ).select(*KEY, "close", "preclose", "preclose_derived").sort(KEY)
    after = after.with_columns(preclose_derived=pl.col("preclose_derived") | pl.col("preclose").is_null())
    adj = store.read_table("adj_factor").filter(~BJ)
    flagged, checked = check_adjustment(after, adj, source)
    return pl.concat([flagged, close_flags(checked, after, source)])


def _assembled(base: pl.DataFrame, records: list[dict], state: pl.DataFrame, days: list[dt.date]) -> pl.DataFrame:
    """The version's rows without the STATE and limit kinds, the days' status conflicts and the keys records has; then
    records and state (merge::conclude)."""
    key = list(DATA_ISSUES.key)
    new = pl.DataFrame(records, schema=DATA_ISSUES.schema)
    recomputed = pl.col("kind").is_in([*STATE, LIMIT_KIND]) | (
        (pl.col("kind") == "tradestatus_conflict") & pl.col("date").is_in(days)
    )
    kept = base.filter(~recomputed).join(new.select(key), on=key, how="anti")
    return pl.concat([kept, new, state.select(list(DATA_ISSUES.schema))]).sort(key)
