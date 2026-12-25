//! Building blocks (wequant/analytics/series.py): returns, drawdowns, runs, growth by period.

/// levels[t] / levels[t - 1] - 1 from the second on; NaN for a day without a level and the next.
pub(super) fn simple_returns(levels: &[f64]) -> Vec<f64> {
    levels.windows(2).map(|w| w[1] / w[0] - 1.0).collect()
}

/// 1 - nav / its highest so far: 0 on a new high, and of a nav that is 0 from the first.
pub(super) fn drawdowns(nav: &[f64]) -> Vec<f64> {
    let mut peak = 0.0_f64;
    let drawdown = |&nav: &f64| {
        peak = peak.max(nav);
        if peak > 0.0 { 1.0 - nav / peak } else { 0.0 }
    };
    nav.iter().map(drawdown).collect()
}

/// The largest of values, none of which is NaN or negative; 0 without any.
pub(super) fn largest(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

/// Start and stop (exclusive) of each run of values that are true.
pub(super) fn runs(mask: impl IntoIterator<Item = bool>) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in mask.into_iter().enumerate().filter(|&(_, is)| is) {
        match runs.last_mut() {
            Some((_, stop)) if *stop == i => *stop = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    runs
}

/// The compound return over the days from each of starts to the next; NaN with any of its days'.
pub(super) fn compound(returns: &[f64], starts: &[usize]) -> Vec<f64> {
    let stops = starts.iter().skip(1).copied().chain([returns.len()]);
    let growth = |days: &[f64]| days.iter().map(|r| 1.0 + r).product::<f64>();
    let spans = starts.iter().zip(stops);
    spans
        .map(|(&start, stop)| growth(&returns[start..stop]) - 1.0)
        .collect()
}

/// The yearly return of growing by the factor growth, years being the periods of a year over those it took.
pub(super) fn annualize(growth: f64, years: f64) -> f64 {
    growth.powf(years) - 1.0
}

/// levels scaled to nav on the first day with a level; NaN before it and where there is none.
pub(super) fn relative_levels(levels: &[f64], nav: &[f64]) -> Vec<f64> {
    let base = levels.iter().position(|level| !level.is_nan());
    let scaled = |level: f64| base.map_or(f64::NAN, |base| level / levels[base] * nav[base]);
    levels.iter().map(|&level| scaled(level)).collect()
}

/// growth / benchmark_growth - 1 of growth factors (nav or 1 + return).
pub(super) fn excess(growth: f64, benchmark_growth: f64) -> f64 {
    growth / benchmark_growth - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A period after an account lost everything has no fall of its own: 0, not unknown.
    #[test]
    fn nothing_does_not_fall() {
        assert_eq!(drawdowns(&[0.0, 0.0]), [0.0, 0.0]);
    }
}
