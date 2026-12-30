//! A strategy's decision on one day, as screen and explain read it: a backtest's own, with no holdings or simulated
//! ones.

mod formula_lines;
mod period_values;

use std::path::Path;
use std::sync::LazyLock;

use indexmap::IndexMap;
use wq_core::backtest::anomalies::{data_anomaly, screened, signal_uses};
use wq_core::backtest::{Backtest, DataOptions};
use wq_core::expr::{Ask, Cache, EvalError, GoOn, Value};
use wq_core::panel::{Load, Panel, PanelError};
use wq_core::record::Use;
use wq_core::strategy::{
    Choice, Pick, Section, SelectError, SpecErrors, Strategy, Verdict, Way, choose, decision_warnings, picks, select,
};
use wq_store::Store;
use wq_store::date::iso;

use self::formula_lines::Asked as AskedLines;
pub use self::formula_lines::Line;
pub use self::period_values::{period_values, stock_period_values};
use super::anomalies::Axes;
use super::data::{day_of, epoch_days, not_found, reading};
use super::holdings::Simulation;
use super::known_days::{following, published};
use super::market;
use super::scopes::beyond_data;
use super::strategies::{refused, resolve, spec_details};
use crate::error::usage;
use crate::jobs::interrupted;
use crate::json::{JsonValue, form_of};
use crate::library::{Library, warning};
use crate::models::{DataSpec, DaySource, MarketReading, SimulateSpec, StrategyRequest, Warning};
use crate::operations::Answer;
use crate::types::{Date, Param};

/// The values kept between screens, so that a strategy changed in one place is not computed again as a whole.
static KEPT: LazyLock<Cache> = LazyLock::new(|| Cache::new(256 << 20));

const LIST_DAYS_NOTE: &str = "这只股票不知道上市日期或在数据的日历之前上市，上市天数按下限估算";

/// What screen and explain are asked about: a strategy, and how it reads anomalous data.
pub struct Asked {
    pub strategy: Strategy,
    /// The request's field that gives it.
    at: &'static str,
    /// Of reading a saved one.
    warnings: Vec<Warning>,
    pub data: DataOptions,
    /// The holdings to choose with; None: none, as on a backtest's first day.
    pub simulate: Option<SimulateSpec>,
}

impl Asked {
    pub fn of(request: &StrategyRequest, data: &DataSpec, library: &Library) -> Answer<Asked> {
        let (strategy, warnings) = resolve(request, library)?;
        let data = DataOptions::from_form(&form_of(&JsonValue::of(data)));
        Ok(Asked {
            strategy,
            at: if request.strategy.is_some() {
                "strategy"
            } else {
                "saved"
            },
            warnings,
            data: data.map_err(|error| refused(error, &["data"]))?,
            simulate: None,
        })
    }

    /// What a run was asked.
    pub fn of_run(run: &Backtest) -> Asked {
        Asked {
            strategy: run.strategy.clone(),
            at: "run",
            warnings: Vec::new(),
            data: run.data.clone(),
            simulate: None,
        }
    }

    /// The day asked for, else the version's last; NOT_FOUND for no trading day, or one before the strategy's anchor.
    fn day(&self, store: &Store, day: Option<Date>) -> Answer<i32> {
        let calendar = store.calendar();
        let missing = |message, at: &[&str]| {
            let at = at.iter().map(|&field| field.into()).collect();
            Err(not_found("not_a_trading_day", message, at))
        };
        let last = *calendar.last().expect("a version has a trading day");
        let asked = day.map_or(last, epoch_days);
        if calendar.binary_search(&asked).is_err() {
            return missing(format!("the data has no trading day {}", iso(asked)), &["date"]);
        }
        match self.strategy.anchor {
            Some(anchor) if anchor.0 > asked => {
                let message = format!(
                    "{} is before {}, which the strategy counts from",
                    iso(asked),
                    anchor.iso()
                );
                match day {
                    Some(_) => missing(message, &["date"]),
                    None => missing(message, &[self.at, "anchor"]),
                }
            }
            _ => Ok(asked),
        }
    }
}

/// What the strategy decides on a day of the data.
pub struct Decision<'s> {
    pub store: &'s Store,
    pub strategy: &'s Strategy,
    /// Every stock, from the strategy's first day to the day.
    pub panel: Panel<'s>,
    /// The day alone.
    pub today: Panel<'s>,
    pub day: i32,
    pub section: Section,
    pub choice: Choice,
    /// What its market condition said at the day's close; None without one.
    verdict: Option<Verdict>,
    /// The holdings it chose with, when asked for.
    pub held: Option<&'s Simulation>,
    /// The anomalous data its scored stocks' signals read.
    pub uses: Vec<Use>,
    /// Each formula condition's lines, by its name.
    pub lines: IndexMap<String, Vec<Line>>,
    /// The day the data's last week or month is told by, when a holiday may move it.
    estimated: Option<i32>,
}

/// To compute with what is kept, as long as go_on says so.
pub fn way(go_on: GoOn) -> Way {
    Way {
        cache: Some(&KEPT),
        go_on,
    }
}

/// answer of the strategy's decision on day, the version's last for None.
pub fn on_day<T>(
    home: &Path,
    store: &Store,
    asked: &Asked,
    day: Option<Date>,
    way: Way,
    answer: impl Fn(&Decision) -> Result<T, SelectError>,
) -> Answer<T> {
    let day = asked.day(store, day)?;
    let held = asked.simulate.as_ref().map(|spec| {
        let played = (&asked.strategy, asked.data.form());
        Simulation::of((home, store), played, day, spec, (asked.at, way))
    });
    let held = held.transpose()?;
    let after = match store.calendar().last() {
        Some(&last) if last == day && !period_values::read_by(&asked.strategy).is_empty() => {
            Some(following(last, published(home)?.as_ref()))
        }
        _ => None,
    };
    let load = Load {
        start: asked.strategy.anchor.map(|anchor| anchor.0),
        end: Some(day),
        codes: None,
        exclude: asked.data.excluded(),
        after: after.map(|(day, _)| day),
    };
    let estimated = after
        .filter(|(_, source)| *source == DaySource::Estimated)
        .map(|(day, _)| day);
    let read = |store: &Store| {
        let decided = Panel::load(store, load).map_err(SelectError::from);
        let decided =
            decided.and_then(|panel| Decision::of(&asked.strategy, (store, panel), held.as_ref(), estimated, way));
        match decided.and_then(|decision| answer(&decision)) {
            Err(SelectError::Eval(EvalError::Panel(PanelError::Store(error)))) => Err(error),
            Err(SelectError::Eval(EvalError::Panel(PanelError::Invalid(what)))) => Err(wq_store::Error::Invalid(what)),
            done => Ok(done),
        }
    };
    reading(home, store, read)?.map_err(|error| match error {
        SelectError::Eval(EvalError::Stopped) => interrupted(),
        SelectError::Spec(error) => usage(spec_details(&SpecErrors::from(error), &[asked.at]), true),
        error => unreachable!("a checked strategy on every stock of a day the data has: {error}"),
    })
}

impl<'s> Decision<'s> {
    fn of(
        strategy: &'s Strategy,
        (store, panel): (&'s Store, Panel<'s>),
        held: Option<&'s Simulation>,
        estimated: Option<i32>,
        way: Way,
    ) -> Result<Decision<'s>, SelectError> {
        let row = panel.dates().len() - 1;
        let lines = AskedLines::of(strategy)?;
        let rows = [row];
        let more: Vec<Ask> = lines.asks(&rows);
        let (section, values) = select(strategy, &panel, &rows, true, &more, way)?;
        let verdicts = strategy.market().map(|market| market.verdicts(&panel)).transpose()?;
        let verdict = verdicts.and_then(|verdicts| verdicts.last().copied());
        let choice = match held {
            Some(held) => held.outcome.choose(strategy, &section, 0),
            None => {
                let choice = choose(strategy, &section, 0, &vec![false; panel.codes().len()]);
                match verdict.is_none_or(|verdict| verdict == Verdict::Met) {
                    true => choice,
                    false => choice.without_buys(),
                }
            }
        };
        let decided = screened(&section, std::slice::from_ref(&choice));
        Ok(Decision {
            uses: signal_uses(strategy, &panel, &decided)?,
            today: panel.days(row..row + 1)?,
            day: panel.dates()[row],
            lines: lines.with(values),
            strategy,
            store,
            panel,
            section,
            choice,
            verdict,
            held,
            estimated,
        })
    }

    /// The day's targets and backups.
    pub fn picks(&self) -> Vec<Pick> {
        picks(&self.section, std::slice::from_ref(&self.choice))
    }

    /// What its market condition said at the day's close, and does: with holdings only on a rebalance day of theirs, or
    /// as it sells them.
    pub fn market(&self) -> Option<MarketReading> {
        let (market, verdict) = self.strategy.market().zip(self.verdict)?;
        let rebalances = self.held.is_none_or(Simulation::rebalance_day);
        let marked = self.held.is_some_and(Simulation::leaves);
        Some(market::reading(
            market,
            verdict,
            market::action(verdict, rebalances, marked),
        ))
    }

    pub fn axes(&self) -> Axes<'_> {
        Axes {
            dates: self.panel.dates(),
            codes: self.panel.codes(),
        }
    }

    /// The trading day after, None on the data's last.
    pub fn next_day(&self) -> Option<Date> {
        let calendar = self.store.calendar();
        let next = calendar.partition_point(|&day| day <= self.day);
        calendar.get(next).copied().map(day_of)
    }

    /// What the decision relied on that the data do not vouch for, after what was said of the strategy asked.
    pub fn warnings(&self, asked: &Asked) -> Result<Vec<Warning>, SelectError> {
        let section = self.section.clone().from_row(self.section.rows[0]);
        let choices = std::slice::from_ref(&self.choice);
        let mut found = asked.warnings.clone();
        let decided = decision_warnings(self.strategy, &self.today, &section, choices)?;
        let market = self.strategy.market().zip(self.verdict);
        found.extend(market.and_then(|(market, verdict)| market::unknown(market, verdict, day_of(self.day))));
        let used = data_anomaly(&self.uses, self.panel.excluded(), self.panel.dates());
        found.extend(decided.into_iter().chain(used).map(said));
        found.extend(beyond_data(self.strategy, self.store, Some(self.day)));
        if let Some(next) = self.estimated {
            found.extend(period_values::left_open(self.strategy, &self.panel, next));
        }
        Ok(found)
    }

    /// The page's sentence for a pool item on a stock: its list days counted by a lower bound, or the day of its
    /// delisting period.
    pub fn pool_note(&self, item: &str, col: usize) -> Result<Option<String>, PanelError> {
        Ok(match item {
            "min_list_days" => self.today.list_days_bound()[col].then(|| LIST_DAYS_NOTE.to_string()),
            "exclude_delisting" => self
                .delisting_day(col)?
                .map(|day| format!("处于退市整理期（第 {day} 天）")),
            _ => None,
        })
    }

    /// "k/N" on the k-th of the N days of the stock's delisting period.
    pub fn delisting_day(&self, col: usize) -> Result<Option<String>, PanelError> {
        let day = self.today.delisting()?.get(0, col);
        Ok((day > 0).then(|| format!("{day}/{}", self.today.delisting_days()[col])))
    }
}

/// A warning of the core as an answer has it.
pub fn said(found: wq_core::warning::Warning) -> Warning {
    let param = |value: &Value| match value {
        Value::Int(n) => Some(Param::Int(*n)),
        Value::Float(x) => Some(Param::Float(*x)),
        Value::Str(text) => Some(Param::Str(text.clone())),
        _ => None,
    };
    Warning {
        code: found.code.into(),
        text: found.text,
        params: found
            .params
            .into_iter()
            .map(|(name, value)| (name, param(&value)))
            .collect(),
    }
}

/// screen_without_holdings: a strategy that sells by its rules alone, screened without holdings.
pub fn without_holdings(strategy: &Strategy) -> Option<Warning> {
    let text =
        "the strategy sells by its rules alone, which need its holdings; this screen holds nothing (give simulate)";
    (strategy.sell.mode == "rules").then(|| warning("screen_without_holdings", text.into(), []))
}

/// A verdict as an answer has it: None without a value.
pub fn verdict(verdict: i8) -> Option<bool> {
    (verdict >= 0).then_some(verdict == 1)
}
