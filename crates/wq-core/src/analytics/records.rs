//! What a run hands to its metrics and views (wequant/analytics/inputs.py), checked and turned into day series.

use std::fmt;

use crate::account::Ledger;
use crate::analytics::series::simple_returns;

/// A run's records as its metrics and views read them.
#[derive(Clone, Copy, Debug)]
pub struct Records<'a> {
    /// The market's trading days; the ledger's rows are rows of it.
    pub dates: &'a [i32],
    pub ledger: &'a Ledger,
    /// The benchmark's close on each day of the ledger, NaN where it has none; None for a run without a benchmark.
    pub benchmark: Option<&'a [f64]>,
}

impl Records<'_> {
    /// The records are a run's: a base day and at least one run day, one after the other, holdings on run days only,
    /// and levels a return can be read from.
    pub fn check(&self) -> Result<(), BadRecords> {
        let days = &self.ledger.daily;
        let [first, .., last] = days.as_slice() else {
            return Err(BadRecords("a run needs its base day and at least one run day"));
        };
        let mut expected = first.row..self.dates.len();
        let positive = |level: f64| level.is_finite() && level > 0.0;
        let rules = [
            (
                days.iter().all(|day| expected.next() == Some(day.row)),
                "a run's days must be trading days that follow each other",
            ),
            (
                positive(first.equity) && days.iter().all(|day| day.equity.is_finite() && day.equity >= 0.0),
                "a run's equity must start above 0 and stay finite and at least 0",
            ),
            (
                self.benchmark.is_none_or(|levels| levels.len() == days.len()),
                "a benchmark needs a close or NaN for each of the run's days",
            ),
            (
                self.benchmark
                    .is_none_or(|levels| levels.iter().all(|&level| level.is_nan() || positive(level))),
                "a benchmark's closes must be finite and above 0",
            ),
            (
                self.ledger
                    .positions
                    .iter()
                    .all(|held| held.row > first.row && held.row <= last.row),
                "holdings are of a run's days after its base day",
            ),
        ];
        match rules.iter().find(|(holds, _)| !holds) {
            Some((_, broken)) => Err(BadRecords(broken)),
            None => Ok(()),
        }
    }
}

/// Records that are no run's: why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadRecords(pub &'static str);

impl fmt::Display for BadRecords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for BadRecords {}

/// Day series of a run: dates and nav from the base day, the rest per run day.
pub(super) struct Series {
    pub dates: Vec<i32>,
    /// equity / initial capital.
    pub nav: Vec<f64>,
    pub returns: Vec<f64>,
    /// NaN where either day has no benchmark close.
    pub benchmark_returns: Option<Vec<f64>>,
    /// (bought + sold) / (2 × the day before's equity).
    pub turnover: Vec<f64>,
}

impl Series {
    /// From the day the equity is 0 on, which fails Python, nothing is earned or traded: returns and turnover are 0.
    pub fn of(run: &Records<'_>) -> Result<Series, BadRecords> {
        run.check()?;
        let days = &run.ledger.daily;
        let equity: Vec<f64> = days.iter().map(|day| day.equity).collect();
        let per_day = |of: fn(f64, f64) -> f64, amounts: &[f64]| -> Vec<f64> {
            let share = |(&before, &amount)| if before > 0.0 { of(amount, before) } else { 0.0 };
            equity.iter().zip(amounts).map(share).collect()
        };
        let traded: Vec<f64> = days[1..].iter().map(|day| day.bought + day.sold).collect();
        Ok(Series {
            dates: days.iter().map(|day| run.dates[day.row]).collect(),
            nav: equity.iter().map(|value| value / equity[0]).collect(),
            returns: per_day(|value, before| value / before - 1.0, &equity[1..]),
            benchmark_returns: run.benchmark.map(simple_returns),
            turnover: per_day(|traded, before| traded / (2.0 * before), &traded),
        })
    }

    /// How many run days there are.
    pub fn days(&self) -> usize {
        self.returns.len()
    }
}
