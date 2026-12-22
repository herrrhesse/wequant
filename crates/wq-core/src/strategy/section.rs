//! What a strategy makes of a cross-section (wequant/strategy/section.py); here, its factors' weight shares.

use crate::strategy::strategy::Strategy;

/// Each enabled factor's weight / the enabled factors' total weight, in factor order: its share of the score.
pub fn weight_shares(strategy: &Strategy) -> Vec<(String, f64)> {
    let enabled: Vec<_> = strategy.factors.iter().filter(|f| f.enabled).collect();
    let total = py_sum(enabled.iter().map(|f| f.weight));
    enabled.iter().map(|f| (f.name.clone(), f.weight / total)).collect()
}

/// sum() of floats as CPython 3.12 adds them: 0 + the first, then Neumaier's compensated sum of the rest, the
/// compensation added at the end when it is finite and not zero.
pub fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values = values.into_iter();
    let Some(first) = values.next() else {
        return 0.0;
    };
    let (mut sum, mut compensation) = (0.0 + first, 0.0);
    for x in values {
        let t = sum + x;
        compensation += if sum.abs() >= x.abs() {
            (sum - t) + x
        } else {
            (x - t) + sum
        };
        sum = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        sum += compensation;
    }
    sum
}
