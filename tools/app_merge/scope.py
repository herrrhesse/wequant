"""Which stocks the App's data holds from which day (crates/wq-data's merge::scope), with wequant's own needed: a layer
of the data scope owes every stock it picks at some time since its first day the whole history from that day on.

wequant.data.build picks the stocks of each segment on their own, and update those of the last day: a stock that leaves
an index, or comes back to it, then lacks the years in between."""

from __future__ import annotations

import datetime as dt

import polars as pl

from tools.app_merge.screen import _code_check
from wequant.data.scope import Layer, Scope, layers, needed
from wequant.data.sources.baostock import from_baostock, to_baostock
from wequant.data.store import Store

NO_STOCKS = pl.DataFrame(schema=dict.fromkeys(("code", "ipoDate", "outDate", "type"), pl.String))


def held(store: Store) -> list[Layer]:
    """The layers of store's data scope."""
    return layers(store.manifest(), store.read_table("calendar")["date"].min())


def due(found: list[Layer], last: dt.date, basic: pl.DataFrame, members: pl.DataFrame) -> dict[str, dt.date]:
    """The day from which on the layers owe each stock (600000.SH) its bars, up to last."""
    days = {}
    for layer in found:
        for code in _picked(layer.scope, layer.since, last, basic, members):
            days[code] = min(layer.since, days.get(code, layer.since))
    return days


def owed(
    before: dict[str, dt.date],
    now: dict[str, dt.date],
    bars: dict[str, dt.date],
    days: list[dt.date],
    basic: pl.DataFrame,
) -> dict[str, list[dt.date]]:
    """The days to fetch of each stock the data owes from an earlier day now than before: from then to the day before
    the first bar it has (bars), as far as stock_basic says it was listed in them; in the order of BaoStock's codes."""
    listed = {row["code"]: (row["ipoDate"], row["outDate"]) for row in basic.to_dicts()}
    found = {}
    for code in sorted(now, key=to_baostock):
        if code in before and before[code] <= now[code]:
            continue
        window = [day for day in days if day >= now[code] and (code not in bars or day < bars[code])]
        start, end = listed.get(to_baostock(code), ("", ""))
        if window and start <= window[-1].isoformat() and (end == "" or end >= window[0].isoformat()):
            found[code] = window
    return found


def first_bars(store: Store) -> dict[str, dt.date]:
    """Each stock's first bar."""
    return dict(store.read_table("bars").group_by("code").agg(pl.col("date").min()).rows())


def _picked(scope: Scope, first: dt.date, last: dt.date, basic: pl.DataFrame, members: pl.DataFrame) -> set[str]:
    """needed over the days, without the codes that are no stock's and the Beijing stocks BaoStock does not have."""
    stocks = tuple(code for code in scope.stocks if not code.endswith(".BJ"))
    if not (scope.all or scope.indexes or stocks):
        return set()
    codes = needed(Scope(all=scope.all, indexes=scope.indexes, stocks=stocks), first, last, basic, members)
    return {from_baostock(code) for code in codes if _code_check(code) is None}
