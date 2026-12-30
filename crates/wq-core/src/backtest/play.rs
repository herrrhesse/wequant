//! A backtest on a version of the data, from its settings to all its record keeps: the panel its signals read, what
//! its strategy says of each decision day, the engine's play of the run's days, and what it relied on.

pub mod several;

use std::fmt;
use std::sync::Arc;

use wq_rules::RULES_TOML;
use wq_store::date::iso;
use wq_store::{Digest, Store, code_bytes, record_format, sha256_hex};

use crate::account::{AccountError, Ledger, Market};
use crate::analytics::{BadRecords, Metrics};
use crate::backtest::Backtest;
use crate::backtest::anomalies::{account_uses, acted, data_anomaly, signal_uses};
use crate::backtest::engine::{self, Inputs, Outcome, Progress, RunError};
use crate::backtest::result::{Finished, finish};
use crate::backtest::versions;
use crate::backtest::warnings::account_warnings;
use crate::expr::{Ask, Cells, EvalError, Expr, Value, evaluate_market, periods};
use crate::panel::{Load, Panel};
use crate::record::{Frames, Use};
use crate::strategy::compile::{pool_expr, wrap};
use crate::strategy::errors::SpecError;
use crate::strategy::form::{Date, identity};
use crate::strategy::{
    Choice, Condition, MarketCondition, Plan, Section, SelectError, Strategy, Verdict, Way, decision_rows,
    decision_warnings, market_warnings,
};
use crate::warning::Warning;

/// The order a run's warnings come in (wequant/backtest/messages.py, TEXTS, and the App's of the market and the
/// turnover rate).
const WARNINGS: [&str; 16] = [
    "market_no_bar",
    "market_too_few_bars",
    "market_no_value",
    "market_never_met",
    "st_unknown",
    "turnover_unknown",
    "st_band_fills",
    "stale_holdings",
    "no_picks",
    "delisting_unknown",
    "index_uncovered",
    "list_days_approximate",
    "max_weight_cash",
    "delisted_holdings",
    "delisting_approximate",
    "data_anomaly",
];

/// The data a backtest is played on.
pub struct Ground<'a> {
    /// Every stock, from the day the strategy counts from to the run's last.
    pub panel: Panel<'a>,
    /// The panel's row of the base day.
    base: usize,
    /// The run's days alone, the base day first.
    pub days: Panel<'a>,
    benchmark: Option<Vec<f64>>,
}

/// A backtest with everything the engine plays it from.
pub struct Ready<'a> {
    pub backtest: &'a Backtest,
    pub ground: Ground<'a>,
    /// Its rows are those of the ground's days.
    section: Section,
    formulas: Formulas,
    verdicts: Verdicts,
}

/// What the market condition says at each close of the run; None for a strategy without one.
type Verdicts = Option<Vec<Verdict>>;

/// The enabled sell and keep formulas on every day of the run.
type Formulas = [Option<Arc<Cells>>; 2];

/// A finished backtest: what its record keeps beside how it was made.
pub struct Whole {
    pub frames: Frames,
    pub metrics: Metrics,
    /// In the order of WARNINGS.
    pub warnings: Vec<Warning>,
    pub looked_at: LookedAt,
}

/// Every stock each decision day looked at, of which the frames keep the held and the chosen ones: how many, and the
/// sha256 of what was found of them (docs/app-format.md, run.json's detail).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookedAt {
    pub rows: u64,
    pub sha256: String,
}

/// Why a backtest has no result.
#[derive(Debug)]
pub enum NotPlayed {
    Cancelled,
    /// The backtest does not fit the data, or these do not read.
    Select(SelectError),
    Account(AccountError),
    Records(BadRecords),
}

impl fmt::Display for NotPlayed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotPlayed::Cancelled => RunError::Cancelled.fmt(f),
            NotPlayed::Select(error) => error.fmt(f),
            NotPlayed::Account(error) => error.fmt(f),
            NotPlayed::Records(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for NotPlayed {}

impl<E: Into<SelectError>> From<E> for NotPlayed {
    fn from(error: E) -> NotPlayed {
        match error.into() {
            SelectError::Eval(EvalError::Stopped) => NotPlayed::Cancelled,
            error => NotPlayed::Select(error),
        }
    }
}

impl From<RunError> for NotPlayed {
    fn from(error: RunError) -> NotPlayed {
        match error {
            RunError::Cancelled => NotPlayed::Cancelled,
            RunError::Account(error) => NotPlayed::Account(error),
        }
    }
}

impl From<BadRecords> for NotPlayed {
    fn from(error: BadRecords) -> NotPlayed {
        NotPlayed::Records(error)
    }
}

impl<'a> Ground<'a> {
    /// What backtest is played on; after is the trading day after the data's last, for one that runs to it.
    pub fn of(backtest: &Backtest, store: &'a Store, after: Option<i32>) -> Result<Ground<'a>, NotPlayed> {
        let load = Load {
            start: backtest.strategy.anchor.map(|anchor| anchor.0),
            end: backtest.end.map(|end| end.0),
            codes: None,
            exclude: backtest.data.excluded(),
            after,
        };
        let panel = Panel::load(store, load)?;
        let (base, last) = span(backtest, panel.dates())?;
        Ok(Ground {
            benchmark: benchmark(backtest, &panel, base, last)?,
            days: panel.days(base..last + 1)?,
            panel,
            base,
        })
    }

    /// The panel's rows of the run's days.
    fn rows(&self) -> Vec<usize> {
        (self.base..self.panel.dates().len()).collect() // the panel ends with the run
    }
}

/// What a strategy has evaluated to be played on a ground.
struct Asked<'s> {
    plan: Plan<'s>,
    /// The panel's rows of its decision days.
    decisions: Vec<usize>,
    /// Its enabled sell and keep formulas, within its pool.
    formulas: [Option<Expr>; 2],
    verdicts: Verdicts,
}

impl<'s> Asked<'s> {
    fn of(strategy: &'s Strategy, ground: &Ground) -> Result<Asked<'s>, NotPlayed> {
        let (dates, pool) = (ground.panel.dates(), pool_expr(strategy)?);
        let within = |condition: &Option<Condition>| {
            let set = condition.as_ref().filter(|condition| condition.enabled);
            set.map(|condition| wrap(&condition.expr.expr, &pool)).transpose()
        };
        Ok(Asked {
            plan: Plan::of(strategy, &ground.panel, false)?,
            decisions: decision_rows(dates, ground.base, dates.len() - 1, strategy.period, &strategy.every),
            formulas: [within(&strategy.sell.sell_when)?, within(&strategy.sell.keep_when)?],
            verdicts: strategy.market().map(|market| verdicts(market, ground)).transpose()?,
        })
    }

    /// What its section is made from, then its formulas on the run's days.
    fn asks<'e>(&'e self, days: &'e [usize]) -> Vec<Ask<'e>> {
        let formula = |expr| Ask {
            expr,
            rows: days,
            verdicts: true,
        };
        let mut asks = self.plan.asks(&self.decisions);
        asks.extend(self.formulas.iter().flatten().map(formula));
        asks
    }

    /// Its section from the values of its asks, which leaves those of its formulas.
    fn section(&self, ground: &Ground, found: &mut impl Iterator<Item = Arc<Cells>>) -> Result<Section, NotPlayed> {
        let section = self.plan.section(&ground.panel, &self.decisions, found)?;
        Ok(section.from_row(ground.base))
    }

    fn formulas(&self, found: &mut impl Iterator<Item = Arc<Cells>>) -> Formulas {
        let values = |formula: &Option<Expr>| formula.as_ref().and_then(|_| found.next());
        self.formulas.each_ref().map(values)
    }
}

/// A backtest as the engine takes it, its ground and section perhaps another's too.
struct Playable<'r> {
    backtest: &'r Backtest,
    ground: &'r Ground<'r>,
    market: &'r Market<'r>,
    section: &'r Section,
    formulas: &'r Formulas,
    verdicts: &'r Verdicts,
}

impl Playable<'_> {
    fn inputs(&self) -> Inputs<'_> {
        let [sell, keep] = self
            .formulas
            .each_ref()
            .map(|cells| cells.as_ref().map(|cells| cells.as_verdicts()));
        Inputs {
            backtest: self.backtest,
            market: self.market,
            section: self.section,
            sell,
            keep,
            verdicts: self.verdicts.as_deref(),
        }
    }

    /// The anomalous data the run used, as rows of days: the signals of what it decided read the panel's whole history.
    fn uses(&self, choices: &[Choice], ledger: &Ledger) -> Result<Vec<Use>, NotPlayed> {
        let (ground, strategy) = (self.ground, &self.backtest.strategy);
        let mut decided = acted(self.section, choices);
        for one in &mut decided {
            one.row += ground.base;
        }
        let mut uses = signal_uses(strategy, &ground.panel, &decided)?;
        for found in &mut uses {
            found.row -= ground.base;
        }
        uses.extend(account_uses(&ground.days, ledger)?);
        Ok(uses)
    }

    /// In the order of WARNINGS.
    fn warnings(&self, choices: &[Choice], outcome: &Outcome, uses: &[Use]) -> Result<Vec<Warning>, NotPlayed> {
        let (strategy, days) = (&self.backtest.strategy, &self.ground.days);
        let mut warnings = decision_warnings(strategy, days, self.section, choices)?;
        let (st_known, preclose) = (days.st_known()?, days.read_price("preclose")?);
        if let (Some(market), Some(days)) = (strategy.market(), &outcome.market) {
            warnings.extend(market_warnings(market, days, choices, self.market.dates));
        }
        warnings.extend(account_warnings(self.market, st_known, &preclose, &outcome.ledger));
        warnings.extend(data_anomaly(uses, days.excluded(), days.dates()));
        warnings.sort_by_key(|warning| WARNINGS.iter().position(|code| *code == warning.code));
        Ok(warnings)
    }
}

impl<'a> Ready<'a> {
    /// The backtest on store; after is the trading day after the data's last, for one that runs to it.
    pub fn of(backtest: &'a Backtest, store: &'a Store, after: Option<i32>, way: Way) -> Result<Ready<'a>, NotPlayed> {
        let ground = Ground::of(backtest, store, after)?;
        let (asked, days) = (Asked::of(&backtest.strategy, &ground)?, ground.rows());
        let mut found = evaluate_market(&asked.asks(&days), &ground.panel, way.cache, way.go_on)?.into_iter();
        Ok(Ready {
            section: asked.section(&ground, &mut found)?,
            formulas: asked.formulas(&mut found),
            verdicts: asked.verdicts,
            backtest,
            ground,
        })
    }

    fn playable<'r>(&'r self, market: &'r Market<'r>) -> Playable<'r> {
        Playable {
            backtest: self.backtest,
            ground: &self.ground,
            market,
            section: &self.section,
            formulas: &self.formulas,
            verdicts: &self.verdicts,
        }
    }

    /// Plays it, report hearing how far it is; false stops it.
    pub fn play(&self, report: &mut dyn FnMut(Progress) -> bool) -> Result<Outcome, NotPlayed> {
        let market = Market::of(&self.ground.days)?;
        Ok(engine::run(&self.playable(&market).inputs(), report)?)
    }

    /// Plays it and draws up what its record keeps. What it was played from is let go then: it takes more memory than a
    /// record.
    pub fn whole(self, report: &mut dyn FnMut(Progress) -> bool) -> Result<Whole, NotPlayed> {
        let (days, market) = (&self.ground.days, Market::of(&self.ground.days)?);
        let playable = self.playable(&market);
        let mut outcome = engine::run(&playable.inputs(), report)?;
        let choices = std::mem::take(&mut outcome.choices);
        let drawn_up = || {
            let uses = playable.uses(&choices, &outcome.ledger)?;
            let warnings = playable.warnings(&choices, &outcome, &uses)?;
            let benchmark = self.ground.benchmark.clone();
            let finished = finish(&playable.inputs(), days.codes(), &choices, outcome, benchmark)?;
            Ok::<_, NotPlayed>((uses, warnings, finished))
        };
        // the digest takes as long as all the rest
        let (looked_at, drawn_up) = rayon::join(|| looked_at(&self.section, &choices, days), drawn_up);
        let (uses, warnings, Finished { mut frames, metrics }) = drawn_up?;
        frames.anomalies = uses;
        Ok(Whole {
            frames,
            metrics,
            warnings,
            looked_at,
        })
    }

    /// What decides the results, known before it is played: the digest of it is the run's id (docs/app-format.md,
    /// run.json's inputs). data_key is the version file's sha256.
    pub fn decided_by(&self, data_key: &str) -> Value {
        let text = |text: &str| Value::Str(text.into());
        let dict = |pairs: Vec<(&str, Value)>| {
            Value::Dict(pairs.into_iter().map(|(key, value)| (key.into(), value)).collect())
        };
        let strategy = &self.backtest.strategy;
        let panel = &self.ground.panel;
        let (first, last) = (panel.dates()[0], panel.dates()[panel.dates().len() - 1]);
        let versions = versions::used(strategy)
            .into_iter()
            .map(|(name, version)| (name, Value::Int(version)));
        let format = record_format(strategy.market().map(|_| "market"));
        let mut inputs = vec![
            ("format", Value::Int(i64::from(format))),
            ("engine", text(versions::engine(strategy).0)),
            ("description", identity(&self.backtest.form())),
            ("data_key", text(data_key)),
            ("rules_key", text(&sha256_hex(RULES_TOML.as_bytes()))),
            (
                "panel",
                dict(vec![
                    ("first", text(&iso(first))),
                    ("last", text(&iso(last))),
                    ("codes", text(&sha256_hex(panel.codes().join("\n").as_bytes()))),
                ]),
            ),
            ("versions", dict(versions.collect())),
        ];
        // of the day after the data's last, only the marks and the market's verdict of the last close know
        if let Some(after) = panel.after().filter(|_| self.reads_periods_to_the_end()) {
            inputs.push(("next_open", text(&iso(after))));
        }
        dict(inputs)
    }

    /// Whether a sell or keep formula or the market condition reads weeks or months and the run goes to the data's last
    /// day.
    fn reads_periods_to_the_end(&self) -> bool {
        let strategy = &self.backtest.strategy;
        let set = [&strategy.sell.sell_when, &strategy.sell.keep_when]
            .into_iter()
            .flatten();
        let set = set
            .filter(|condition| condition.enabled)
            .map(|condition| &condition.expr);
        let mut set = set.chain(strategy.market().map(|market| &market.expr));
        self.ground.panel.to_the_end() && set.any(|formula| !periods(&formula.expr).is_empty())
    }
}

/// The base day's row and the last run day's; SpecError for a start before the panel or no run day.
fn span(backtest: &Backtest, dates: &[i32]) -> Result<(usize, usize), SpecError> {
    let (first, last) = (dates[0], dates.len() - 1); // the panel ends with the run
    let day = |day: Option<Date>| day.map_or("None".into(), |day| day.iso());
    if let Some(start) = backtest.start.filter(|start| start.0 < first) {
        let message = format!("{} is before the panel's first day {}", start.iso(), iso(first));
        return Err(SpecError::at("out_of_range", "start", message));
    }
    let base = backtest
        .start
        .map_or(0, |start| dates.partition_point(|&day| day < start.0));
    if base >= last {
        let (start, end) = (day(backtest.start), day(backtest.end));
        let message = format!("no run day: the panel has no trading day after a base day between {start} and {end}");
        return Err(SpecError::at("out_of_range", "end", message));
    }
    Ok((base, last))
}

/// What a market condition says at each close of the run; SpecError when it has a value at none.
fn verdicts(market: &MarketCondition, ground: &Ground) -> Result<Vec<Verdict>, NotPlayed> {
    let verdicts = market.verdicts(&ground.panel)?.split_off(ground.base);
    if verdicts.iter().all(|verdict| verdict.unknown().is_some()) {
        let loc = vec!["market".into(), "expr".into()];
        let message = format!("the condition on {} has no value on any run day", market.index);
        return Err(SelectError::from(SpecError::new("market_unknown", loc, message)).into());
    }
    Ok(verdicts)
}

/// The benchmark's close on each run day; SpecError when it has none.
fn benchmark(backtest: &Backtest, panel: &Panel, base: usize, last: usize) -> Result<Option<Vec<f64>>, NotPlayed> {
    let Some(code) = &backtest.benchmark else {
        return Ok(None);
    };
    let closes = panel.index_close(code)?[base..=last].to_vec();
    if closes.iter().all(|close| close.is_nan()) {
        let message = format!("{code} has no close on any run day");
        return Err(SelectError::from(SpecError::at("no_data", "benchmark", message)).into());
    }
    Ok(Some(closes))
}

/// The digest of every stock of the universe or held, day by day, a row each: day (i32), code (16 bytes), each verdict
/// and whether it is scored (i8, -1 without a value), its rank (i32, -1 for none).
fn looked_at(section: &Section, choices: &[Choice], days: &Panel) -> LookedAt {
    let codes: Vec<_> = days
        .codes()
        .iter()
        .map(|code| code_bytes(code).expect("a code of the data"))
        .collect();
    let universe = &section.steps[0].1;
    let (mut digest, mut rows) = (Digest::default(), 0);
    for (i, choice) in choices.iter().enumerate() {
        let mut found = Vec::new();
        for col in (0..codes.len()).filter(|&col| universe[(i, col)] == 1 || choice.held[col]) {
            found.extend(days.dates()[section.rows[i]].to_le_bytes());
            found.extend(codes[col]);
            found.extend(section.steps.iter().map(|(_, verdict)| verdict[(i, col)] as u8));
            found.push(u8::from(section.scored[(i, col)]));
            let rank = section.rank[(i, col)];
            found.extend(if rank > 0 { rank as i32 } else { -1 }.to_le_bytes());
            rows += 1;
        }
        digest.update(&found);
    }
    LookedAt {
        rows,
        sha256: digest.hex(),
    }
}
