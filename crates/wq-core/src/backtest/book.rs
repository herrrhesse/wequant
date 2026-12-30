//! What a run holds as the sell rules see it (S4.2): each holding's cost, days and peak, what the rules say of it at
//! each close, and which stocks wait before they may be bought again.
//!
//! A holding is a stock's run of days held: it begins with its first fill and ends when all of it is sold or cleared.
//! Bought again the day it was sold, it is a new one. Its cost is the average back-adjusted fill price, a purchase
//! while held averaging in and a sale of part of it leaving it; its days count from the first fill's day, that one
//! being 1; its peak is its highest back-adjusted close.

use std::collections::BTreeMap;

use wq_kernels::ndarray::ArrayView1;

use crate::account::{Market, Order};
use crate::expr::vocab::period_of;
use crate::record::{Exit, Name};
use crate::strategy::form::Int;
use crate::strategy::{Choice, Section, Sell, Sourced, Strategy, choose_with_rules};

/// Relative: a close exactly at a price rule's level sets it off (a stock down its limit of 10% with a stop of 10%),
/// whichever way the rounding of back-adjusted prices leans.
const EPSILON: f64 = 1e-9;

/// The holdings at the last closed day's close.
#[derive(Clone, Debug, Default)]
pub struct Book {
    /// The day's row.
    row: usize,
    /// How many stocks the market has.
    stocks: usize,
    /// By column.
    holdings: BTreeMap<usize, Position>,
    /// The row each stock's last holding ended on.
    ended: BTreeMap<usize, usize>,
}

#[derive(Clone, Debug)]
struct Position {
    /// Back-adjusted.
    cost: f64,
    /// Back-adjusted; NaN before the first close.
    peak: f64,
    /// The row of the first fill.
    first: usize,
    /// The first mark to sell it, kept until it is sold.
    mark: Option<Exit>,
    /// The day's raw close, NaN without a bar, and its factor.
    close: f64,
    factor: f64,
    /// What the formulas say of it at the close: 1 true, 0 false, -1 no value; None for one that is not set.
    sell: Option<i8>,
    keep: Option<i8>,
}

/// One set rule on a holding at a close.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// stop_loss, take_profit, trailing_stop, max_hold or sell_formula, which sell; keep_formula or min_hold, which hold
    /// a sale back.
    pub rule: &'static str,
    /// None without a value that day.
    pub triggered: Option<bool>,
    /// The drop, the gain, the days held, or 1 or 0 for a formula.
    pub value: Option<f64>,
    /// The rule's setting; None for a formula.
    pub threshold: Option<f64>,
    /// The keep formula holds this rule back.
    pub kept: bool,
}

/// The market condition, which is about no holding: it has marked one that no rule of its own has.
const MARKET: Check = Check {
    rule: "market",
    triggered: Some(true),
    value: None,
    threshold: None,
    kept: false,
};

/// A holding in the yuan of its day, unadjusted.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub col: usize,
    pub shares: f64,
    pub value: f64,
    /// The average fill price.
    pub cost: f64,
    /// None without a bar that day.
    pub close: Option<f64>,
    /// The close over the cost, less 1.
    pub change: Option<f64>,
    pub days: usize,
    /// The highest close since it was bought.
    pub peak: Option<f64>,
    /// The rule that has marked it to be sold.
    pub rule: Option<Name>,
}

impl Book {
    pub(super) fn new(stocks: usize) -> Book {
        Book {
            stocks,
            ..Book::default()
        }
    }

    // ------------------------------------------------------------ a day

    /// The holdings that the open of row cleared, as shares has none of them left: their columns.
    pub(super) fn opened(&mut self, row: usize, shares: &[f64]) -> Vec<usize> {
        let gone: Vec<usize> = self
            .holdings
            .keys()
            .copied()
            .filter(|&col| shares[col] <= 0.0)
            .collect();
        for &col in &gone {
            self.end(col, row);
        }
        gone
    }

    /// The fills of row, in their order; at_open are the shares held before them.
    pub(super) fn traded(&mut self, row: usize, at_open: &[f64], orders: &[Order], market: &Market<'_>) {
        let mut shares: BTreeMap<usize, f64> = BTreeMap::new();
        for order in orders.iter().filter(|order| order.shares > 0.0) {
            let (col, now) = (order.col, shares.entry(order.col).or_insert(at_open[order.col]));
            if order.side == "sell" {
                let all = order.shares == *now;
                *now -= order.shares;
                if all {
                    self.end(col, row);
                }
                continue;
            }
            let price = order.price.unwrap_or(f64::NAN) * market.factor.get(row, col);
            let position = self.holdings.entry(col).or_insert_with(|| Position::new(row));
            let paid = position.cost * *now + price * order.shares;
            *now += order.shares;
            position.cost = paid / *now;
        }
    }

    fn end(&mut self, col: usize, row: usize) {
        self.holdings.remove(&col);
        self.ended.insert(col, row);
    }

    /// The close of row: the peaks, then the rules on every holding that none has marked yet, and last the market
    /// condition, which marks all the others when they are to leave. The marks standing, new and old, by column; sell and
    /// keep are the formulas' values of the day, by column.
    pub(super) fn closed(
        &mut self,
        row: usize,
        market: &Market<'_>,
        rules: &Sell,
        [sell, keep]: [Option<ArrayView1<'_, i8>>; 2],
        leave: bool,
    ) -> Vec<Exit> {
        self.row = row;
        let mut marks = Vec::new();
        for (&col, position) in &mut self.holdings {
            (position.close, position.factor) = (market.close.get(row, col), market.factor.get(row, col));
            position.peak = position.peak.max(position.close * position.factor); // max leaves a NaN out
            (position.sell, position.keep) = (sell.map(|of| of[col]), keep.map(|of| of[col]));
            if position.mark.is_none() {
                let hit = position.checks(rules, row).into_iter().find(Check::sells);
                let hit = hit.or_else(|| leave.then_some(MARKET));
                position.mark = hit.map(|hit| position.exit(&hit, rules, (row, col), market.dates[row]));
            }
            marks.extend(position.mark.iter().map(|mark| Exit { row, ..mark.clone() }));
        }
        marks
    }

    // ------------------------------------------------------------ what is made of it

    /// The market condition has marked one of the holdings.
    pub(super) fn leaves(&self) -> bool {
        let mut marks = self.holdings.values().filter_map(|position| position.mark.as_ref());
        marks.any(|mark| &*mark.rule == MARKET.rule)
    }

    /// The columns of the holdings a rule has marked: all of each is to be sold the next day.
    pub(super) fn marked(&self) -> impl Iterator<Item = usize> {
        let marked = self.holdings.iter().filter(|(_, position)| position.mark.is_some());
        marked.map(|(&col, _)| col)
    }

    /// Decision row i given these holdings, the section's row being the day of their close. The marked are not chosen,
    /// nor is a stock that cools down; the rules mode keeps every other holding, and the rebalance mode one that the keep
    /// formula or min_hold_days holds.
    pub fn choose(&self, strategy: &Strategy, section: &Section, i: usize) -> Choice {
        let rules = &strategy.sell;
        let none = || vec![false; self.stocks];
        let (mut held, mut forced, mut blocked) = (none(), none(), none());
        for (&col, position) in &self.holdings {
            if position.mark.is_some() {
                blocked[col] = true;
                continue;
            }
            let young = |days: &Int| position.days(self.row) < days.count();
            held[col] = true;
            forced[col] =
                rules.mode == "rules" || position.keep == Some(1) || rules.min_hold_days.as_ref().is_some_and(young);
        }
        let wait = rules.cooldown_days.count();
        for (&col, &row) in self.ended.iter().filter(|_| wait > 0) {
            blocked[col] |= row.saturating_add(wait) > self.row;
        }
        choose_with_rules(strategy, section, i, &held, &forced, &blocked)
    }

    /// Each set rule's state on the holding of col, in the order they are looked at; none for a stock not held.
    pub fn checks(&self, strategy: &Strategy, col: usize) -> Vec<Check> {
        let position = self.holdings.get(&col);
        position.map_or(Vec::new(), |position| position.checks(&strategy.sell, self.row))
    }

    /// The holding of col, of so many shares and worth so much.
    pub(super) fn held(&self, col: usize, shares: f64, value: f64) -> Option<Held> {
        let position = self.holdings.get(&col)?;
        let finite = |value: f64| value.is_finite().then_some(value);
        Some(Held {
            col,
            shares,
            value,
            cost: position.cost / position.factor,
            close: finite(position.close),
            change: finite(position.close * position.factor / position.cost - 1.0),
            days: position.days(self.row),
            peak: finite(position.peak / position.factor),
            rule: position.mark.as_ref().map(|mark| mark.rule.clone()),
        })
    }
}

impl Position {
    fn new(row: usize) -> Position {
        Position {
            cost: 0.0,
            peak: f64::NAN,
            first: row,
            mark: None,
            close: f64::NAN,
            factor: 1.0,
            sell: None,
            keep: None,
        }
    }

    /// Trading days held at the close of row, the first fill's day being 1.
    fn days(&self, row: usize) -> usize {
        row - self.first + 1
    }

    fn checks(&self, rules: &Sell, row: usize) -> Vec<Check> {
        let (close, days) = (self.close * self.factor, self.days(row));
        let keep = self.keep == Some(1);
        let kept = keep && rules.keep_over_stops;
        let at_or_below = |level: f64| close <= level * (1.0 + EPSILON);
        let at_or_above = |level: f64| close >= level * (1.0 - EPSILON);
        let price = |rule, x: Option<f64>, value: f64, triggered: &dyn Fn(f64) -> bool| {
            let value = value.is_finite().then_some(value);
            x.map(|x| Check {
                rule,
                triggered: value.map(|_| triggered(x)),
                value,
                threshold: Some(x),
                kept,
            })
        };
        let held = |rule, limit: &Option<Int>, triggered: &dyn Fn(usize) -> bool, kept| {
            limit.as_ref().map(|limit| Check {
                rule,
                triggered: Some(triggered(limit.count())),
                value: Some(days as f64),
                threshold: Some(limit.as_f64()),
                kept,
            })
        };
        let formula = |rule, verdict: Option<i8>, kept| {
            verdict.map(|verdict| Check {
                rule,
                triggered: (verdict >= 0).then_some(verdict == 1),
                value: (verdict >= 0).then_some(f64::from(verdict)),
                threshold: None,
                kept,
            })
        };
        let checks = [
            price("stop_loss", rules.stop_loss, 1.0 - close / self.cost, &|x| {
                at_or_below(self.cost * (1.0 - x))
            }),
            price("take_profit", rules.take_profit, close / self.cost - 1.0, &|x| {
                at_or_above(self.cost * (1.0 + x))
            }),
            price("trailing_stop", rules.trailing_stop, 1.0 - close / self.peak, &|x| {
                at_or_below(self.peak * (1.0 - x))
            }),
            held("max_hold", &rules.max_hold_days, &|limit| days >= limit, kept),
            formula("sell_formula", self.sell, keep),
            formula("keep_formula", self.keep, false),
            held("min_hold", &rules.min_hold_days, &|least| days < least, false),
        ];
        checks.into_iter().flatten().collect()
    }

    /// The mark of the rule that hit, in the unadjusted yuan of its day.
    fn exit(&self, hit: &Check, rules: &Sell, (row, col): (usize, usize), day: i32) -> Exit {
        let of_days = hit.rule == "max_hold";
        let formula = rules.sell_when.as_ref().filter(|_| hit.rule == "sell_formula");
        Exit {
            row,
            col,
            rule: hit.rule.into(),
            first: day,
            value: hit.value.filter(|_| !of_days && formula.is_none()),
            cost: self.cost / self.factor,
            close: self.close.is_finite().then_some(self.close),
            peak: self.peak / self.factor,
            days: of_days.then(|| self.days(row) as u32),
            limit: hit.threshold.filter(|_| of_days).map(|limit| limit as u32),
            name: formula.map(|formula| formula.name.as_str().into()),
            period: formula.map(|formula| period(&formula.expr).into()),
        }
    }
}

impl Check {
    /// It sells the holding.
    fn sells(&self) -> bool {
        self.triggered == Some(true) && !self.kept && !["keep_formula", "min_hold"].contains(&self.rule)
    }
}

/// What a formula's bars are: its text's period, else the one at the root of its tree, else day.
fn period(formula: &Sourced) -> &'static str {
    let of_tree = || formula.expr.op_name().and_then(period_of);
    formula
        .source
        .as_ref()
        .map(|source| source.period)
        .or_else(of_tree)
        .unwrap_or("day")
}
