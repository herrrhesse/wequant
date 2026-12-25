//! Every run metric, defined once (wequant/analytics/metrics.py).

use std::collections::BTreeMap;

use crate::account::{Holding, Order, Status};
use crate::analytics::metric::{Metric, Metrics, Reason, Unit};
use crate::analytics::records::{BadRecords, Records, Series};
use crate::analytics::series::{annualize, compound, drawdowns, largest, runs};
use crate::analytics::spec::MetricSpec;
use crate::numpy::sum;
use crate::panel::{Period, starts};
use crate::strategy::form::Int;

/// Return gaps and stds up to this are float rounding: V_t / V_{t-1} - 1 is off by ~1e-16.
const ROUNDING: f64 = 1e-12;

/// The win rates' names, and the periods they compound returns over.
const WIN_RATES: [(&str, &str, Option<Period>); 3] = [
    ("win_rate_daily", "excess_win_rate_daily", None),
    ("win_rate_weekly", "excess_win_rate_weekly", Some(Period::Week)),
    ("win_rate_monthly", "excess_win_rate_monthly", Some(Period::Month)),
];

/// Every metric of one run, in definition order.
pub fn compute_metrics(run: &Records<'_>, spec: &MetricSpec) -> Result<Metrics, BadRecords> {
    let series = Series::of(run)?;
    let orders: Vec<&Order> = run.ledger.orders.iter().filter(|order| !order.forced()).collect();
    let mut metrics = return_metrics(&series, spec);
    metrics.extend(drawdown_metrics(&series));
    metrics.extend(win_rates(&series));
    metrics.extend(benchmark_metrics(&series, spec));
    metrics.push(("turnover", turnover(&series, spec)));
    metrics.push(("avg_holding_days", avg_holding_days(&run.ledger.positions)));
    metrics.push(("executable_order_share", executable_order_share(&orders)));
    metrics.extend(capacity(&orders));
    Ok(metrics)
}

/// Total and annual return, annual volatility, Sharpe and the annual return without the best days.
fn return_metrics(s: &Series, spec: &MetricSpec) -> Metrics {
    let k = &spec.periods_per_year;
    let growth = s.nav[s.days()];
    let annual = |growth| Metric::float(Unit::Fraction, annualize(growth, k.over(s.days())));
    let daily_rate = (1.0 + spec.risk_free_rate).powf(k.reciprocal()) - 1.0;
    let too_short = Metric::none(Unit::Fraction, Reason::TooFewPeriods);
    vec![
        ("trading_days", Metric::whole(Unit::Days, s.days())),
        ("total_return", Metric::float(Unit::Fraction, growth - 1.0)),
        ("annual_return", annual(growth)),
        ("annual_volatility", annual_std(&s.returns, k, Reason::TooFewPeriods)),
        ("sharpe", sharpe(&s.returns, daily_rate, k, Reason::TooFewPeriods)),
        (
            "annual_return_ex_best",
            growth_without_best(&s.returns, spec.tail_fraction).map_or(too_short, annual),
        ),
    ]
}

/// The deepest drawdown from the initial capital on, its dates and length, and the longest stretch below a high.
fn drawdown_metrics(s: &Series) -> Metrics {
    let depths = drawdowns(&s.nav);
    let episodes = runs(depths.iter().map(|&depth| depth > 0.0));
    let deepest = largest(&depths);
    let length = |&(start, stop): &(usize, usize)| stop - start;
    let trough = depths.iter().position(|&depth| depth == deepest).unwrap_or(0);
    let worst = episodes.iter().find(|(start, stop)| (*start..*stop).contains(&trough));
    let [peak, low, back] = match worst {
        Some(&(start, stop)) => {
            let recovered = s.dates.get(stop).map(|&day| Metric::date(day));
            let not_recovered = Metric::none(Unit::Date, Reason::NotRecovered);
            [
                Metric::date(s.dates[start - 1]),
                Metric::date(s.dates[trough]),
                recovered.unwrap_or(not_recovered),
            ]
        }
        None => [Metric::none(Unit::Date, Reason::NoDrawdown); 3],
    };
    let longest = episodes.iter().map(length).max().unwrap_or(0);
    vec![
        ("max_drawdown", Metric::float(Unit::Fraction, deepest)),
        ("max_drawdown_peak", peak),
        ("max_drawdown_trough", low),
        ("max_drawdown_recovery", back),
        ("max_drawdown_days", Metric::whole(Unit::Days, worst.map_or(0, length))),
        ("max_days_without_new_high", Metric::whole(Unit::Days, longest)),
    ]
}

/// Share of days, weeks and months with a gain, then with a gain over the benchmark.
fn win_rates(s: &Series) -> Metrics {
    let days = &s.dates[1..];
    let per_period = |returns: &[f64], period: Option<Period>| match period {
        Some(period) => compound(returns, &starts(days, period)),
        None => returns.to_vec(),
    };
    let own = |(name, _, period)| {
        let returns = per_period(&s.returns, period);
        (name, win_rate(&returns, &vec![0.0; returns.len()]))
    };
    let over_benchmark = |(_, name, period)| {
        let rate = match &s.benchmark_returns {
            Some(benchmark) => win_rate(&per_period(&s.returns, period), &per_period(benchmark, period)),
            None => Metric::none(Unit::Fraction, Reason::NoBenchmark),
        };
        (name, rate)
    };
    WIN_RATES
        .into_iter()
        .map(own)
        .chain(WIN_RATES.into_iter().map(over_benchmark))
        .collect()
}

/// Run days without a benchmark return, tracking error and information ratio.
fn benchmark_metrics(s: &Series, spec: &MetricSpec) -> Metrics {
    let (missing, error, ratio) = match &s.benchmark_returns {
        Some(benchmark) => {
            let paired = s.returns.iter().zip(benchmark).filter(|(_, b)| b.is_finite());
            let active: Vec<f64> = paired.map(|(r, b)| r - b).collect();
            let (k, short) = (&spec.periods_per_year, Reason::TooFewBenchmarkDays);
            (
                Metric::whole(Unit::Days, s.days() - active.len()),
                annual_std(&active, k, short),
                sharpe(&active, 0.0, k, short),
            )
        }
        None => (
            Metric::none(Unit::Days, Reason::NoBenchmark),
            Metric::none(Unit::Fraction, Reason::NoBenchmark),
            Metric::none(Unit::Ratio, Reason::NoBenchmark),
        ),
    };
    vec![
        ("benchmark_missing_days", missing),
        ("tracking_error", error),
        ("information_ratio", ratio),
    ]
}

/// Annualized one-way turnover: the yearly average of (bought + sold) / 2 over the previous day's equity.
fn turnover(s: &Series, spec: &MetricSpec) -> Metric {
    Metric::float(Unit::Fraction, spec.periods_per_year.over(s.days()) * sum(&s.turnover))
}

/// Held days per holding episode, an episode being a stock's run of consecutive held days.
fn avg_holding_days(positions: &[Holding]) -> Metric {
    let mut latest = BTreeMap::new();
    let mut begins = |held: &Holding| latest.insert(held.col, held.row).is_none_or(|row| row + 1 != held.row);
    let episodes = positions.iter().filter(|held| begins(held)).count();
    if episodes == 0 {
        return Metric::none(Unit::Days, Reason::NeverHeld);
    }
    Metric::float(Unit::Days, positions.len() as f64 / episodes as f64)
}

/// Share of rebalance orders that were filled in full or in part.
fn executable_order_share(orders: &[&Order]) -> Metric {
    if orders.is_empty() {
        return Metric::none(Unit::Fraction, Reason::NoRebalanceOrders);
    }
    Metric::float(Unit::Fraction, share(orders.iter().map(|order| executed(order))))
}

/// Each fill's value over its stock's traded amount that day: max, 95th percentile, fills of unknown amount. An amount
/// of 0 is unknown too.
fn capacity(orders: &[&Order]) -> Metrics {
    let fills: Vec<&Order> = orders.iter().copied().filter(|order| executed(order)).collect();
    let share = |order: &&Order| order.day_amount.filter(|&a| a > 0.0).map(|a| order.value / a);
    let mut shares: Vec<f64> = fills.iter().filter_map(share).collect();
    shares.sort_by(f64::total_cmp);
    let unknown = fills.len() - shares.len();
    let [top, p95] = if shares.is_empty() {
        let why = if unknown > 0 {
            Reason::NoDayAmounts
        } else {
            Reason::NoFills
        };
        [Metric::none(Unit::Fraction, why); 2]
    } else {
        [largest(&shares), percentile(&shares, 0.95)].map(|share| Metric::float(Unit::Fraction, share))
    };
    vec![
        ("capacity_max", top),
        ("capacity_p95", p95),
        ("capacity_unknown_fills", Metric::whole(Unit::Count, unknown)),
    ]
}

fn executed(order: &Order) -> bool {
    order.status != Status::Rejected
}

fn annual_std(x: &[f64], k: &Int, short: Reason) -> Metric {
    match std(x) {
        Some(std) => Metric::float(Unit::Fraction, std * k.as_f64().sqrt()),
        None => Metric::none(Unit::Fraction, short),
    }
}

/// The mean of x over hurdle in units of its standard deviation, a year's.
fn sharpe(x: &[f64], hurdle: f64, k: &Int, short: Reason) -> Metric {
    match std(x) {
        None => Metric::none(Unit::Ratio, short),
        Some(0.0) => Metric::none(Unit::Ratio, Reason::ZeroVolatility),
        Some(std) => {
            let over: Vec<f64> = x.iter().map(|r| r - hurdle).collect();
            Metric::float(Unit::Ratio, mean(&over) / std * k.as_f64().sqrt())
        }
    }
}

fn mean(x: &[f64]) -> f64 {
    sum(x) / x.len() as f64
}

/// Sample standard deviation, 0.0 when it is only float rounding; None of fewer than two values.
fn std(x: &[f64]) -> Option<f64> {
    if x.len() < 2 {
        return None;
    }
    let mean = mean(x);
    let squares: Vec<f64> = x.iter().map(|v| (v - mean) * (v - mean)).collect();
    let std = (sum(&squares) / (x.len() - 1) as f64).sqrt();
    Some(if std > ROUNDING { std } else { 0.0 })
}

/// The growth over the days without the share tail of best ones; None when that is no day.
fn growth_without_best(returns: &[f64], tail: f64) -> Option<f64> {
    let dropped = format!("{:.9}", tail * returns.len() as f64); // 0.29 * 100 is 28.999999999999996
    let dropped = dropped.parse::<f64>().expect("a number").floor() as usize;
    if dropped == 0 {
        return None;
    }
    let mut kept = returns.to_vec();
    kept.sort_by(f64::total_cmp);
    kept.truncate(returns.len() - dropped);
    Some(kept.iter().map(|r| 1.0 + r).product())
}

/// Share of the periods whose return exceeds the hurdle's; a period without either does not count.
fn win_rate(returns: &[f64], hurdles: &[f64]) -> Metric {
    let gaps = returns.iter().zip(hurdles).map(|(r, hurdle)| r - hurdle);
    let gaps: Vec<f64> = gaps.filter(|gap| gap.is_finite()).collect();
    if gaps.is_empty() {
        return Metric::none(Unit::Fraction, Reason::NoPeriods);
    }
    Metric::float(Unit::Fraction, share(gaps.iter().map(|&gap| gap > ROUNDING)))
}

/// The share of flags, at least one, that are true.
fn share(flags: impl ExactSizeIterator<Item = bool>) -> f64 {
    let n = flags.len();
    flags.filter(|&flag| flag).count() as f64 / n as f64
}

/// np.percentile(sorted, 100 * q): linear between the two order statistics around it, from the nearer one.
fn percentile(sorted: &[f64], q: f64) -> f64 {
    let last = sorted.len() - 1;
    let at = last as f64 * q;
    let below = (at.floor() as usize).min(last);
    let (low, high) = (sorted[below], sorted[(below + 1).min(last)]);
    let weight = at - below as f64;
    if weight < 0.5 {
        low + (high - low) * weight
    } else {
        high - (high - low) * (1.0 - weight)
    }
}
