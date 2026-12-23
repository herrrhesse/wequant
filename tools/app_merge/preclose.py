"""The preclose of a merged bar whose snapshot gives none, derived as crates/wq-data's merge::preclose does: from the
code's bar before it (suspensions skipped), its close over the factor step when the merged factors have an event
between the two bars (2), else its close (1; 3 when a daily factor table lists an event the factors lack); without a
bar before it the preclose stays empty. The plan's checks are then recomputed on source values only (preclose_source
0): a derived or empty preclose is no exchange preclose.

A merge of histories puts bars of some stocks before stored ones (tools.app_merge.histories): each one's first bar after
them gets its preclose derived again when it was derived or empty, now that the bar before it is known. The other stocks'
bars on the days stay as they are."""

from __future__ import annotations

import datetime as dt
import math
import re
from collections.abc import Collection

import polars as pl

from wequant.data.merge.assemble import BJ, STATE, bars_after, read_years
from wequant.data.merge.audit import check_adjustment
from wequant.data.merge.detect import close_flags
from wequant.data.merge.plan import EMPTY, MergePlan
from wequant.data.schema import DATA_ISSUES
from wequant.data.sources.baostock import from_baostock
from wequant.data.store import Store

KEY = ["code", "date"]
CODE_TEXT = re.compile(r"s[hz][.][0-9]{6}")
DATE_TEXT = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")
SOURCES = {"code": pl.String, "date": pl.Date, "preclose_source": pl.Int8}
FROM_CLOSE, FROM_FACTOR, FACTOR_MISSING = 1, 2, 3


def derive(
    plan: MergePlan,
    store: Store,
    daily_factors: dict[dt.date, list[dict]],
    source: str,
    stocks: Collection[str] | None = None,
) -> pl.DataFrame:
    """Fill the plan's merged bars without a preclose, those of a merge of histories the stocks' alone and with the first
    bar after them; recompute its STATE rows; (code, date, preclose_source) of each bar filled."""
    manifest = store.manifest() or EMPTY  # EMPTY: a first build
    parts = plan.replace_parts["bars"]
    years = set(parts["date"].dt.year().unique().to_list())
    adj = plan.replace.get("adj_factor", store.read_table("adj_factor", manifest=manifest)).filter(~BJ)
    empty = parts.filter(pl.col("date").is_in(plan.days) & pl.col("preclose").is_null())
    codes = set(empty["code"] if stocks is None else stocks)
    bars = bars_after(store, manifest, parts, years).filter(pl.col("code").is_in(codes))
    events = {code: list(zip(g["ex_date"], g["factor"])) for (code,), g in adj.sort("ex_date").group_by("code")}
    listed = _listed(daily_factors)
    filled, prev, days = [], None, set(plan.days)
    for bar in bars.iter_rows(named=True):
        before = prev if prev is not None and prev["code"] == bar["code"] else None
        code, merged = bar["code"], bar["date"] in days
        after = stocks is not None and before is not None and before["date"] in days and not merged
        if (merged and bar["preclose"] is None) or (after and (bar["preclose"] is None or bar["preclose_derived"])):
            filled.append(_filled(bar, before, events.get(code, []), listed.get(code, [])))
        prev = bar
    found = pl.DataFrame(filled, schema={**SOURCES, "preclose": parts.schema["preclose"]}, orient="row")
    if other := set(found["date"].dt.year()) - years:  # a renewed bar in a year the merge does not touch
        parts, years = pl.concat([parts, read_years(store, manifest, "bars", other)]), years | other
    plan.replace_parts["bars"] = _put(parts, found)
    _recheck(plan, store, manifest, years, adj, source)
    return found.filter(pl.col("preclose").is_not_null()).select(list(SOURCES))


def half_up_fen(li: float) -> int:
    """A price in 厘 rounded half-up to the fen, in 厘 (merge::preclose::half_up_fen)."""
    return math.floor(li / 10 + 0.5) * 10


def _filled(bar: dict, before: dict | None, events: list, listed: list[dt.date]) -> tuple:
    """(code, date, preclose_source, preclose) of a bar without a preclose; preclose None without a bar before it."""
    if before is None:
        return bar["code"], bar["date"], -1, None
    start, end, close = before["date"], bar["date"], before["close"]
    if any(start < ex_date <= end for ex_date, _ in events):
        step = _in_force(events, end) / _in_force(events, start)
        return bar["code"], end, FROM_FACTOR, half_up_fen(close / step)
    found = FACTOR_MISSING if any(start < day <= end for day in listed) else FROM_CLOSE
    return bar["code"], end, found, close


def _in_force(events: list, day: dt.date) -> float:
    """The factor of the code's last event on or before day; 1.0 before its first."""
    factors = [factor for ex_date, factor in events if ex_date <= day]
    return factors[-1] if factors else 1.0


def _listed(daily_factors: dict[dt.date, list[dict]]) -> dict[str, list[dt.date]]:
    """{code: ex_dates} the daily factor tables list; rows with a malformed code or date left out."""
    listed = {}
    for row in (r for rows in daily_factors.values() for r in rows):
        day = _day(row["dividOperateDate"])
        if CODE_TEXT.fullmatch(row["code"]) and day is not None:
            listed.setdefault(from_baostock(row["code"]), []).append(day)
    return listed


def _day(text: str) -> dt.date | None:
    if not DATE_TEXT.fullmatch(text):
        return None
    try:
        return dt.date.fromisoformat(text)
    except ValueError:
        return None


def _put(parts: pl.DataFrame, found: pl.DataFrame) -> pl.DataFrame:
    """parts with the found bars' preclose and preclose_derived set, in parts' order."""
    joined = parts.join(found.select(*KEY, new="preclose", hit=pl.lit(True)), on=KEY, how="left", maintain_order="left")
    hit = pl.col("hit").fill_null(False)
    return joined.with_columns(
        preclose=pl.when(hit).then("new").otherwise("preclose"),
        preclose_derived=hit | pl.col("preclose_derived"),
    ).select(parts.columns)


def _recheck(plan: MergePlan, store: Store, manifest: dict, years: set[int], adj: pl.DataFrame, source: str) -> None:
    """The plan's STATE rows recomputed with every bar without a source preclose left out of the checks."""
    after = bars_after(store, manifest, plan.replace_parts["bars"], years)
    after = after.with_columns(preclose_derived=pl.col("preclose_derived") | pl.col("preclose").is_null())
    flagged, checked = check_adjustment(after, adj, source)
    flagged = pl.concat([flagged, close_flags(checked, after, source)])
    table = plan.replace["data_issues"].filter(~pl.col("kind").is_in(STATE))
    plan.replace["data_issues"] = pl.concat([table, flagged]).sort(list(DATA_ISSUES.key))
