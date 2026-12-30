//! Simulated holdings (wequant/service/holdings.py): what a strategy would hold on a screen's day, had it been traded
//! since some day before. WeQuant knows of no real holdings, so the page says these are simulated.

use std::path::Path;

use wq_core::backtest::Backtest;
use wq_core::backtest::book::{Check, Held};
use wq_core::backtest::engine::Outcome;
use wq_core::expr::Value;
use wq_core::strategy::{Choice, SELL_ALL, Strategy, Way, decision_rows};
use wq_store::Store;
use wq_store::date::iso;

use super::anomalies::choice;
use super::backtest::{Play, located_at};
use super::data::day_of;
use super::known_days::{self, published};
use super::panel::finite;
use super::schedule;
use super::screen::Names;
use super::strategies::refused;
use crate::json::{JsonValue, form_of};
use crate::models::{HoldingAction, HoldingRow, Holdings, Keep, RuleCheck, ScheduledDay, SimulateSpec};
use crate::operations::Answer;
use crate::types::Loc;

/// Trading days a simulation starts before the screen's day by default, or earlier, on a rebalance day: a backtest
/// counts them from its start, which must not move with the screen's day.
const YEAR: usize = 242;

/// A strategy's backtest played to a day's close.
pub struct Simulation {
    pub start: i32,
    pub end: i32,
    /// The stocks by column.
    codes: Vec<String>,
    pub outcome: Outcome,
    /// The rebalance days from its last day on, two at most.
    rebalances: Vec<ScheduledDay>,
}

impl Simulation {
    /// Plays the strategy on its data to day; at is the request's field that gives the strategy.
    pub fn of(
        (home, store): (&Path, &Store),
        (strategy, data): (&Strategy, Value),
        day: i32,
        spec: &SimulateSpec,
        (at, way): (&str, Way),
    ) -> Answer<Simulation> {
        let calendar = store.calendar();
        let start = match &spec.start {
            Some(start) => JsonValue::of(start),
            None => JsonValue::String(iso(a_year_before(strategy, calendar, day))),
        };
        let text = |text: String| Value::Str(text);
        let form = Value::Dict(vec![
            ("strategy".into(), strategy.form()),
            ("start".into(), form_of(&start)),
            ("end".into(), text(iso(day))),
            ("cash".into(), Value::Float(spec.cash)),
            ("execution".into(), form_of(&JsonValue::of(&spec.execution))),
            ("benchmark".into(), Value::Null),
            ("data".into(), data),
        ]);
        let located = |loc: Vec<Loc>| placed(loc, at);
        let backtest = Backtest::from_form(&form).map_err(|error| located_at(refused(error, &[]), &located))?;
        let play = Play {
            home,
            store,
            backtest: &backtest,
            at: &located,
        };
        Simulation::played(&play, way)
    }

    /// Plays a backtest to its end.
    pub fn played(play: &Play, way: Way) -> Answer<Simulation> {
        let published = published(play.home)?;
        play.with(way, |ready| {
            let days = ready.ground.days.dates();
            let (start, end) = (days[0], days[days.len() - 1]);
            let known = known_days::from(start, play.store, published.as_ref());
            Ok(Simulation {
                start,
                end,
                codes: ready.ground.days.codes().to_vec(),
                outcome: ready.play(&mut |_| (way.go_on)(1.0))?,
                rebalances: schedule::next(&play.backtest.strategy, known, end, 2),
            })
        })
    }

    /// The holdings at the day's close, and what the rules make of each, and the day's choice if it is a rebalance day:
    /// that leaves one without a bar alone.
    pub fn told(&self, strategy: &Strategy, names: &Names, choice: &Choice) -> Holdings {
        let equity = self.outcome.ledger.daily.last().expect("the base day").equity;
        let (last, rebalance_day) = (day_of(self.end), self.rebalance_day());
        let row = |held: Held| {
            let leaves = rebalance_day && !choice.target[held.col] && held.close.is_some();
            let code = &self.codes[held.col];
            HoldingRow {
                name: names.get(code).cloned().flatten(),
                code: code.clone(),
                shares: held.shares,
                weight: held.value / equity,
                cost: held.cost,
                close: held.close,
                change: held.change,
                hold_days: held.days as i64,
                peak_close: held.peak,
                action: match held.rule.is_some() || leaves {
                    true => HoldingAction::Sell,
                    false => HoldingAction::Keep,
                },
                cause: match &held.rule {
                    Some(rule) => Some(rule.to_string()),
                    None => leaves.then(|| "rebalance".to_string()),
                },
                rules: self.rules(strategy, code),
            }
        };
        let (start, end) = (iso(self.start), iso(self.end));
        Holdings {
            simulated_from: day_of(self.start),
            note: format!("模拟持仓：从 {start} 起按这个策略回测到 {end} 得到的持仓，不是你的实际持仓"),
            rebalance_day,
            next_rebalance: self.rebalances.iter().find(|day| day.date != last).cloned(),
            rows: self.outcome.holdings().into_iter().map(row).collect(),
        }
    }

    /// Its last day is a rebalance day.
    pub fn rebalance_day(&self) -> bool {
        let last = day_of(self.end);
        self.rebalances.first().is_some_and(|day| day.date == last)
    }

    /// The market condition has marked holdings to be sold the day after.
    pub fn leaves(&self) -> bool {
        let last = self.outcome.market.as_ref().and_then(|days| days.last());
        last.is_some_and(|day| day.action.as_deref() == Some(SELL_ALL))
    }

    /// Each set sell rule's state on the holding of a stock; none for one not held.
    pub fn rules(&self, strategy: &Strategy, code: &str) -> Vec<RuleCheck> {
        let check = |check: Check| RuleCheck {
            rule: choice(check.rule).expect("a sell rule"),
            triggered: check.triggered,
            value: check.value.and_then(finite),
            threshold: check.threshold,
            blocked_by: check.kept.then_some(Keep::Keep),
        };
        let col = self.codes.binary_search_by(|other| other.as_str().cmp(code));
        let checks = col.map(|col| self.outcome.checks(strategy, col));
        checks.into_iter().flatten().map(check).collect()
    }
}

/// The last rebalance day a year or more before day, of the days its schedule counts; else the first of these.
fn a_year_before(strategy: &Strategy, calendar: &[i32], day: i32) -> i32 {
    let first = strategy
        .anchor
        .map_or(0, |anchor| calendar.partition_point(|&day| day < anchor.0));
    let days = &calendar[first..];
    let latest = days.partition_point(|&before| before < day).saturating_sub(YEAR);
    let rows = decision_rows(days, 0, latest + 1, strategy.period, &strategy.every);
    days[*rows.last().expect("the first day is one")]
}

/// Where a request has what is at loc in the simulation's backtest: its own fields under simulate, the end being the
/// screen's day; the rest in the strategy, which is at.
fn placed(loc: Vec<Loc>, at: &str) -> Vec<Loc> {
    let is = |field: &str| loc.first() == Some(&field.into());
    match loc.first() {
        None => loc,
        Some(_) if is("end") => vec!["simulate".into(), "start".into()],
        Some(_) if ["start", "cash", "execution"].into_iter().any(is) => {
            [Loc::from("simulate")].into_iter().chain(loc).collect()
        }
        Some(_) if is("data") => loc,
        Some(_) => {
            let within = usize::from(is("strategy"));
            [Loc::from(at)]
                .into_iter()
                .chain(loc.into_iter().skip(within))
                .collect()
        }
    }
}
