//! Metrics and views of a run, worked out by hand.

use wq_core::account::{Day, Holding, Ledger, Order, Status};
use wq_core::analytics::{
    Amount, DayView, Metric, MetricSpec, PeriodView, Reason, Records, Span, compute_metrics, daily_view, metrics_json,
    period_view,
};
use wq_store::date::parse_iso;

/// A run as records of the market's days.
struct Case {
    dates: Vec<i32>,
    ledger: Ledger,
    benchmark: Option<Vec<f64>>,
    spec: MetricSpec,
}

impl Case {
    fn records(&self) -> Records<'_> {
        Records {
            dates: &self.dates,
            ledger: &self.ledger,
            benchmark: self.benchmark.as_deref(),
        }
    }
}

fn date(text: &str) -> i32 {
    parse_iso(text).unwrap()
}

/// An order of 100 shares worth value, of a stock that traded day_amount.
fn order(row: usize, status: Status, value: f64, day_amount: Option<f64>) -> Order {
    Order {
        row,
        col: 0,
        status,
        side: "buy",
        requested: 100.0,
        shares: 100.0,
        price: Some(value / 100.0),
        value,
        day_amount,
        commission: 0.0,
        stamp_tax: 0.0,
        transfer_fee: 0.0,
        slippage: 0.0,
        reason: None,
    }
}

/// Four days from Thursday 2024-02-01: +10%, -10%, +10% and nothing; the benchmark's +10%, nothing twice and +10%.
fn four_days() -> Case {
    let days = [
        [1000.0, 1000.0, 0.0, 0.0],
        [1100.0, 600.0, 500.0, 0.0],
        [990.0, 720.0, 0.0, 0.0],
        [1089.0, 594.0, 198.0, 0.0],
        [1089.0, 1089.0, 0.0, 0.0],
    ];
    let held = [
        (1, 0, 300.0),
        (1, 1, 200.0),
        (2, 0, 270.0),
        (3, 0, 300.0),
        (3, 1, 195.0),
    ];
    Case {
        dates: ["2024-01-31", "2024-02-01", "2024-02-02", "2024-02-05", "2024-02-06"]
            .map(date)
            .into(),
        ledger: Ledger {
            daily: (days.iter().enumerate())
                .map(|(row, &[equity, cash, bought, sold])| Day {
                    row,
                    equity,
                    cash,
                    bought,
                    sold,
                })
                .collect(),
            positions: held
                .map(|(row, col, value)| Holding {
                    row,
                    col,
                    shares: 100.0,
                    value,
                })
                .into(),
            orders: vec![
                order(1, Status::Filled, 500.0, Some(10_000.0)),
                order(1, Status::Rejected, 0.0, Some(1.0)),
                order(3, Status::Partial, 100.0, Some(1000.0)),
                order(3, Status::Filled, 98.0, None),
            ],
            delisted: Vec::new(),
        },
        benchmark: Some(vec![100.0, 110.0, 110.0, 110.0, 121.0]),
        spec: MetricSpec {
            tail_fraction: 0.25,
            ..MetricSpec::default()
        },
    }
}

/// 242 trading days a year; the days' returns .1, -.1, .1, 0 are .025 on average and vary by the root of .0275 / 3, as
/// what they are over the benchmark's does, 0, -.1, .1, -.1 around -.025.
#[test]
fn every_metric_of_four_days() {
    let run = four_days();
    let (varies, year) = ((0.0275_f64 / 3.0).sqrt(), 242f64.sqrt());
    let float = |x: f64| Ok(Amount::Float(x));
    let expected = [
        ("trading_days", Ok(Amount::Whole(4))),
        ("total_return", float(0.089)),
        ("annual_return", float(1.089_f64.powf(60.5) - 1.0)),
        ("annual_volatility", float(varies * year)),
        ("sharpe", float(0.025 / varies * year)),
        ("annual_return_ex_best", float(0.99_f64.powf(60.5) - 1.0)), // without one of the days of 10%
        ("max_drawdown", float(0.1)),
        ("max_drawdown_peak", Ok(Amount::Date(date("2024-02-01")))),
        ("max_drawdown_trough", Ok(Amount::Date(date("2024-02-02")))),
        ("max_drawdown_recovery", Err(Reason::NotRecovered)), // 1089 is below 1100
        ("max_drawdown_days", Ok(Amount::Whole(3))),
        ("max_days_without_new_high", Ok(Amount::Whole(3))),
        ("win_rate_daily", float(0.5)),
        ("win_rate_weekly", float(0.5)), // 1.1 x .9, then 1.1
        ("win_rate_monthly", float(1.0)),
        ("excess_win_rate_daily", float(0.25)),
        ("excess_win_rate_weekly", float(0.0)), // .99 to 1.1, then 1.1 to 1.1
        ("excess_win_rate_monthly", float(0.0)),
        ("benchmark_missing_days", Ok(Amount::Whole(0))),
        ("tracking_error", float(varies * year)),
        ("information_ratio", float(-0.025 / varies * year)),
        ("turnover", float(242.0 / 4.0 * (250.0 / 1000.0 + 99.0 / 990.0))),
        ("avg_holding_days", float(5.0 / 3.0)), // the second stock was held twice for a day
        ("executable_order_share", float(0.75)),
        ("capacity_max", float(0.1)),
        ("capacity_p95", float(0.0975)), // of .05 and .1
        ("capacity_unknown_fills", Ok(Amount::Whole(1))),
    ];
    let metrics = compute_metrics(&run.records(), &run.spec).unwrap();
    assert_eq!(metrics.len(), expected.len());
    for ((name, metric), (expected_name, value)) in metrics.iter().zip(expected) {
        assert_eq!(*name, expected_name);
        match (metric.value, value) {
            (Ok(Amount::Float(found)), Ok(Amount::Float(expected))) => {
                assert!(
                    (found - expected).abs() <= 1e-12 * (1.0 + expected.abs()),
                    "{name}: {found}, not {expected}"
                );
            }
            (found, expected) => assert_eq!(found, expected, "{name}"),
        }
    }
}

#[test]
fn a_drawdown_that_was_made_up_for_has_its_day() {
    let run = run_of(&[100.0, 120.0, 90.0, 120.0, 130.0]);
    for (name, expected) in [
        ("max_drawdown", Amount::Float(0.25)),
        ("max_drawdown_peak", Amount::Date(date("2024-01-31"))),
        ("max_drawdown_trough", Amount::Date(date("2024-02-01"))),
        ("max_drawdown_recovery", Amount::Date(date("2024-02-02"))),
        ("max_drawdown_days", Amount::Whole(1)),
    ] {
        assert_eq!(metric(&run, name), Ok(expected), "{name}");
    }
}

#[test]
fn the_days_and_the_months_of_four_days() {
    let run = four_days();
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    let days = daily_view(&run.records()).unwrap();
    let DayView {
        date: on,
        positions,
        invested,
        nav,
        benchmark,
        benchmark_nav,
        excess,
        drawdown,
        exposure,
        ..
    } = days[3];
    assert_eq!(
        (days.len(), on, positions, invested, benchmark),
        (5, date("2024-02-05"), 2, 495.0, Some(110.0))
    );
    assert!(close(nav, 1.089) && close(benchmark_nav.unwrap(), 1.1) && close(excess.unwrap(), -0.01));
    assert!(close(drawdown, 0.01) && close(exposure, 495.0 / 1089.0));
    for (span, name) in [(Span::Month, "2024-02"), (Span::Year, "2024")] {
        let view = period_view(&run.records(), span).unwrap();
        let [
            PeriodView {
                period,
                growth,
                benchmark_growth,
                excess,
                max_drawdown,
            },
        ] = &view[..]
        else {
            panic!("{view:?}")
        };
        assert_eq!(period, name);
        assert!(close(*growth, 0.089) && close(benchmark_growth.unwrap(), 0.21));
        assert!(close(excess.unwrap(), -0.1) && close(*max_drawdown, 0.1));
    }
}

/// The text a run's record keeps: a whole number, a fraction, a day and what has no value.
#[test]
fn metrics_are_written_with_their_units_and_reasons() {
    let run = run_of(&[100.0, 150.0, 75.0]);
    let kept = [
        "trading_days",
        "total_return",
        "max_drawdown_trough",
        "max_drawdown_recovery",
    ];
    let mut metrics = compute_metrics(&run.records(), &run.spec).unwrap();
    metrics.retain(|(name, _)| kept.contains(name));
    let text = r#"{
 "version": 2,
 "spec": {
  "periods_per_year": 242,
  "risk_free_rate": 0.0,
  "tail_fraction": 0.05
 },
 "metrics": {
  "trading_days": {
   "value": 2,
   "unit": "days"
  },
  "total_return": {
   "value": -0.25,
   "unit": "fraction"
  },
  "max_drawdown_trough": {
   "value": "2024-02-01",
   "unit": "date"
  },
  "max_drawdown_recovery": {
   "value": null,
   "unit": "date",
   "reason": "not_recovered"
  }
 }
}
"#;
    assert_eq!(metrics_json(&metrics, &run.spec), text);
}

/// A run whose base day is 2024-01-30, over the end of a month: equity day by day, nothing held.
fn run_of(equity: &[f64]) -> Case {
    let first = parse_iso("2024-01-30").unwrap();
    let day = |(row, &equity): (usize, &f64)| Day {
        row,
        equity,
        cash: equity,
        bought: 0.0,
        sold: 0.0,
    };
    Case {
        dates: (first..).take(equity.len()).collect(),
        ledger: Ledger {
            daily: equity.iter().enumerate().map(day).collect(),
            ..Ledger::default()
        },
        benchmark: None,
        spec: MetricSpec::default(),
    }
}

fn metric(case: &Case, name: &str) -> Result<Amount, Reason> {
    let metrics = compute_metrics(&case.records(), &case.spec).unwrap();
    let found: Option<&(_, Metric)> = metrics.iter().find(|(found, _)| *found == name);
    found.unwrap().1.value
}

/// An account that lost everything has a result, where Python fails: -100% in all and a year, and every later day
/// returns and turns over 0.
#[test]
fn an_account_worth_nothing_has_lost_everything_and_stays_there() {
    let mut lost = run_of(&[100.0, 50.0, 0.0, 0.0, 0.0]);
    lost.ledger.daily[2].sold = 50.0;
    let day = |text| Ok(Amount::Date(parse_iso(text).unwrap()));
    for (name, expected) in [
        ("total_return", Ok(Amount::Float(-1.0))),
        ("annual_return", Ok(Amount::Float(-1.0))),
        ("max_drawdown", Ok(Amount::Float(1.0))),
        ("max_drawdown_trough", day("2024-02-01")),
        ("max_drawdown_recovery", Err(Reason::NotRecovered)),
        ("win_rate_daily", Ok(Amount::Float(0.0))),
        ("turnover", Ok(Amount::Float(242.0 / 4.0 * 0.5))),
    ] {
        assert_eq!(metric(&lost, name), expected, "{name}");
    }
    let days = daily_view(&lost.records()).unwrap();
    let shown = |view: fn(&wq_core::analytics::DayView) -> f64| days.iter().map(view).collect::<Vec<f64>>();
    assert_eq!(shown(|day| day.nav), [1.0, 0.5, 0.0, 0.0, 0.0]);
    assert_eq!(shown(|day| day.drawdown), [0.0, 0.5, 1.0, 1.0, 1.0]);
    assert_eq!(shown(|day| day.exposure), [0.0; 5]);
    let months = period_view(&lost.records(), Span::Month).unwrap();
    let growth: Vec<(&str, f64)> = months.iter().map(|m| (m.period.as_str(), m.growth)).collect();
    assert_eq!(growth, [("2024-01", -0.5), ("2024-02", -1.0)]);
}

/// A benchmark whose first close comes after an account lost everything is drawn at 0: nothing exceeds it.
#[test]
fn a_benchmark_from_after_the_loss_has_no_excess() {
    let mut lost = run_of(&[100.0, 0.0, 0.0]);
    lost.benchmark = Some(vec![f64::NAN, 10.0, 11.0]);
    let days = daily_view(&lost.records()).unwrap();
    let drawn: Vec<_> = days.iter().map(|day| (day.benchmark_nav, day.excess)).collect();
    assert_eq!(drawn, [(None, None), (Some(0.0), None), (Some(0.0), None)]);
}

/// A yearly return no float holds has no value and says so, where Python fails; the others keep theirs.
#[test]
fn a_return_beyond_a_float_is_too_large() {
    let risen = run_of(&[100.0, 2000.0]);
    assert_eq!(metric(&risen, "annual_return"), Err(Reason::TooLarge));
    assert_eq!(metric(&risen, "total_return"), Ok(Amount::Float(19.0)));
}

/// Steady growth has no volatility: what float rounding leaves of it is none.
#[test]
fn steady_growth_has_no_volatility() {
    let grown: Vec<f64> = (0..30).map(|day| 100.0 * 1.01_f64.powi(day)).collect();
    let steady = run_of(&grown);
    assert_eq!(metric(&steady, "annual_volatility"), Ok(Amount::Float(0.0)));
    assert_eq!(metric(&steady, "sharpe"), Err(Reason::ZeroVolatility));
}

/// 0.29 of 100 run days are 29, though 0.29 * 100 is below 29 as a float: without its 29 days of gain a run that is
/// flat otherwise has gained nothing.
#[test]
fn the_share_of_best_days_is_rounded_before_it_is_counted() {
    let equity = |day: usize| 128.0 * 2.0_f64.powi(day.min(29) as i32);
    let mut run = run_of(&(0..=100).map(equity).collect::<Vec<f64>>());
    run.spec.tail_fraction = 0.29;
    assert_eq!(metric(&run, "annual_return_ex_best"), Ok(Amount::Float(0.0)));
}

/// A fill on a day whose traded amount is 0 has no known share of it.
#[test]
fn a_fill_without_a_traded_amount_counts_as_unknown() {
    let mut run = run_of(&[100.0, 100.0]);
    run.ledger.orders = vec![order(1, Status::Filled, 100.0, Some(0.0))];
    assert_eq!(metric(&run, "capacity_max"), Err(Reason::NoDayAmounts));
    assert_eq!(metric(&run, "capacity_unknown_fills"), Ok(Amount::Whole(1)));
}

/// Records that are no run's are refused with what is wrong, never measured.
#[test]
fn records_that_are_no_run_s_are_refused() {
    let good = || run_of(&[100.0, 101.0, 102.0]);
    let held = |row| Holding {
        row,
        col: 0,
        shares: 1.0,
        value: 1.0,
    };
    type Spoil = fn(&mut Case);
    let broken: [(&str, Spoil); 9] = [
        ("no run day", |run| run.ledger.daily.truncate(1)),
        ("a day left out", |run| run.ledger.daily[2].row = 3),
        ("a day beyond the market's", |run| run.dates.truncate(2)),
        ("nothing to begin with", |run| run.ledger.daily[0].equity = 0.0),
        ("a debt", |run| run.ledger.daily[2].equity = -1.0),
        ("an unknown equity", |run| run.ledger.daily[1].equity = f64::NAN),
        ("too few closes", |run| run.benchmark = Some(vec![1.0; 2])),
        ("a close of 0", |run| run.benchmark = Some(vec![1.0, 0.0, 1.0])),
        ("an infinite close", |run| {
            run.benchmark = Some(vec![1.0, f64::INFINITY, 1.0])
        }),
    ];
    let measured = |run: &Case| compute_metrics(&run.records(), &run.spec);
    assert!(measured(&good()).is_ok());
    for (what, spoil) in broken {
        let mut run = good();
        spoil(&mut run);
        assert!(measured(&run).is_err(), "{what}");
    }
    for (row, valid) in [(0, false), (1, true), (2, true), (3, false)] {
        let mut run = good();
        run.ledger.positions = vec![held(row)];
        assert_eq!(measured(&run).is_ok(), valid, "a holding on row {row}");
    }
}
