//! Metrics and views of a run: the same as Python's on its accounts (tools/diff/account_fixtures.py), and what the App
//! answers where Python fails.

use serde_json::Value as Json;
use wq_core::account::{Day, Holding, Ledger, Order, Reason as Why, Status};
use wq_core::analytics::{
    Amount, Metric, MetricSpec, Reason, Records, Span, compute_metrics, daily_view, metrics_json, period_view,
};
use wq_store::date::parse_iso;

use crate::runs::{bits, float, floats, index, plain, read};

// ------------------------------------------------------------ Python's accounts

/// A run of the fixture as records of the market's days.
struct Case {
    dates: Vec<i32>,
    ledger: Ledger,
    benchmark: Option<Vec<f64>>,
    spec: MetricSpec,
}

impl Case {
    fn read(found: &Json) -> Case {
        let table = |name: &str| found["ledger"][name].as_array().unwrap().iter();
        let days = found["dates"].as_array().unwrap().iter();
        Case {
            dates: days.map(|day| i32::try_from(day.as_i64().unwrap()).unwrap()).collect(),
            ledger: Ledger {
                daily: table("daily").map(day).collect(),
                positions: table("positions").map(holding).collect(),
                orders: table("orders").map(order).collect(),
                delisted: Vec::new(),
            },
            benchmark: found["benchmark"].is_array().then(|| floats(&found["benchmark"])),
            spec: MetricSpec {
                periods_per_year: found["spec"][0].as_i64().unwrap().into(),
                risk_free_rate: float(&found["spec"][1]),
                tail_fraction: float(&found["spec"][2]),
            },
        }
    }

    fn records(&self) -> Records<'_> {
        Records {
            dates: &self.dates,
            ledger: &self.ledger,
            benchmark: self.benchmark.as_deref(),
        }
    }
}

fn day(row: &Json) -> Day {
    Day {
        row: index(&row[0]),
        equity: float(&row[1]),
        cash: float(&row[2]),
        bought: float(&row[3]),
        sold: float(&row[4]),
    }
}

fn holding(row: &Json) -> Holding {
    Holding {
        row: index(&row[0]),
        col: index(&row[1]),
        shares: float(&row[2]),
        value: float(&row[3]),
    }
}

/// date, code, status, side, requested, shares, price, value, day_amount, commission, stamp_tax, transfer_fee,
/// slippage, reason.
fn order(row: &Json) -> Order {
    let known = |cell: &Json| (!cell.is_null()).then(|| float(cell));
    let status = [Status::Filled, Status::Partial, Status::Rejected];
    let forced = [Why::DelistWriteDown, Why::DelistExit];
    Order {
        row: index(&row[0]),
        col: index(&row[1]),
        status: status.into_iter().find(|status| row[2] == status.name()).unwrap(),
        side: if row[3] == "buy" { "buy" } else { "sell" },
        requested: float(&row[4]),
        shares: float(&row[5]),
        price: known(&row[6]),
        value: float(&row[7]),
        day_amount: known(&row[8]),
        commission: float(&row[9]),
        stamp_tax: float(&row[10]),
        transfer_fee: float(&row[11]),
        slippage: float(&row[12]),
        reason: forced.into_iter().find(|reason| row[13] == reason.name()),
    }
}

fn row(cells: impl IntoIterator<Item = Json>) -> Json {
    cells.into_iter().collect()
}

fn known(value: Option<f64>) -> Json {
    value.map_or(Json::Null, bits)
}

fn days_of(records: &Records<'_>) -> Json {
    let view = daily_view(records).unwrap();
    let rows = view.iter().map(|day| {
        let amounts = [day.equity, day.cash, day.bought, day.sold].map(bits);
        let shares = [day.drawdown, day.exposure].map(bits);
        let mut cells = vec![day.date.into()];
        cells.extend(amounts);
        cells.extend([
            known(day.benchmark),
            day.positions.into(),
            bits(day.invested),
            bits(day.nav),
        ]);
        cells.extend([known(day.benchmark_nav), known(day.excess)]);
        cells.extend(shares);
        row(cells)
    });
    rows.collect()
}

fn periods_of(records: &Records<'_>, span: Span) -> Json {
    let view = period_view(records, span).unwrap();
    let rows = view.into_iter().map(|period| {
        row([
            period.period.into(),
            bits(period.growth),
            known(period.benchmark_growth),
            known(period.excess),
            bits(period.max_drawdown),
        ])
    });
    rows.collect()
}

/// The metrics.json text, byte for byte.
#[test]
fn metrics_json_is_python_s() {
    for found in read("metrics.json")["runs"].as_array().unwrap() {
        let case = Case::read(found);
        let metrics = compute_metrics(&case.records(), &case.spec).unwrap();
        let (text, python) = (metrics_json(&metrics, &case.spec), found["metrics"].as_str().unwrap());
        let differ = text.lines().zip(python.lines()).find(|(a, b)| a != b);
        assert!(text == python, "{}: {differ:?}", found["name"]);
    }
}

/// The day, year and month views, bit for bit.
#[test]
fn the_views_are_python_s() {
    for found in read("metrics.json")["runs"].as_array().unwrap() {
        let case = Case::read(found);
        let views = [
            ("days", days_of(&case.records())),
            ("years", periods_of(&case.records(), Span::Year)),
            ("months", periods_of(&case.records(), Span::Month)),
        ];
        for (name, view) in views {
            assert!(view == plain(&found[name]), "{}: {name}", found["name"]);
        }
    }
}

// ------------------------------------------------------------ worked by hand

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
    run.ledger.orders = vec![Order {
        row: 1,
        col: 0,
        status: Status::Filled,
        side: "buy",
        requested: 100.0,
        shares: 100.0,
        price: Some(1.0),
        value: 100.0,
        day_amount: Some(0.0),
        commission: 0.0,
        stamp_tax: 0.0,
        transfer_fee: 0.0,
        slippage: 0.0,
        reason: None,
    }];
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
