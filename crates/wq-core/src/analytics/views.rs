//! A run's day and period views (wequant/analytics/views.py): what a report or a chart shows, from the definitions the
//! metrics use.

use wq_store::date::civil_from_days;

use crate::account::Day;
use crate::analytics::records::{BadRecords, Records, Series};
use crate::analytics::series::{compound, drawdowns, excess, largest, relative_levels};

/// A day of a run, the base day first, at its close. None is a benchmark without a close that day or before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayView {
    pub date: i32,
    pub equity: f64,
    pub cash: f64,
    pub bought: f64,
    pub sold: f64,
    pub benchmark: Option<f64>,
    /// How many stocks are held.
    pub positions: usize,
    /// What they are worth.
    pub invested: f64,
    pub nav: f64,
    /// The benchmark scaled to nav on its first day with a close.
    pub benchmark_nav: Option<f64>,
    pub excess: Option<f64>,
    pub drawdown: f64,
    /// The share of equity held in stocks.
    pub exposure: f64,
}

/// A period's rows are of a year or of a month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Year,
    Month,
}

impl Span {
    /// The period day falls in: 2024, or 2024-05.
    fn label(self, day: i32) -> String {
        let (year, month, _) = civil_from_days(day);
        match self {
            Span::Year => format!("{year:04}"),
            Span::Month => format!("{year:04}-{month:02}"),
        }
    }
}

/// A year or month of a run's days, not annualised.
#[derive(Clone, Debug, PartialEq)]
pub struct PeriodView {
    pub period: String,
    /// The compound return.
    pub growth: f64,
    /// None when one of the closes it needs is missing, and without a benchmark.
    pub benchmark_growth: Option<f64>,
    pub excess: Option<f64>,
    /// The largest drawdown from the previous period's last nav (the base day's for the first).
    pub max_drawdown: f64,
}

/// One row per day of the run.
pub fn daily_view(run: &Records<'_>) -> Result<Vec<DayView>, BadRecords> {
    let nav = Series::of(run)?.nav;
    let days = &run.ledger.daily;
    let mut held = vec![(0, Total::default()); days.len()];
    for holding in &run.ledger.positions {
        let (count, invested) = &mut held[holding.row - days[0].row];
        *count += 1;
        invested.add(holding.value);
    }
    let benchmark = run
        .benchmark
        .map_or_else(|| vec![f64::NAN; days.len()], <[f64]>::to_vec);
    let relative = relative_levels(&benchmark, &nav);
    let depths = drawdowns(&nav);
    let view = |(i, day): (usize, &Day)| {
        let (positions, invested) = (held[i].0, held[i].1.sum);
        DayView {
            date: run.dates[day.row],
            equity: day.equity,
            cash: day.cash,
            bought: day.bought,
            sold: day.sold,
            benchmark: known(benchmark[i]),
            positions,
            invested,
            nav: nav[i],
            benchmark_nav: known(relative[i]),
            excess: known(excess(nav[i], relative[i])),
            drawdown: depths[i],
            exposure: if day.equity > 0.0 { invested / day.equity } else { 0.0 },
        }
    };
    Ok(days.iter().enumerate().map(view).collect())
}

/// One row per year or month of the run's days after the base day.
pub fn period_view(run: &Records<'_>, span: Span) -> Result<Vec<PeriodView>, BadRecords> {
    let series = Series::of(run)?;
    let labels: Vec<String> = series.dates[1..].iter().map(|&day| span.label(day)).collect();
    let starts: Vec<usize> = (0..labels.len())
        .filter(|&i| i == 0 || labels[i] != labels[i - 1])
        .collect();
    let own = compound(&series.returns, &starts);
    let benchmark = match &series.benchmark_returns {
        Some(returns) => compound(returns, &starts),
        None => vec![f64::NAN; starts.len()],
    };
    let stops = starts.iter().skip(1).copied().chain([labels.len()]);
    let rows = starts.iter().zip(stops).enumerate();
    Ok(rows
        .map(|(i, (&start, stop))| PeriodView {
            period: labels[start].clone(),
            growth: own[i],
            benchmark_growth: known(benchmark[i]),
            excess: known(excess(1.0 + own[i], 1.0 + benchmark[i])),
            max_drawdown: largest(&drawdowns(&series.nav[start..=stop])),
        })
        .collect())
}

fn known(value: f64) -> Option<f64> {
    (!value.is_nan()).then_some(value)
}

/// A sum that carries what each addition rounds off (Kahan's), in the order of the rows, as polars adds a group's.
/// polars adds a larger table in blocks, so there Python's own last bit depends on the machine; this one never does.
#[derive(Clone, Copy, Default)]
struct Total {
    sum: f64,
    excess: f64,
}

impl Total {
    fn add(&mut self, value: f64) {
        let term = value - self.excess;
        let sum = self.sum + term;
        self.excess = (sum - self.sum) - term;
        self.sum = sum;
    }
}
