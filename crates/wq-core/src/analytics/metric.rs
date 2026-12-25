//! One metric's value, unit and why it has none, and the canonical bytes of a run's metrics.

use wq_store::date::iso;
use wq_store::pytext::repr_float;

use crate::analytics::MetricSpec;
use crate::expr::Value;

/// Python's: bump it with Python's, when a metric is added or its definition changes.
pub const METRICS_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Fraction,
    Ratio,
    Days,
    Date,
    Count,
}

impl Unit {
    pub fn name(self) -> &'static str {
        match self {
            Unit::Fraction => "fraction",
            Unit::Ratio => "ratio",
            Unit::Days => "days",
            Unit::Date => "date",
            Unit::Count => "count",
        }
    }
}

/// Why a metric has no value. Python also names records a run may come without (no_positions, no_orders,
/// no_trade_values, no_order_amounts); a Ledger always has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    TooFewPeriods,
    ZeroVolatility,
    NoBenchmark,
    TooFewBenchmarkDays,
    NoPeriods,
    NoDrawdown,
    NotRecovered,
    NeverHeld,
    NoRebalanceOrders,
    NoFills,
    NoDayAmounts,
    /// Beyond what a float holds, where Python fails.
    TooLarge,
}

impl Reason {
    pub const ALL: [Reason; 12] = [
        Reason::TooFewPeriods,
        Reason::ZeroVolatility,
        Reason::NoBenchmark,
        Reason::TooFewBenchmarkDays,
        Reason::NoPeriods,
        Reason::NoDrawdown,
        Reason::NotRecovered,
        Reason::NeverHeld,
        Reason::NoRebalanceOrders,
        Reason::NoFills,
        Reason::NoDayAmounts,
        Reason::TooLarge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Reason::TooFewPeriods => "too_few_periods",
            Reason::ZeroVolatility => "zero_volatility",
            Reason::NoBenchmark => "no_benchmark",
            Reason::TooFewBenchmarkDays => "too_few_benchmark_days",
            Reason::NoPeriods => "no_periods",
            Reason::NoDrawdown => "no_drawdown",
            Reason::NotRecovered => "not_recovered",
            Reason::NeverHeld => "never_held",
            Reason::NoRebalanceOrders => "no_rebalance_orders",
            Reason::NoFills => "no_fills",
            Reason::NoDayAmounts => "no_day_amounts",
            Reason::TooLarge => "too_large",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    /// Finite.
    Float(f64),
    Whole(usize),
    Date(i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metric {
    pub unit: Unit,
    pub value: Result<Amount, Reason>,
}

impl Metric {
    /// A float, TooLarge when it is not finite.
    pub(super) fn float(unit: Unit, value: f64) -> Metric {
        let finite = value.is_finite().then_some(Amount::Float(value));
        Metric {
            unit,
            value: finite.ok_or(Reason::TooLarge),
        }
    }

    pub(super) fn whole(unit: Unit, value: usize) -> Metric {
        Metric {
            unit,
            value: Ok(Amount::Whole(value)),
        }
    }

    pub(super) fn date(day: i32) -> Metric {
        Metric {
            unit: Unit::Date,
            value: Ok(Amount::Date(day)),
        }
    }

    pub(super) fn none(unit: Unit, reason: Reason) -> Metric {
        Metric {
            unit,
            value: Err(reason),
        }
    }
}

/// Every metric by its name, in definition order.
pub type Metrics = Vec<(&'static str, Metric)>;

/// The canonical bytes of a run's metrics: keys in definition order, dates as ISO strings.
pub fn metrics_json(metrics: &Metrics, spec: &MetricSpec) -> String {
    let form = spec.form();
    let Value::Dict(fields) = &form else {
        unreachable!("a spec's form is a dict")
    };
    let spec = fields.iter().map(|(name, value)| (name.as_str(), number(value)));
    let metrics = metrics.iter().map(|(name, metric)| (*name, entry(metric)));
    let document = [
        ("version", METRICS_VERSION.to_string()),
        ("spec", object(1, spec)),
        ("metrics", object(1, metrics)),
    ];
    object(0, document) + "\n"
}

fn number(value: &Value) -> String {
    match value {
        Value::Int(n) => n.to_string(),
        Value::BigInt(digits) => digits.clone(),
        Value::Float(x) => repr_float(*x),
        other => unreachable!("a spec has only numbers, not {other:?}"),
    }
}

fn entry(metric: &Metric) -> String {
    let quoted = |text: &str| format!("\"{text}\"");
    let value = match metric.value {
        Ok(Amount::Float(x)) => repr_float(x),
        Ok(Amount::Whole(n)) => n.to_string(),
        Ok(Amount::Date(day)) => quoted(&iso(day)),
        Err(_) => "null".into(),
    };
    let reason = metric.value.err().map(|reason| ("reason", quoted(reason.name())));
    object(
        2,
        [("value", value), ("unit", quoted(metric.unit.name()))]
            .into_iter()
            .chain(reason),
    )
}

/// json.dumps(indent=1) of an object that is not empty, depth levels down; its values are written already.
fn object<'a>(depth: usize, fields: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let indent = " ".repeat(depth);
    let fields: Vec<String> = fields
        .into_iter()
        .map(|(name, value)| format!("{indent} \"{name}\": {value}"))
        .collect();
    format!("{{\n{}\n{indent}}}", fields.join(",\n"))
}
