"""Hints on a valid strategy (S4.9): what it allows but a user hardly means, each a code, where and its numbers."""

from __future__ import annotations

from collections.abc import Iterator
from typing import NamedTuple

from wequant.expr import Expr
from wequant.expr.lookback import lookback, periods
from wequant.strategy.errors import Loc
from wequant.strategy.strategy import Condition, Group, Strategy

TIGHT = 0.02  # a stop or a take profit below this is inside one day's usual move (A shares: about 2% to 3%)
LOOSE = 0.5  # a stop at or above this sells only after the price has halved
PERCENT = 2  # a take profit at or above this reads like a percent written as a number (20 for 20%)
WIDE_BAND = 1  # a band at or above this resizes only past twice the goal: hardly ever
SPEED = {"day": 0, "week": 1, "month": 2}


class Hint(NamedTuple):
    """A hint: its code, the field it is about and the numbers and names of its sentence."""

    code: str
    loc: Loc
    params: dict


def hints(strategy: Strategy) -> list[Hint]:
    """Every hint on strategy, in the form's order."""
    return [*_disabled(strategy), *_slow_formulas(strategy), *_weights(strategy), *_sells(strategy)]


def expressions(strategy: Strategy) -> Iterator[tuple[str, Expr, Loc]]:
    """Each enabled expression a run evaluates with its name and location: conditions, factors, the weight formula and
    the sell formulas."""
    for i, item in enumerate(strategy.filters):
        if item.enabled and isinstance(item, Condition):
            yield item.name, item.expr, ("filters", i, "expr")
        elif item.enabled:
            for k, member in enumerate(item.conditions):
                if member.enabled:
                    yield member.name, member.expr, ("filters", i, "conditions", k, "expr")
    for i, factor in enumerate(strategy.factors):
        if factor.enabled:
            yield factor.name, factor.expr, ("factors", i, "expr")
    if strategy.formula is not None:
        yield "formula", strategy.formula, ("formula",)
    for name in ("sell_when", "keep_when"):
        if (formula := getattr(strategy.sell, name)) is not None and formula.enabled:
            yield formula.name, formula.expr, ("sell", name, "expr")


def reach(strategy: Strategy) -> Iterator[tuple[str, int, Loc]]:
    """Each enabled expression's bars back, days counted (a week's bar as 5, a month's as 23), with its location;
    those that read a stock's whole history are left out."""
    for name, expr, loc in expressions(strategy):
        if (back := lookback(expr)) is not None:
            yield name, back + 1, loc


def _disabled(strategy: Strategy) -> Iterator[Hint]:
    if strategy.filters and not any(f.enabled for f in strategy.filters):
        yield Hint("filters_all_disabled", ("filters",), {"count": len(strategy.filters)})
    for i, item in enumerate(strategy.filters):
        if isinstance(item, Group) and item.enabled and not any(c.enabled for c in item.conditions):
            yield Hint("group_all_disabled", ("filters", i), {"name": item.name})
    if strategy.factors and not any(f.enabled for f in strategy.factors):
        yield Hint("factors_all_disabled", ("factors",), {"count": len(strategy.factors)})


def _slow_formulas(strategy: Strategy) -> Iterator[Hint]:
    """A weekly or monthly condition, factor or weight formula on a faster rebalance: its signal waits for the period's
    end. The sell formulas are left out: the rules are checked every day by design."""
    for name, expr, loc in expressions(strategy):
        if loc[0] == "sell":
            continue
        slowest = max(periods(expr), key=SPEED.get, default="day")
        if SPEED[slowest] > SPEED[strategy.period]:
            yield Hint(
                "period_slower_than_rebalance", loc, {"name": name, "period": slowest, "rebalance": strategy.period}
            )


def _weights(strategy: Strategy) -> Iterator[Hint]:
    top_n, cap = strategy.top_n, strategy.max_weight
    if top_n is not None and cap is not None and cap * top_n < 1 - 1e-9:
        invested = cap * top_n
        params = {"max_weight": cap, "top_n": top_n, "invested": invested, "cash": 1 - invested}
        yield Hint("weight_cap_cash", ("max_weight",), params)
    if strategy.band is not None and strategy.band >= WIDE_BAND:
        yield Hint("band_large", ("band",), {"value": _plain(strategy.band), "fixed": round(strategy.band / 100, 6)})


def _sells(strategy: Strategy) -> Iterator[Hint]:
    sell = strategy.sell
    for name in ("stop_loss", "trailing_stop"):
        value = getattr(sell, name)
        if value is not None and value < TIGHT:
            yield Hint("stop_tight", ("sell", name), {"rule": name, "value": value})
        elif value is not None and value >= LOOSE:
            yield Hint("stop_loose", ("sell", name), {"rule": name, "value": value})
    if (gain := sell.take_profit) is not None and gain < TIGHT:
        yield Hint("take_profit_tight", ("sell", "take_profit"), {"value": gain})
    elif gain is not None and gain >= PERCENT:
        yield Hint(
            "take_profit_as_percent", ("sell", "take_profit"), {"value": _plain(gain), "fixed": round(gain / 100, 6)}
        )
    if sell.min_hold_days is not None and sell.max_hold_days is not None and sell.min_hold_days >= sell.max_hold_days:
        yield Hint(
            "min_hold_not_below_max", ("sell", "min_hold_days"), {"min": sell.min_hold_days, "max": sell.max_hold_days}
        )
    keep = sell.keep_when is not None and sell.keep_when.enabled
    selling = sell.sell_when is not None and sell.sell_when.enabled
    if keep and sell.mode == "rules" and not selling and not sell.keep_over_stops:
        yield Hint("keep_blocks_nothing", ("sell", "keep_when"), {"name": sell.keep_when.name})
    if sell.keep_over_stops and not keep:
        yield Hint("keep_over_stops_alone", ("sell", "keep_over_stops"), {})


def _plain(x: float) -> float | int:
    """x as written: 20 rather than 20.0, for a sentence that quotes it."""
    return int(x) if float(x).is_integer() else x
