//! The conventions a run's metrics are computed with (wequant/analytics/metrics.py's MetricSpec).

use wq_store::pytext::repr_float;

use crate::expr::Value;
use crate::strategy::FormError;
use crate::strategy::errors::Raised;
use crate::strategy::form::{Described, Int, Read, float, read_float, read_int};

#[derive(Clone, Debug, PartialEq)]
pub struct MetricSpec {
    pub periods_per_year: Int,
    pub risk_free_rate: f64,
    /// The share of best days annual_return_ex_best drops.
    pub tail_fraction: f64,
}

impl Default for MetricSpec {
    fn default() -> MetricSpec {
        MetricSpec {
            periods_per_year: Int::Small(242),
            risk_free_rate: 0.0,
            tail_fraction: 0.05,
        }
    }
}

impl MetricSpec {
    /// Every field, as a run archive and a spec store it.
    pub fn form(&self) -> Value {
        Value::Dict(vec![
            ("periods_per_year".into(), self.periods_per_year.value()),
            ("risk_free_rate".into(), float(self.risk_free_rate)),
            ("tail_fraction".into(), float(self.tail_fraction)),
        ])
    }
}

impl Described for MetricSpec {
    const NAME: &'static str = "MetricSpec";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("periods_per_year", false),
        ("risk_free_rate", false),
        ("tail_fraction", false),
    ];
    type Partial = MetricSpec;

    fn read(p: &mut MetricSpec, field: &str, value: &Value) -> Read<()> {
        match field {
            "periods_per_year" => p.periods_per_year = read_int(value)?,
            "risk_free_rate" => p.risk_free_rate = read_float(value)?,
            _ => p.tail_fraction = read_float(value)?,
        }
        Ok(())
    }

    /// A ValueError, not a SpecError, for a value out of range: Python lets it through from_form.
    fn build(p: MetricSpec) -> Read<MetricSpec> {
        let refused = |message: String| Err(Raised::Other(FormError::Value(message)));
        if p.periods_per_year <= 0 {
            return refused(format!(
                "periods_per_year must be a positive int, not {}",
                p.periods_per_year
            ));
        }
        if !(0.0..1.0).contains(&p.tail_fraction) {
            return refused(format!(
                "tail_fraction must be in [0, 1), not {}",
                repr_float(p.tail_fraction)
            ));
        }
        if !(p.risk_free_rate.is_finite() && p.risk_free_rate > -1.0) {
            let message = format!(
                "risk_free_rate must be finite and above -1, not {}",
                repr_float(p.risk_free_rate)
            );
            return refused(message);
        }
        Ok(p)
    }
}
