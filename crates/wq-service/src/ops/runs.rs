//! runs list | show | report | diff | orders | day | anomalies (wequant/service/runs.py) | trades: what the run archive
//! has. And pin | delete | export | import (changes), and rerun.
//!
//! A run converted from the Python version answers as it does there, except that it cannot be run again: the App does
//! not have the data it read.

mod changes;
mod diff;
pub(super) mod last;
pub(super) mod opened;
pub(super) mod orders;
pub(super) mod report;
mod rerun;
mod table;
pub mod trades;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use serde::Deserialize;
use wq_core::account::{Holding, Order};
use wq_core::analytics::Span;
use wq_core::backtest::versions::{newer, outdated};
use wq_core::expr::Value;
use wq_store::Store;
use wq_store::date::timestamp;

pub(super) use self::changes::not_saved;
pub use self::changes::{given_name, runs_delete, runs_export, runs_import, runs_pin, runs_rename};
use self::diff::json_differences;
use self::opened::{Opened, order_counts};
use self::orders::{Decided, Names, positions};
pub use self::rerun::{again, data_of, runs_rerun};
pub use self::table::runs_table_export;
pub use self::trades::runs_trades;
use crate::Context;
use crate::error::{closed, usage};
use crate::library::{self, Library, warning};
use crate::models::{
    AnomaliesPage, AnomaliesRequest, ErrorBody, ErrorDetail, MetricDiff, MetricOut, OrderStatus, OrdersPage,
    OrdersRequest, Periods, RunDay, RunDayRequest, RunDetail, RunDiff, RunDiffRequest, RunReport, RunRequest, RunRow,
    RunsListRequest, RunsPage, Side, UnreadableRun,
};
use crate::operations::Answer;
use crate::ops::data::{epoch_days, names_of};
use crate::ops::homes::home;
use crate::ops::market;
use crate::ops::strategies;
use crate::root_settings;
use crate::runs::{Archive, NotRead, Origin, Seen, Summary, Unread};
use crate::types::{Exit, Loc, MetricValue};

/// The hint of an integer beyond 64 bits in an archived run: the list has it, and its report and its differences from
/// another run are answered.
const RUN_BEYOND_HINT: &str = "这次回测的设置里有一个数太大，打不开它的详情；记录没有坏，在列表里和对比时照样能看";

/// The archived runs, newest first, optionally of one strategy content; and the files that do not read as one, whatever
/// is asked for.
pub fn runs_list(request: RunsListRequest, context: &Context) -> Answer<RunsPage> {
    static SEEN: Seen = Seen::new();
    let (home, _) = home(context)?;
    let listed = Archive::new(&home).listed_again(&SEEN, SystemTime::now());
    let listed = listed.map_err(|why| located(why, vec![]))?;
    let around = Around::of(&home)?;
    let asked = |run: &Arc<Summary>| {
        let hash = request.strategy_hash.as_ref();
        hash.is_none_or(|hash| *hash == run.strategy_hash)
    };
    let mut runs: Vec<_> = listed.runs.into_iter().filter(asked).collect();
    runs.sort_by(|a, b| (&b.made.created_at, &a.about.id).cmp(&(&a.made.created_at, &b.about.id)));
    Ok(RunsPage {
        total: runs.len() as i64,
        offset: request.offset,
        limit: request.limit,
        rows: page(&runs, request.offset, request.limit)
            .iter()
            .map(|run| around.row(run))
            .collect(),
        unreadable: listed.unreadable.into_iter().map(unreadable_run).collect(),
    })
}

/// One archived run: its inputs, metrics, orders, delisted holdings, anomalies, warnings, fee rules, daily rows and
/// periods.
pub fn runs_show(request: RunRequest, context: &Context) -> Answer<RunDetail> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let row = Around::of(&home)?.row(&run.summary);
    let mut warnings = run.warnings.clone();
    if run.summary.about.fees.is_none() {
        let text = "the fee rates in force were not recorded, and this version's rules are other ones";
        warnings.push(warning("fees_unknown", text.into(), []));
    }
    Ok(RunDetail {
        id: row.id,
        name: row.name,
        engine: row.engine,
        created_at: row.created_at,
        code_version: row.code_version,
        store_version: row.store_version,
        data_version_name: row.data_version_name,
        anchor: row.anchor,
        start: row.start,
        end: row.end,
        strategy_hash: row.strategy_hash,
        saved_as: row.saved_as,
        total_return: row.total_return,
        annual_return: row.annual_return,
        sharpe: row.sharpe,
        max_drawdown: row.max_drawdown,
        rerunnable: row.rerunnable,
        pinned: row.pinned,
        from_python: row.from_python,
        outdated: row.outdated,
        strategy: spec("StrategySpec", &run.backtest.strategy.form(), "strategy")?,
        execution: spec("ExecutionSpec", &run.backtest.execution.form(), "execution")?,
        data: spec("DataSpec", &run.backtest.data.form(), "data")?,
        cash: run.backtest.cash,
        benchmark: run.backtest.benchmark.clone(),
        metrics_spec: spec("MetricSpecModel", &run.backtest.metrics.form(), "metrics_spec")?,
        versions: run.summary.ran.versions.clone(),
        metrics: run.summary.metrics.clone(),
        orders: order_counts(&run.ledger.orders),
        delisted: run.delisted().map_err(refused)?,
        anomalies: run.anomalies().map_err(refused)?,
        warnings,
        fees: run.summary.about.fees.clone().unwrap_or_default(),
        daily: run.daily().map_err(refused)?,
        periods: Periods {
            year: run.periods(Span::Year).map_err(refused)?,
            month: run.periods(Span::Month).map_err(refused)?,
        },
        market: market::of_run(&run).map_err(refused)?,
    })
}

/// The Markdown report of an archived run, as backtest attaches it with report true (F-28).
pub fn runs_report(request: RunRequest, context: &Context) -> Answer<RunReport> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let saved_as = library(&home).saved_as(&run.summary.strategy_hash);
    let delisted = run.delisted().map_err(refused)?;
    Ok(RunReport {
        report: report::markdown(&run, &saved_as, &delisted),
        id: request.id,
    })
}

/// How two archived runs' inputs and metrics differ.
pub fn runs_diff(request: RunDiffRequest, context: &Context) -> Answer<RunDiff> {
    let (home, _) = home(context)?;
    let archive = Archive::new(&home);
    let open = |id: &str, field: &str| {
        let opened = archive.open(id);
        opened.map_err(|why| located(why, vec![field.into()]))
    };
    let (one, other) = (open(&request.a, "a")?, open(&request.b, "b")?);
    let (a, b) = (&one.summary, &other.summary);
    let of_b_alone = b.metrics.iter().filter(|(name, _)| !a.metrics.contains_key(*name));
    let differ = a.metrics.iter().chain(of_b_alone).filter_map(|(name, metric)| {
        let (a, b) = (value(a, name), value(b, name));
        (a != b).then(|| MetricDiff {
            name: name.clone(),
            unit: metric.unit.clone(),
            a,
            b,
        })
    });
    Ok(RunDiff {
        inputs: json_differences(&one.inputs, &other.inputs),
        metrics: differ.collect(),
        a: request.a,
        b: request.b,
    })
}

/// A run's orders in the record's order, filtered and paged.
pub fn runs_orders(request: OrdersRequest, context: &Context) -> Answer<OrdersPage> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let code = request.code.as_deref().filter(|code| !code.is_empty());
    let status = request.status.map(OrderStatus::as_str);
    let side = request.side.map(Side::as_str);
    let (start, end) = (request.start.map(epoch_days), request.end.map(epoch_days));
    let asked = |order: &&Order| {
        let date = run.dates[order.row];
        code.is_none_or(|code| run.codes[order.col] == code)
            && status.is_none_or(|status| order.status.name() == status)
            && side.is_none_or(|side| order.side == side)
            && start.is_none_or(|start| start <= date)
            && end.is_none_or(|end| date <= end)
    };
    let orders: Vec<&Order> = run.ledger.orders.iter().filter(asked).collect();
    let window = page(&orders, request.offset, request.limit);
    let names = names(&home, window.iter().map(|order| &run.codes[order.col]));
    let decided = Decided::before(&run, window, None).map_err(refused)?;
    Ok(OrdersPage {
        total: orders.len() as i64,
        offset: request.offset,
        limit: request.limit,
        rows: decided
            .orders(&run, window, &names)
            .collect::<Result<_, _>>()
            .map_err(refused)?,
    })
}

/// One day of a run: its holdings at the close, the decisions taken at that close and the orders filled that day.
pub fn runs_day(request: RunDayRequest, context: &Context) -> Answer<RunDay> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let date = epoch_days(request.date);
    let Some(day) = run.ledger.daily.iter().find(|day| run.dates[day.row] == date) else {
        let message = format!("{} is not a day of run {}", request.date, request.id);
        let detail = ErrorDetail::new("not_a_trading_day", message.clone(), vec!["date".into()]);
        return Err(ErrorBody::new(Exit::NotFound, message, vec![detail], true));
    };
    let orders: Vec<&Order> = run.ledger.orders.iter().filter(|order| order.row == day.row).collect();
    let decided = Decided::before(&run, &orders, Some(day.row)).map_err(refused)?;
    let held = run.ledger.positions.iter().filter(|one| one.row == day.row);
    let held: Vec<&Holding> = held.collect();
    let cols = held
        .iter()
        .map(|one| one.col)
        .chain(orders.iter().map(|order| order.col));
    let cols = cols.chain(decided.of_day(day.row).map(|one| one.col));
    let names = names(&home, cols.map(|col| &run.codes[col]));
    Ok(RunDay {
        equity: day.equity,
        cash: day.cash,
        positions: positions(&run, day, held, &names),
        decision_day: run.decision_days.contains(&day.row),
        decisions: decided.decisions(&run, day.row, &names).map_err(refused)?,
        orders: decided
            .orders(&run, &orders, &names)
            .collect::<Result<_, _>>()
            .map_err(refused)?,
        market: market::of_day(&run, day.row).map_err(refused)?,
        id: request.id,
        date: request.date,
    })
}

/// A run's uses of anomalous data in the record's order, filtered and paged.
pub fn runs_anomalies(request: AnomaliesRequest, context: &Context) -> Answer<AnomaliesPage> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let code = request.code.as_deref().filter(|code| !code.is_empty());
    let uses = run.uses(request.channel, code);
    let window = page(&uses, request.offset, request.limit).iter();
    Ok(AnomaliesPage {
        total: uses.len() as i64,
        offset: request.offset,
        limit: request.limit,
        rows: window
            .map(|used| run.anomaly_use(used))
            .collect::<Result<_, _>>()
            .map_err(refused)?,
    })
}

/// The archived run id, its record checked.
fn opened(home: &Path, id: &str) -> Answer<Arc<Opened>> {
    opened_at(home, id, "id")
}

/// The archived run id, which the request has at field.
pub(super) fn opened_at(home: &Path, id: &str, field: &str) -> Answer<Arc<Opened>> {
    let run = last::open(&Archive::new(home), id, SystemTime::now());
    run.map_err(|why| located(why, vec![field.into()]))
}

/// The rows of a page, none beyond the last.
fn page<T>(rows: &[T], offset: i64, limit: i64) -> &[T] {
    let count = |asked: i64| usize::try_from(asked).unwrap_or(usize::MAX);
    let rows = &rows[count(offset).min(rows.len())..];
    &rows[..count(limit).min(rows.len())]
}

/// Each code's stock name of today. They only accompany a run: without data that reads there are none.
fn names<'c>(home: &Path, codes: impl Iterator<Item = &'c String>) -> Names {
    let codes: Vec<String> = codes.cloned().collect();
    let store = Store::open(home).ok();
    let found = store.and_then(|store| names_of(home, &store, &codes).ok());
    found.unwrap_or_default()
}

/// A part of what was run, as the answer has it at field.
fn spec<'de, T: Deserialize<'de>>(name: &str, form: &Value, field: &str) -> Answer<T> {
    strategies::model(name, form, &[field], RUN_BEYOND_HINT)
}

/// A run's metric; None without one, or for one without a value.
fn value(run: &Summary, name: &str) -> Option<MetricValue> {
    run.metrics.get(name).and_then(|metric| metric.value.clone())
}

/// What a run's row says beside its record: the data root's saved strategies, kept versions and pinned runs.
struct Around {
    saved: library::Listed,
    /// The sha256 of each kept version's file, by the version's id: another data root has other versions of these ids.
    /// None for what does not read: whether the version is there is not known then, and runs_rerun says what is wrong.
    kept: Option<HashMap<i64, Option<String>>>,
    pinned: HashSet<String>,
}

impl Around {
    /// Refused where the system does not let the settings be read: which runs are pinned is not known then.
    fn of(home: &Path) -> Answer<Around> {
        let settings = root_settings::load(home).map_err(|why| closed(why, vec![]))?;
        let digest = |id: u64| (id as i64, wq_store::version_digest(home, id).ok());
        let kept = wq_store::read_manifest(home).ok().map(|manifest| {
            let kept = manifest.iter().flat_map(|manifest| manifest.kept());
            kept.map(digest).collect()
        });
        Ok(Around {
            saved: library(home).listed().unwrap_or_default(),
            kept,
            pinned: settings.settings.pinned_runs().into_iter().collect(),
        })
    }

    /// Whether the data a run read may still be there.
    fn has_data_of(&self, run: &Summary) -> bool {
        let Some(kept) = &self.kept else { return true };
        let version = kept.get(&run.made.store_version);
        version.is_some_and(|digest| digest.as_ref().is_none_or(|digest| *digest == run.ran.data_key))
    }

    fn row(&self, run: &Summary) -> RunRow {
        let Summary { about, ran, made, .. } = run;
        let headline = |name: &str| match run.metrics.get(name) {
            Some(MetricOut {
                value: Some(MetricValue::Float(value)),
                ..
            }) => Some(*value),
            _ => None,
        };
        let from_python = made.from == Origin::Python;
        let versions = || ran.versions.iter().map(|(name, version)| (name.as_str(), *version));
        let outdated = outdated(versions());
        RunRow {
            id: about.id.clone(),
            name: made.name.clone(),
            engine: ran.engine.clone(),
            created_at: made.created_at.clone(),
            code_version: made.code_version.clone(),
            store_version: made.store_version,
            data_version_name: made.store_version_name.clone(),
            anchor: about.anchor,
            start: about.start,
            end: about.end,
            strategy_hash: run.strategy_hash.clone(),
            saved_as: self.saved.saved_as(&run.strategy_hash),
            cash: run.cash,
            total_return: headline("total_return"),
            annual_return: headline("annual_return"),
            sharpe: headline("sharpe"),
            max_drawdown: headline("max_drawdown"),
            rerunnable: !from_python && !outdated && !newer(versions()) && self.has_data_of(run),
            pinned: self.pinned.contains(&about.id),
            from_python,
            outdated,
        }
    }
}

fn library(home: &Path) -> Library {
    Library::new(home.join("strategies"))
}

/// A file that does not read as a run, with the code and hint runs_show refuses it with.
fn unreadable_run(found: Unread) -> UnreadableRun {
    let id = found.id().map(str::to_string);
    let since_1970 = |time: std::time::SystemTime| time.duration_since(std::time::UNIX_EPOCH).ok();
    let modified_at = found.modified.and_then(since_1970);
    let refusal = located(found.why, vec![]);
    let detail = refusal.detail.into_iter().next().expect("a run's refusal has a detail");
    UnreadableRun {
        file: found.file,
        id,
        code: detail.code,
        bytes: found.bytes as i64,
        modified_at: modified_at.map(|since| timestamp(since.as_secs() as i64)),
        hint: detail.hint.expect("a hint for every file the App cannot open"),
    }
}

/// The archive's refusal to read as the service's, at loc.
pub(super) fn located(why: NotRead, loc: Vec<Loc>) -> ErrorBody {
    let refused = |code: &str, path: &Path, why: &str, hint: String| {
        let detail = ErrorDetail::new(code, format!("{}: {why}", path.display()), loc.clone());
        let hint = Some(hint);
        usage(vec![ErrorDetail { hint, ..detail }], true)
    };
    match why {
        NotRead::Unknown(message) => {
            let detail = ErrorDetail::new("unknown_run", message.clone(), loc);
            ErrorBody::new(Exit::NotFound, message, vec![detail], true)
        }
        NotRead::Damaged(path, why) => {
            let hint = format!(
                "回测记录文件 {} 坏了，读不出来，没有改动它：可以用备份替换它，不要了就把它删掉",
                path.display()
            );
            refused("bad_file", &path, &why, hint)
        }
        NotRead::Newer(path, why) => {
            let why = format!("saved by a newer WeQuant: {why}");
            let hint = "这条回测记录是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
            refused("saved_by_newer", &path, &why, hint.into())
        }
        NotRead::Misnamed(path) => {
            let name = path.file_name().unwrap_or_default().display();
            let hint = format!("文件名 “{name}” 和里面的回测记录对不上，可能是复制出来的一份，没有当作回测记录");
            refused("bad_name", &path, "it holds another run than its name says", hint)
        }
        NotRead::Closed(what) => closed(what, loc),
    }
}
