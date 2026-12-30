//! Whether two records of one run have the same results. A few numbers come from the system's maths library, which
//! picks its algorithm by the processor: their last digits may differ from one computer to the next. All others
//! are exact.

use std::collections::BTreeSet;

use wq_core::expr::Value;
use wq_core::strategy::Pick;

use super::{MADE, METRICS, NotRead, RUN, Record, Summary};
use crate::models::MetricOut;
use crate::types::MetricValue;

/// The most two of these numbers are apart: as a part of the larger one, or, near 0, by themselves.
const RELATIVE: f64 = 1e-9;
const ABSOLUTE: f64 = 1e-12;
/// The metrics that take a power, and the one that does with a risk-free rate.
const ANNUAL: [&str; 2] = ["annual_return", "annual_return_ex_best"];
const SHARPE: &str = "sharpe";

impl Record {
    /// The parts, by name, in which the results of another record of the same run are others: none where they are the
    /// same but for last digits. No result is how a record was made, nor the next trading day and the fee rules it
    /// notes: where those matter, the orders differ. Every part of both is read, so a damaged one is found.
    pub fn differs_from(&self, other: &Record) -> Result<Vec<String>, NotRead> {
        let parts = self.file.parts().iter().chain(other.file.parts());
        let names: BTreeSet<&str> = parts.map(|part| part.name.as_str()).collect();
        let mut differ = Vec::new();
        for name in names {
            let equal = self.part(name)? == other.part(name)?;
            let same = match name {
                MADE => true,
                RUN => same_days(&self.summary, &other.summary),
                METRICS => same_metrics(self, other),
                "picks" if !equal => same_picks(&self.picks()?, &other.picks()?),
                _ => equal,
            };
            if !same {
                differ.push(name.to_string());
            }
        }
        Ok(differ)
    }

    /// How a part differs that differs_from names, in English for a developer.
    pub fn difference(&self, other: &Record, name: &str) -> Result<String, NotRead> {
        if self.part(name)?.is_none() {
            return Ok("not archived".into());
        }
        if other.part(name)?.is_none() {
            return Ok("not produced by the re-run".into());
        }
        if name == METRICS {
            let (old, new) = (&self.summary.metrics, &other.summary.metrics);
            let shown = |metric: Option<&MetricOut>| serde_json::to_string(&metric.map(|m| &m.value));
            let changed = old.iter().filter(|(name, metric)| new.get(*name) != Some(metric));
            let changed = changed.map(|(name, metric)| {
                let (old, new) = (shown(Some(metric)), shown(new.get(name)));
                format!("{name}: {} → {}", old.expect("a number"), new.expect("a number"))
            });
            return Ok(changed.collect::<Vec<_>>().join("; "));
        }
        let rows = |run: &Record| run.file.table(name).ok().flatten().map(|table| table.rows());
        Ok(match (rows(self), rows(other)) {
            (Some(old), Some(new)) if old != new => format!("rows {old} → {new}"),
            _ => "other values".into(),
        })
    }

    fn picks(&self) -> Result<Vec<Pick>, NotRead> {
        self.tables()?.picks(|_, _| true).map_err(|error| self.not_read(error))
    }
}

/// The rest of run.json is what the id stands for.
fn same_days(one: &Summary, other: &Summary) -> bool {
    let of = |run: &Summary| {
        (
            run.about.anchor,
            run.about.start,
            run.about.end,
            run.about.detail.clone(),
        )
    };
    of(one) == of(other)
}

fn same_metrics(one: &Record, other: &Record) -> bool {
    let metrics = one.inputs.get("description").and_then(|run| run.get("metrics"));
    let rate = metrics.and_then(|metrics| metrics.get("risk_free_rate"));
    let without_risk_free = matches!(rate, Some(Value::Float(rate)) if *rate == 0.0);
    let is_rounded = |name: &str| ANNUAL.contains(&name) || name == SHARPE && !without_risk_free;
    let (one, other) = (&one.summary.metrics, &other.summary.metrics);
    let same = |(name, metric): (&String, &MetricOut)| {
        let found = other.get(name);
        found.is_some_and(|found| found == metric || is_rounded(name) && is_near(metric, found))
    };
    one.len() == other.len() && one.iter().all(same)
}

fn is_near(one: &MetricOut, other: &MetricOut) -> bool {
    match (&one.value, &other.value) {
        (Some(MetricValue::Float(a)), Some(MetricValue::Float(b))) => is_close(*a, *b) && one.unit == other.unit,
        _ => false,
    }
}

fn same_picks(one: &[Pick], other: &[Pick]) -> bool {
    let exact = |pick: &Pick| Pick {
        score: 0.0,
        weight: None,
        raw_weight: None,
        ..pick.clone()
    };
    let numbers = |pick: &Pick| [Some(pick.score), pick.weight, pick.raw_weight].map(|x| x.unwrap_or(f64::NAN));
    let same = |(a, b): (&Pick, &Pick)| {
        let mut pairs = numbers(a).into_iter().zip(numbers(b));
        exact(a) == exact(b) && pairs.all(|(a, b)| is_close(a, b))
    };
    one.len() == other.len() && one.iter().zip(other).all(same)
}

/// Whether two numbers are the same but for last digits; without a value, NaN, only both are.
fn is_close(a: f64, b: f64) -> bool {
    let apart = (a - b).abs();
    let finite = a.is_finite() && b.is_finite();
    a.to_bits() == b.to_bits() || finite && apart <= (RELATIVE * a.abs().max(b.abs())).max(ABSOLUTE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On both sides of either limit, whichever number comes first; what is no number is only itself.
    #[test]
    fn numbers_are_close_within_a_billionth_or_near_0_a_trillionth() {
        const BIG: f64 = 1e6;
        for (a, b, expected) in [
            (BIG, BIG * (1.0 + 0.9e-9), true),
            (BIG, BIG * (1.0 + 1.1e-9), false),
            (-BIG, BIG, false),
            (0.0, 0.9e-12, true),
            (0.0, 1.1e-12, false),
            (-0.4e-12, 0.5e-12, true),
            (0.0, -0.0, true),
            (f64::NAN, f64::NAN, true),
            (f64::NAN, 0.0, false),
            (f64::INFINITY, f64::INFINITY, true),
            (f64::INFINITY, f64::MAX, false),
        ] {
            assert_eq!((is_close(a, b), is_close(b, a)), (expected, expected), "{a} and {b}");
        }
    }
}
