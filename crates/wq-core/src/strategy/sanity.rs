//! Hints on a valid strategy (wequant/strategy/sanity.py, S4.9): what it allows but a user hardly means, each a code,
//! where and its numbers.

use super::errors::Key;
use super::form::Int;
use super::strategy::{Condition, Filter, PERIODS, Strategy};
use super::summary::Number;
use crate::expr::{Expr, lookback, periods};

/// A stop or a take profit below this is inside one day's usual move (A shares: about 2% to 3%).
const TIGHT: f64 = 0.02;
/// A stop at or above this sells only after the price has halved.
const LOOSE: f64 = 0.5;
/// A take profit at or above this reads like a percent written as a number (20 for 20%).
const PERCENT: f64 = 2.0;
/// A band at or above this resizes only past twice the goal: hardly ever.
const WIDE_BAND: f64 = 1.0;

/// A hint: its code, the field it is about and the numbers and names of its sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub code: &'static str,
    pub loc: Vec<Key>,
    pub params: Vec<(&'static str, Number)>,
}

fn hint<const N: usize>(code: &'static str, loc: Vec<Key>, params: [(&'static str, Number); N]) -> Hint {
    let params = params.into();
    Hint { code, loc, params }
}

/// Every hint on strategy, in the form's order.
pub fn hints(strategy: &Strategy) -> Vec<Hint> {
    let mut found = disabled(strategy);
    found.extend(slow_formulas(strategy));
    found.extend(weights(strategy));
    found.extend(sells(strategy));
    found
}

/// An enabled expression a run evaluates, with its name and location.
pub struct Evaluated<'a> {
    pub name: &'a str,
    pub expr: &'a Expr,
    pub loc: Vec<Key>,
}

/// Each enabled expression a run evaluates: conditions, factors, the weight formula and the sell formulas.
pub fn expressions(strategy: &Strategy) -> Vec<Evaluated<'_>> {
    let condition = |item: &'_ Condition, mut loc: Vec<Key>| {
        loc.push("expr".into());
        item.enabled.then_some(loc)
    };
    let mut found = Vec::new();
    let mut add = |name, expr, loc| found.push(Evaluated { name, expr, loc });
    for (i, item) in strategy.filters.iter().enumerate() {
        let at = || vec![Key::from("filters"), i.into()];
        match item {
            Filter::Condition(item) => {
                if let Some(loc) = condition(item, at()) {
                    add(&item.name, &item.expr.expr, loc);
                }
            }
            Filter::Group(group) if group.enabled => {
                for (k, member) in group.conditions.iter().enumerate() {
                    if let Some(loc) = condition(member, [at(), vec!["conditions".into(), k.into()]].concat()) {
                        add(&member.name, &member.expr.expr, loc);
                    }
                }
            }
            Filter::Group(_) => {}
        }
    }
    for (i, factor) in strategy.factors.iter().enumerate().filter(|(_, factor)| factor.enabled) {
        add(
            &factor.name,
            &factor.expr.expr,
            vec!["factors".into(), i.into(), "expr".into()],
        );
    }
    if let Some(formula) = &strategy.formula {
        add("formula", &formula.expr, vec!["formula".into()]);
    }
    for (name, rule) in [
        ("sell_when", &strategy.sell.sell_when),
        ("keep_when", &strategy.sell.keep_when),
    ] {
        if let Some(rule) = rule
            && let Some(loc) = condition(rule, vec!["sell".into(), name.into()])
        {
            add(&rule.name, &rule.expr.expr, loc);
        }
    }
    if let Some(market) = strategy.market() {
        add("大盘条件", &market.expr.expr, vec!["market".into(), "expr".into()]);
    }
    found
}

/// Each enabled expression's bars back, days counted (a week's bar as 5, a month's as 23), with its name and location;
/// those that read a stock's whole history are left out.
pub fn reach(strategy: &Strategy) -> Vec<(&str, u128, Vec<Key>)> {
    let evaluated = expressions(strategy).into_iter();
    evaluated
        .filter_map(|e| Some((e.name, lookback(e.expr)? + 1, e.loc)))
        .collect()
}

fn count(n: usize) -> Number {
    Number::Int(Int::Small(n as i64))
}

fn text(s: &str) -> Number {
    Number::Text(s.to_string())
}

fn disabled(strategy: &Strategy) -> Vec<Hint> {
    let mut found = Vec::new();
    let (filters, factors) = (&strategy.filters, &strategy.factors);
    if !filters.is_empty() && !filters.iter().any(Filter::enabled) {
        found.push(hint(
            "filters_all_disabled",
            vec!["filters".into()],
            [("count", count(filters.len()))],
        ));
    }
    for (i, item) in filters.iter().enumerate() {
        if let Filter::Group(group) = item
            && group.enabled
            && !group.conditions.iter().any(|c| c.enabled)
        {
            let loc = vec!["filters".into(), i.into()];
            found.push(hint("group_all_disabled", loc, [("name", text(&group.name))]));
        }
    }
    if !factors.is_empty() && !factors.iter().any(|f| f.enabled) {
        found.push(hint(
            "factors_all_disabled",
            vec!["factors".into()],
            [("count", count(factors.len()))],
        ));
    }
    found
}

/// A weekly or monthly condition, factor or weight formula on a faster rebalance: its signal waits for the period's
/// end. The sell formulas and the market condition are left out: the rules are checked every day by design, and an
/// index is often looked at over weeks.
fn slow_formulas(strategy: &Strategy) -> Vec<Hint> {
    let slowness = |period: &str| PERIODS.iter().position(|p| *p == period);
    let left_out = |e: &Evaluated<'_>| ["sell", "market"].iter().any(|&part| e.loc[0] == Key::from(part));
    let slow = expressions(strategy)
        .into_iter()
        .filter(|e| !left_out(e))
        .filter_map(|e| {
            let slowest = periods(e.expr).into_iter().max_by_key(|p| slowness(p))?;
            (slowness(slowest) > slowness(strategy.period)).then(|| {
                let params = [
                    ("name", text(e.name)),
                    ("period", text(slowest)),
                    ("rebalance", text(strategy.period)),
                ];
                hint("period_slower_than_rebalance", e.loc, params)
            })
        });
    slow.collect()
}

fn weights(strategy: &Strategy) -> Vec<Hint> {
    let mut found = Vec::new();
    if let (Some(top_n), Some(cap)) = (&strategy.top_n, strategy.max_weight) {
        let invested = cap * top_n.as_f64();
        if invested < 1.0 - 1e-9 {
            let params = [
                ("max_weight", Number::Float(cap)),
                ("top_n", Number::Int(top_n.clone())),
                ("invested", Number::Float(invested)),
                ("cash", Number::Float(1.0 - invested)),
            ];
            found.push(hint("weight_cap_cash", vec!["max_weight".into()], params));
        }
    }
    if let Some(band) = strategy.band.filter(|&band| band >= WIDE_BAND) {
        found.push(hint("band_large", vec!["band".into()], as_percent(band)));
    }
    found
}

fn sells(strategy: &Strategy) -> Vec<Hint> {
    let sell = &strategy.sell;
    let at = |field: &str| vec![Key::from("sell"), field.into()];
    let mut found = Vec::new();
    for (name, value) in [("stop_loss", sell.stop_loss), ("trailing_stop", sell.trailing_stop)] {
        let (code, value) = match value {
            Some(value) if value < TIGHT => ("stop_tight", value),
            Some(value) if value >= LOOSE => ("stop_loose", value),
            _ => continue,
        };
        let params = [("rule", text(name)), ("value", Number::Float(value))];
        found.push(hint(code, at(name), params));
    }
    match sell.take_profit {
        Some(gain) if gain < TIGHT => {
            found.push(hint(
                "take_profit_tight",
                at("take_profit"),
                [("value", Number::Float(gain))],
            ));
        }
        Some(gain) if gain >= PERCENT => {
            found.push(hint("take_profit_as_percent", at("take_profit"), as_percent(gain)));
        }
        _ => {}
    }
    if let (Some(min), Some(max)) = (&sell.min_hold_days, &sell.max_hold_days)
        && min >= max
    {
        let params = [("min", Number::Int(min.clone())), ("max", Number::Int(max.clone()))];
        found.push(hint("min_hold_not_below_max", at("min_hold_days"), params));
    }
    let keep = sell.keep_when.as_ref().filter(|rule| rule.enabled);
    let sell_when = sell.sell_when.as_ref().filter(|rule| rule.enabled);
    if let Some(keep) = keep
        && sell.mode == "rules"
        && sell_when.is_none()
        && !sell.keep_over_stops
    {
        found.push(hint(
            "keep_blocks_nothing",
            at("keep_when"),
            [("name", text(&keep.name))],
        ));
    }
    if sell.keep_over_stops && keep.is_none() {
        found.push(hint("keep_over_stops_alone", at("keep_over_stops"), []));
    }
    found
}

/// A number written as a percent: as written (20 rather than 20.0), and the fraction it was meant as.
fn as_percent(x: f64) -> [(&'static str, Number); 2] {
    let value = if x.fract() == 0.0 {
        Number::Int(Int::of_digits(&format!("{x:.0}")))
    } else {
        Number::Float(x)
    };
    // round(x / 100, 6): the nearest at six places, a tie to even
    let fixed = format!("{:.6}", x / 100.0).parse().expect("a number's text reads");
    [("value", value), ("fixed", Number::Float(fixed))]
}
