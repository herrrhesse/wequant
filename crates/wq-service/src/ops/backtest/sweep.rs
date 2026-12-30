//! backtest_sweep: a backtest played with several values of one or two of its numbers, to be compared. The data are read
//! once, no run is archived, and each row is what a backtest of its own comes to.

use std::path::Path;

use serde::Deserialize;
use serde::de::value::Error as Mismatch;
use wq_core::analytics::metrics_json;
use wq_core::backtest::Backtest;
use wq_core::backtest::play::several::Brief;
use wq_core::expr::Value;

use super::play::Play;
use super::vary::{put, varies};
use super::{form, located_at, placed};
use crate::Context;
use crate::error::usage;
use crate::json::{JsonValue, Object};
use crate::models::{
    BacktestRequest, ErrorBody, ErrorDetail, ExecutionSpec, StrategyRequest, SweepRequest, SweepResult, SweepRow,
    Varied, Warning,
};
use crate::operations::Answer;
use crate::ops::data::{day_of, open};
use crate::ops::decision::said;
use crate::ops::homes::home;
use crate::ops::runs::opened::period_row;
use crate::ops::runs::trades::stats;
use crate::ops::scopes::beyond_data;
use crate::ops::strategies::{library, model, refused, resolve, spec_of};
use crate::runs::metrics_out;
use crate::types::Loc;

/// How often a sweep plays its backtest at most.
const MOST: usize = 30;

/// Plays the backtest with each of the values, or pairs of them.
pub fn backtest_sweep(request: SweepRequest, context: &Context) -> Answer<SweepResult> {
    let (home, _) = home(context)?;
    let sweep = Sweep::of(&request, &home)?;
    let store = open(&home, request.data_version)?;
    let play = Play {
        home: &home,
        store: &store,
        backtest: &sweep.base,
        at: &|loc| placed(loc, sweep.at),
    };
    let backtests: Vec<Backtest> = sweep.sets.iter().flat_map(|set| set.backtest.clone()).collect();
    let (days, briefs) = play.several(&backtests, sweep.sets.len(), context)?;
    let (start, end) = (days[0], days[days.len() - 1]);
    let mut briefs = briefs.into_iter();
    let row = |set: Set| {
        let backtest = match set.backtest {
            Ok(backtest) => backtest,
            Err(error) => return Ok(without(set.values, None, error)),
        };
        let mut asked = asked(&request, &backtest)?;
        asked.data_version = Some(store.id() as i64);
        let brief = match briefs.next().expect("each backtest is played") {
            Ok(brief) => brief,
            Err(error) => return Ok(without(set.values, Some(asked), error)),
        };
        let mut row = result(set.values, asked, &backtest, brief);
        row.warnings.splice(..0, sweep.warnings.iter().cloned());
        row.warnings
            .extend(beyond_data(&backtest.strategy, &store, Some(start)));
        Ok(row)
    };
    Ok(SweepResult {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        start: day_of(start),
        end: day_of(end),
        run_days: days.len() as i64 - 1,
        rows: sweep.sets.into_iter().map(row).collect::<Answer<_>>()?,
        vary: request.vary,
    })
}

/// That the request can be played, but for what only the data say: told before its job waits.
pub fn check(request: &Object, home: &Path) -> Answer<()> {
    let request = SweepRequest::deserialize(JsonValue::Object(request.clone()));
    let request = request.map_err(|why: Mismatch| unreachable!("a checked request reads: {why}"));
    request.and_then(|request| Sweep::of(&request, home)).map(|_| ())
}

/// The backtest of a request, and with each of its values.
struct Sweep {
    base: Backtest,
    /// The field of the request that has its strategy.
    at: &'static str,
    /// Of reading a saved strategy.
    warnings: Vec<Warning>,
    sets: Vec<Set>,
}

/// Some values, and the backtest with them, or why there is none.
struct Set {
    values: Vec<Option<f64>>,
    backtest: Result<Backtest, ErrorBody>,
}

impl Sweep {
    fn of(request: &SweepRequest, home: &Path) -> Answer<Sweep> {
        let at = match request.strategy {
            Some(_) => "strategy",
            None => "saved",
        };
        let asked = StrategyRequest {
            strategy: request.strategy.clone(),
            saved: request.saved.clone(),
        };
        let (strategy, warnings) = resolve(&asked, &library(home))?;
        let form = form(&base(request), &strategy);
        let read = |form: &Value, at: &str| {
            Backtest::from_form(form).map_err(|error| located_at(refused(error, &[]), &|loc| placed(loc, at)))
        };
        let base = read(&form, at)?;
        let details = faults(&request.vary, &form);
        if !details.is_empty() {
            return Err(usage(details, true));
        }
        let set = |values: Vec<Option<f64>>| {
            let mut form = form.clone();
            for (varied, value) in request.vary.iter().zip(&values) {
                put(&mut form, &varied.at, *value);
            }
            let backtest = read(&form, "strategy");
            Set { values, backtest }
        };
        let sets = combined(&request.vary).into_iter().map(set).collect();
        Ok(Sweep {
            base,
            at,
            warnings,
            sets,
        })
    }
}

/// What keeps vary from being played, whatever the values.
fn faults(vary: &[Varied], form: &Value) -> Vec<ErrorDetail> {
    let at = |rest: Vec<Loc>| [Loc::from("vary")].into_iter().chain(rest).collect::<Vec<Loc>>();
    let mut faults = Vec::new();
    for (i, varied) in vary.iter().enumerate() {
        let mut found = |code: &str, message: String, field: Vec<Loc>| {
            let loc = at([i.into()].into_iter().chain(field).collect());
            faults.push(ErrorDetail::new(code, message, loc));
        };
        if !varies(form, &varied.at) {
            let message = "it is no number of the strategy or its execution that can be varied";
            found("cannot_vary", message.into(), vec!["at".into()]);
        }
        if vary[..i].iter().any(|other| other.at == varied.at) {
            found("duplicate_value", "it is varied twice".into(), vec!["at".into()]);
        }
        let repeated = (1..varied.values.len()).find(|&k| varied.values[..k].contains(&varied.values[k]));
        if let Some(k) = repeated {
            found(
                "duplicate_value",
                "it is given twice".into(),
                vec!["values".into(), k.into()],
            );
        }
    }
    let sets = vary
        .iter()
        .map(|varied| varied.values.len())
        .fold(1, usize::saturating_mul);
    if sets > MOST {
        let message = format!("{sets} backtests are more than {MOST}");
        faults.push(ErrorDetail::new("too_many_sets", message, at(vec![])));
    }
    faults
}

/// Every choice of a value of each, the last one's changing fastest.
fn combined(vary: &[Varied]) -> Vec<Vec<Option<f64>>> {
    vary.iter().fold(vec![vec![]], |chosen, varied| {
        let with = |chosen: &Vec<Option<f64>>, value: &Option<f64>| [&chosen[..], &[*value]].concat();
        let each = chosen
            .iter()
            .flat_map(|chosen| varied.values.iter().map(move |value| with(chosen, value)));
        each.collect()
    })
}

/// The backtest whose numbers request varies.
fn base(request: &SweepRequest) -> BacktestRequest {
    BacktestRequest {
        data_version: request.data_version,
        strategy: request.strategy.clone(),
        saved: request.saved.clone(),
        start: request.start,
        end: request.end,
        cash: request.cash,
        execution: request.execution.clone(),
        data: request.data.clone(),
        benchmark: request.benchmark.clone(),
        metrics: request.metrics.clone(),
        ..BacktestRequest::default()
    }
}

/// The request of a backtest that differs from request's in numbers of its strategy and execution.
fn asked(request: &SweepRequest, backtest: &Backtest) -> Answer<BacktestRequest> {
    let execution: ExecutionSpec = model("ExecutionSpec", &backtest.execution.form(), &["execution"], "")?;
    Ok(BacktestRequest {
        strategy: Some(spec_of(&backtest.strategy)?),
        saved: None,
        execution,
        ..base(request)
    })
}

fn result(values: Vec<Option<f64>>, asked: BacktestRequest, backtest: &Backtest, brief: Brief) -> SweepRow {
    SweepRow {
        values,
        metrics: Some(metrics_out(&metrics_json(&brief.metrics, &backtest.metrics))),
        trades: Some(stats(&brief.trades)),
        yearly: brief.years.into_iter().map(period_row).collect(),
        warnings: brief.warnings.into_iter().map(said).collect(),
        request: Some(asked),
        error: None,
    }
}

fn without(values: Vec<Option<f64>>, asked: Option<BacktestRequest>, error: ErrorBody) -> SweepRow {
    SweepRow {
        values,
        metrics: None,
        trades: None,
        yearly: Vec::new(),
        warnings: Vec::new(),
        request: asked,
        error: Some(error),
    }
}
