//! explain with a run: the decision computed again on the data the run read, and from its record what the run made of
//! it: what it held, chose and traded.

use std::path::Path;

use wq_core::account::Order;
use wq_core::backtest::Backtest;
use wq_core::backtest::versions::HOLDING;
use wq_core::strategy::{Date, Way};
use wq_store::Store;

use super::{explained, no_code};
use crate::error::usage;
use crate::models::{Action, ErrorDetail, Explain, ExplainRequest, OrderRow, Role, RuleCheck};
use crate::operations::Answer;
use crate::ops::backtest::Play;
use crate::ops::data::{day_of, epoch_days, names_of};
use crate::ops::decision::{Asked, on_day};
use crate::ops::holdings::Simulation;
use crate::ops::market;
use crate::ops::runs::opened::Opened;
use crate::ops::runs::orders::Decided;
use crate::ops::runs::{data_of, located, opened_at};
use crate::runs::NotRead;
use crate::types::Loc;

const NO_DECISION: &str =
    "这一天这次回测既没有选股，也没有按前一天的选股成交，没有可以解释的；请选一个选股日，或者它的下一个交易日";

pub fn explain_run(home: &Path, id: &str, request: &ExplainRequest, way: Way) -> Answer<Explain> {
    let refused = |why| located(why, vec!["run".into()]);
    only_the_run(request)?;
    let run = opened_at(home, id, "run")?;
    let store = data_of(home, &run.summary, "run")?;
    let (row, fill) = decision_day(&run, epoch_days(request.date))?;
    let (code, asked) = (&request.code.0, Asked::of_run(&run.backtest));
    let names = names_of(home, &store, std::slice::from_ref(code))?;
    let name = names.get(code).cloned().flatten();
    let day = Some(day_of(run.dates[row]));
    let found = on_day(home, &store, &asked, day, way, |decision| {
        explained(decision, &asked, code, name.as_ref())
    })?;
    let found = found.ok_or_else(|| no_code(&store, code))?;

    let of_the_fill = |order: &&Order| Some(order.row) == fill && run.codes[order.col] == *code;
    let orders: Vec<&Order> = run.ledger.orders.iter().filter(of_the_fill).collect();
    let decided = Decided::before(&run, &orders, Some(row)).map_err(refused)?;
    let decisions = decided.decisions(&run, row, &names).map_err(refused)?;
    let made = decisions.into_iter().find(|made| made.code == *code);
    let execution = decided.orders(&run, &orders, &names);
    let execution = execution.collect::<Result<Vec<OrderRow>, _>>().map_err(refused)?;
    let uses = run.uses(None, Some(code)).into_iter();
    let uses = uses.filter(|used| used.row == row || Some(used.row) == fill);
    let anomalies = uses.map(|used| run.anomaly_use(used)).collect::<Result<_, NotRead>>();
    Ok(Explain {
        next_day: fill.map(|row| day_of(run.dates[row])),
        run_id: Some(id.to_string()),
        role: made.as_ref().map_or(Role::Nothing, |made| made.role),
        weight: made.as_ref().and_then(|made| made.weight),
        raw_weight: made.as_ref().and_then(|made| made.raw_weight),
        held: Some(made.as_ref().is_some_and(|made| made.held)),
        action: Some(made.as_ref().map_or(Action::Nothing, |made| made.action)),
        sell_reason: made.and_then(|made| made.sell_reason),
        execution: Some(execution),
        anomalies: anomalies.map_err(refused)?,
        rules: rules((home, &store), &run, row, code, way)?,
        market: market::of_day(&run, row).map_err(refused)?,
        ..found
    })
}

/// What the run was asked is in its record.
fn only_the_run(request: &ExplainRequest) -> Answer<()> {
    let given = [
        ("data", request.data.is_some()),
        ("data_version", request.data_version.is_some()),
    ];
    match given.into_iter().find(|(_, given)| *given) {
        None => Ok(()),
        Some((name, _)) => {
            let message = format!("{name} comes from the run; leave it out");
            Err(usage(
                vec![ErrorDetail::new("requires", message, vec![name.into()])],
                true,
            ))
        }
    }
}

/// The run's decision day that day is, or that it fills, and the day it was filled, as rows of the run's days.
fn decision_day(run: &Opened, day: i32) -> Answer<(usize, Option<usize>)> {
    let row = run.dates.binary_search(&day).ok();
    let before = row.and_then(|row| row.checked_sub(1));
    let decided = [row, before].into_iter().flatten();
    let decided = decided.into_iter().find(|row| run.decision_days.contains(row));
    let row = decided.ok_or_else(|| {
        let message = format!(
            "{} is neither a decision day nor a fill day of run {}",
            day_of(day),
            run.summary.about.id
        );
        let detail = ErrorDetail::new("not_a_decision_day", message, vec!["date".into()]);
        let hint = Some(NO_DECISION.to_string());
        usage(vec![ErrorDetail { hint, ..detail }], true)
    })?;
    Ok((row, Some(row + 1).filter(|&next| next < run.dates.len())))
}

/// The sell rules' states on the stock at the close of a run's day, played again to it; None for a run without sell
/// rules and for a stock not held then.
fn rules(
    (home, store): (&Path, &Store),
    run: &Opened,
    row: usize,
    code: &str,
    way: Way,
) -> Answer<Option<Vec<RuleCheck>>> {
    if run.summary.ran.engine != HOLDING || row == 0 {
        return Ok(None);
    }
    let backtest = Backtest {
        end: Some(Date(run.dates[row])),
        benchmark: None,
        ..run.backtest.clone()
    };
    let play = Play {
        home,
        store,
        backtest: &backtest,
        at: &|_: Vec<Loc>| vec!["run".into()],
    };
    let checks = Simulation::played(&play, way)?.rules(&backtest.strategy, code);
    Ok(Some(checks).filter(|checks| !checks.is_empty()))
}
