//! A run's report as Markdown (wequant/service/backtest.py, report), in English as Python writes it.

use indexmap::IndexMap;
use wq_core::strategy::summary::{sentence, summary};

use super::opened::{Opened, order_counts};
use crate::models::{DelistedRow, MetricOut, SavedRef};
use crate::pyfmt::{grouped, repr_str};
use crate::types::MetricValue;

/// The run's identity and strategy, metrics, orders, delisted holdings and warnings.
pub fn markdown(run: &Opened, saved_as: &[SavedRef], delisted: &[DelistedRow]) -> String {
    let (about, made) = (&run.summary.about, &run.summary.made);
    let orders = order_counts(&run.ledger.orders);
    let number = made.store_version;
    let data = made.store_version_name.clone().unwrap_or_else(|| format!("v{number}"));
    let rejected = match orders.rejected_by_reason.is_empty() {
        true => String::new(),
        false => format!(" {}", repr_counts(&orders.rejected_by_reason)),
    };
    let named = made.name.as_ref().map_or(String::new(), |name| format!(": {name}"));
    let mut lines = vec![
        format!("# Backtest {}{named}", about.id),
        String::new(),
        format!(
            "- Store {data} (v{number}), code {}, {} to {} ({} run days, {} decisions)",
            made.code_version,
            about.start,
            about.end,
            run.ledger.daily.len() - 1,
            run.decision_days.len()
        ),
        format!(
            "- Strategy {} ({}): {}",
            run.summary.strategy_hash,
            saved(saved_as),
            sentence(&summary(&run.backtest.strategy))
        ),
        String::new(),
        "## Metrics".into(),
        String::new(),
        "| metric | value | unit |".into(),
        "| --- | --- | --- |".into(),
    ];
    let metrics = run.summary.metrics.iter();
    lines.extend(metrics.map(|(name, metric)| format!("| {name} | {} | {} |", cell(metric), metric.unit)));
    lines.extend([
        String::new(),
        "## Orders".into(),
        String::new(),
        format!(
            "{} orders: {} filled, {} partial, {} rejected{rejected}",
            orders.total, orders.filled, orders.partial, orders.rejected
        ),
    ]);
    if !orders.forced.is_empty() {
        lines.push(format!("Forced at delisting: {}", repr_counts(&orders.forced)));
    }
    lines.extend(delisted.iter().map(|held| {
        let (value, cash) = (yuan(held.value), yuan(held.cash));
        let treatment = held.treatment.as_str();
        format!(
            "- {} {}: {treatment}, {value} yuan at the last close, {cash} back",
            held.date, held.code
        )
    }));
    lines.extend([String::new(), "## Warnings".into(), String::new()]);
    match run.warnings.is_empty() {
        true => lines.push("None.".into()),
        false => lines.extend(
            run.warnings
                .iter()
                .map(|found| format!("- {}: {}", found.code, found.text)),
        ),
    }
    lines.join("\n") + "\n"
}

fn saved(refs: &[SavedRef]) -> String {
    let refs: Vec<String> = refs.iter().map(|saved| format!("{}@{}", saved.id, saved.n)).collect();
    match refs.is_empty() {
        true => "unsaved".into(),
        false => refs.join(", "),
    }
}

fn cell(metric: &MetricOut) -> String {
    match &metric.value {
        None => format!("- ({})", metric.reason.as_deref().unwrap_or("None")),
        Some(MetricValue::Float(x)) => format!("{x:.4}"),
        Some(MetricValue::Int(n)) => n.to_string(),
        Some(MetricValue::Date(day)) => day.to_string(),
    }
}

/// Python's str of a dict of counts.
fn repr_counts(counts: &IndexMap<String, i64>) -> String {
    let items: Vec<String> = counts
        .iter()
        .map(|(name, n)| format!("{}: {n}", repr_str(name)))
        .collect();
    format!("{{{}}}", items.join(", "))
}

fn yuan(x: f64) -> String {
    grouped(&format!("{x:.2}"))
}
