"""S4.9: hints on a valid strategy, each the code of something it allows but a user hardly means, at the field it is
about, with the numbers of its sentence."""

from dataclasses import replace

import pytest

from wequant.expr import Field, Op
from wequant.strategy import Condition, Factor, Group, Sell, Strategy
from wequant.strategy.sanity import hints, reach

UP = Field("close") > Field("open")
PLAIN = Strategy(filters=(Condition("up", UP),), factors=(Factor("a", Field("close")),), top_n=5, period="day")


def found(strategy):
    return [(h.code, h.loc, h.params) for h in hints(strategy)]


def test_a_plain_strategy_has_no_hint():
    assert found(PLAIN) == []


def test_every_filter_disabled_filters_nothing():
    strategy = replace(PLAIN, filters=(Condition("up", UP, enabled=False), Condition("down", ~UP, enabled=False)))
    assert found(strategy) == [("filters_all_disabled", ("filters",), {"count": 2})]


def test_a_group_with_every_condition_disabled_does_nothing():
    group = Group("g", (Condition("up", UP, enabled=False),))
    assert found(replace(PLAIN, filters=(group,))) == [("group_all_disabled", ("filters", 0), {"name": "g"})]


def test_every_factor_disabled_ranks_nothing():
    strategy = replace(PLAIN, top_n=None, factors=(Factor("a", Field("close"), enabled=False),))
    assert found(strategy) == [("factors_all_disabled", ("factors",), {"count": 1})]


def test_a_weekly_condition_on_daily_rebalances_changes_only_at_the_week_s_end():
    weekly = Condition("w", Op("WEEK", Field("close")) > 1.0)
    assert found(replace(PLAIN, filters=(weekly,))) == [
        ("period_slower_than_rebalance", ("filters", 0, "expr"), {"name": "w", "period": "week", "rebalance": "day"})
    ]


def test_a_weekly_sell_formula_on_daily_rebalances_is_no_hint():
    """The sell rules are checked at every close by design."""
    weekly = Condition("w", Op("WEEK", Field("close")) > 1.0)
    assert found(replace(PLAIN, sell=Sell(mode="rules", sell_when=weekly))) == []


def test_a_weight_cap_below_one_over_the_targets_keeps_cash():
    hint = found(replace(PLAIN, max_weight=0.1))
    assert hint == [("weight_cap_cash", ("max_weight",), {"max_weight": 0.1, "top_n": 5, "invested": 0.5, "cash": 0.5})]


@pytest.mark.parametrize(
    ("rule", "value", "code"), [("stop_loss", 0.01, "stop_tight"), ("trailing_stop", 0.5, "stop_loose")]
)
def test_a_stop_inside_a_day_s_move_or_past_half_the_price_is_named(rule, value, code):
    strategy = replace(PLAIN, sell=Sell(**{rule: value}))
    assert found(strategy) == [(code, ("sell", rule), {"rule": rule, "value": value})]


def test_a_take_profit_inside_a_day_s_move_is_named():
    assert found(replace(PLAIN, sell=Sell(take_profit=0.01))) == [
        ("take_profit_tight", ("sell", "take_profit"), {"value": 0.01})
    ]


def test_a_take_profit_of_two_or_more_reads_like_a_percent():
    assert found(replace(PLAIN, sell=Sell(take_profit=20.0))) == [
        ("take_profit_as_percent", ("sell", "take_profit"), {"value": 20.0, "fixed": 0.2})
    ]


def test_a_band_of_one_or_more_hardly_ever_resizes():
    assert found(replace(PLAIN, band=5.0)) == [("band_large", ("band",), {"value": 5.0, "fixed": 0.05})]


def test_a_min_hold_not_below_the_max_hold_never_acts():
    assert found(replace(PLAIN, sell=Sell(max_hold_days=5, min_hold_days=5))) == [
        ("min_hold_not_below_max", ("sell", "min_hold_days"), {"min": 5, "max": 5})
    ]


def test_a_keep_formula_selling_by_rules_without_a_sell_formula_blocks_nothing():
    sell = Sell(mode="rules", stop_loss=0.1, keep_when=Condition("k", UP))
    assert found(replace(PLAIN, sell=sell)) == [("keep_blocks_nothing", ("sell", "keep_when"), {"name": "k"})]


def test_keep_over_stops_without_a_keep_formula_does_nothing():
    sell = Sell(stop_loss=0.1, keep_over_stops=True)
    assert found(replace(PLAIN, sell=sell)) == [("keep_over_stops_alone", ("sell", "keep_over_stops"), {})]


def test_each_enabled_expression_reaches_its_bars_back_and_one():
    """MA(close, 20) reads 20 bars: the day and 19 before it."""
    ma = Condition("ma", Field("close") > Op("MA", Field("close"), 20))
    off = Condition("off", Field("close") > Op("MA", Field("close"), 60), enabled=False)
    assert list(reach(replace(PLAIN, filters=(ma, off)))) == [
        ("ma", 20, ("filters", 0, "expr")),
        ("a", 1, ("factors", 0, "expr")),
    ]
