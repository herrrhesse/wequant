//! backtest (wequant/service/backtest.py): a strategy played over a range of days with an account of its own, and kept
//! as a run. Its answer is read from the run's record, as those of the runs' own operations are.

mod play;
mod sweep;
mod vary;

use std::borrow::Cow;
use std::path::Path;

use wq_core::backtest::Backtest;
use wq_core::expr::Value;
use wq_core::strategy::Strategy;

pub use self::play::Play;
pub use self::sweep::{backtest_sweep, check};
pub use self::vary::strategy_numbers;
use super::data::open;
use super::homes::home;
use super::labels::METRICS;
use super::market;
use super::runs::opened::{Opened, order_counts};
use super::runs::{given_name, located, not_saved, report};
use super::storage::clean_runs_beside;
use super::strategies::{library, refused, resolve};
use crate::Context;
use crate::error::not_written;
use crate::json::{JsonValue, form_of};
use crate::library::warning;
use crate::models::{BacktestRequest, BacktestResult, ErrorBody, SavedRef, StrategyRequest, Warning};
use crate::operations::Answer;
use crate::runs::{Archive, NotRead, Record};
use crate::types::Loc;

/// Plays the strategy and archives the run, unless asked not to.
pub fn backtest(request: BacktestRequest, context: &Context) -> Answer<BacktestResult> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let at = match request.strategy {
        Some(_) => "strategy",
        None => "saved",
    };
    let asked = StrategyRequest {
        strategy: request.strategy.clone(),
        saved: request.saved.clone(),
    };
    let (strategy, mut warnings) = resolve(&asked, &library)?;
    let at = |loc: Vec<Loc>| placed(loc, at);
    let backtest =
        Backtest::from_form(&form(&request, &strategy)).map_err(|error| located_at(refused(error, &[]), &at))?;
    let store = open(&home, request.data_version)?;
    let play = Play {
        home: &home,
        store: &store,
        backtest: &backtest,
        at: &at,
    };
    let record = play.record(context, request.save.then_some("run_save"))?;
    let mut name = None;
    if request.save {
        let (kept, replaced) = keep(&home, &record, given_name(request.name.clone()), context)?;
        name = kept;
        warnings.extend(replaced);
    }
    let saved_as = library.saved_as(&record.summary.strategy_hash);
    let run = Opened::of(record);
    let told = run.and_then(|run| result(&run, &request, name, saved_as, warnings));
    told.map_err(|why| located(why, vec![]))
}

/// Where the request has what is at loc in a backtest: its strategy, or a field of that, is at.
fn placed(loc: Vec<Loc>, at: &str) -> Vec<Loc> {
    const FIELDS: [&str; 7] = ["start", "end", "cash", "execution", "benchmark", "metrics", "data"];
    let is = |field: &str| loc.first() == Some(&field.into());
    if loc.is_empty() || FIELDS.into_iter().any(is) {
        return loc;
    }
    let within = usize::from(is("strategy"));
    [at.into()].into_iter().chain(loc.into_iter().skip(within)).collect()
}

/// refusal with each of its details at the place the request has it.
pub fn located_at(mut refusal: ErrorBody, at: &dyn Fn(Vec<Loc>) -> Vec<Loc>) -> ErrorBody {
    for detail in &mut refusal.detail {
        detail.loc = at(std::mem::take(&mut detail.loc));
    }
    refusal
}

fn result(
    run: &Opened,
    request: &BacktestRequest,
    name: Option<String>,
    saved_as: Vec<SavedRef>,
    mut warnings: Vec<Warning>,
) -> Result<BacktestResult, NotRead> {
    let (about, made) = (&run.summary.about, &run.summary.made);
    let delisted = run.delisted()?;
    warnings.extend(run.warnings.iter().cloned());
    Ok(BacktestResult {
        run_id: about.id.clone(),
        saved: request.save,
        name,
        data_version: made.store_version,
        data_version_name: made.store_version_name.clone().expect("noted when it was played"),
        strategy_hash: run.summary.strategy_hash.clone(),
        start: about.start,
        end: about.end,
        run_days: run.ledger.daily.len() as i64 - 1,
        decisions: run.decision_days.len() as i64,
        metrics: run.summary.metrics.clone(),
        orders: order_counts(&run.ledger.orders),
        anomalies: run.anomalies()?,
        market: market::of_run(run)?,
        report: request.report.then(|| report::markdown(run, &saved_as, &delisted)),
        delisted,
        saved_as,
        warnings,
    })
}

/// Archives the run: the name it has then, and the warning where it replaces one with other results. One that is there
/// with the same results stays as it is, and its name stays in either case: name is for a run that has none.
fn keep(
    home: &Path,
    run: &Record,
    name: Option<String>,
    context: &Context,
) -> Answer<(Option<String>, Option<Warning>)> {
    let (archive, id) = (Archive::new(home), &run.summary.about.id);
    let there = archive.open(id);
    let had = there.as_ref().ok().and_then(|there| there.summary.made.name.clone());
    let is_named = had.is_some();
    let name = had.or(name);
    // the one there is closed before another takes its place
    let compared = there.and_then(|there| {
        let replaced = other_results(&there, run)?;
        let takes_it = replaced.is_none() && !is_named && name.is_some();
        let named = || there.whole_named(name.as_deref()).map(Cow::into_owned);
        Ok((replaced, takes_it.then(named).transpose()?))
    });
    let made = || run.whole_named(name.as_deref()).map_err(|why| located(why, vec![]));
    let (whole, replaced) = match compared {
        Ok((None, None)) => return Ok((name, None)),
        Ok((None, Some(named))) => (Cow::Owned(named), None),
        Ok((replaced, _)) => (made()?, replaced),
        Err(NotRead::Unknown(_) | NotRead::Damaged(..)) => (made()?, None),
        Err(why) => return Err(located(why, vec![])),
    };
    context.progress.commit()?.until_the_end();
    let saved = archive.save(id, &whole);
    saved.map_err(|why| not_saved(why, |error| not_written(error, vec![])))?;
    clean_runs_beside(home, &archive, id, context);
    Ok((name, replaced))
}

/// How the results of the run that is there differ from this one's; None where they are the same.
fn other_results(there: &Record, run: &Record) -> Result<Option<Warning>, NotRead> {
    let parts = there.differs_from(run)?;
    if parts.is_empty() {
        return Ok(None);
    }
    let (old, new) = (&there.summary, &run.summary);
    let changed = METRICS
        .iter()
        .filter(|(name, ..)| old.metrics.get(*name) != new.metrics.get(*name));
    let names: Vec<&str> = changed.map(|(_, name, _)| *name).collect();
    let mut what = match names.is_empty() {
        true => "指标都没有变，成交或者选股的明细变了".to_string(),
        false => format!("变了的指标有{}", names.join("、")),
    };
    if (&old.made.os, &old.made.arch) != (&new.made.os, &new.made.arch) {
        what += "；原来那条是在另一种系统上算的";
    }
    let text = format!(
        "this run was archived with other results ({}), which it replaces",
        parts.join(", ")
    );
    Ok(Some(warning("run_replaced", text, [("what", what.into())])))
}

/// The core's form of the request.
fn form(request: &BacktestRequest, strategy: &Strategy) -> Value {
    let of = |field: JsonValue| form_of(&field);
    let fields = [
        ("strategy", strategy.form()),
        ("start", of(JsonValue::of(&request.start))),
        ("end", of(JsonValue::of(&request.end))),
        ("cash", Value::Float(request.cash)),
        ("execution", of(JsonValue::of(&request.execution))),
        ("benchmark", of(JsonValue::of(&request.benchmark))),
        ("metrics", of(JsonValue::of(&request.metrics))),
        ("data", of(JsonValue::of(&request.data))),
    ];
    Value::Dict(fields.map(|(name, value)| (name.to_string(), value)).into())
}
