//! Backtests (wq_core::backtest) on small markets written here: choices and runs worked out by hand, and what must hold
//! of any run on a made-up market of a year.

#[path = "../common/mod.rs"]
mod common;

mod choices;
mod decisions;
mod rules;
mod timing;
mod told;
mod whole;

use wq_core::account::{Execution, Market};
use wq_core::backtest::Backtest;
use wq_core::backtest::engine::{Inputs, Outcome, RunError, run};
use wq_core::expr::Expr;
use wq_core::strategy::{
    Condition, Evaluated, Factor, Int, MarketCondition, Section, Sourced, Strategy, Verdict, cross_section,
};
use wq_kernels::ndarray::Array2;
use wq_store::date::{iso, parse_iso};

use crate::common::market::Grids;

const NAN: f64 = f64::NAN;
const INF: f64 = f64::INFINITY;
const CODES: [&str; 5] = ["600001.SH", "600002.SH", "600003.SH", "600004.SH", "600005.SH"];

/// Without commission and slippage; transfer fee and stamp tax are the rules'.
fn free() -> Execution {
    Execution {
        commission_rate: 0.0,
        min_commission: 0.0,
        slippage_bps: 0.0,
        ..Execution::default()
    }
}

fn day(row: usize) -> i32 {
    parse_iso("2024-01-02").unwrap() + row as i32
}

/// A market of main-board stocks from the opens of each day; the closes are the same unless given.
fn grids<const N: usize>(opens: &[[f64; N]]) -> Grids {
    let days: Vec<String> = (0..opens.len()).map(|row| iso(day(row))).collect();
    let days: Vec<&str> = days.iter().map(String::as_str).collect();
    Grids::new(&days, &CODES[..N], "main", opens)
}

/// Ranked by one factor.
fn strategy(top_n: Option<i64>) -> Strategy {
    Strategy {
        factors: vec![Factor {
            name: "f".into(),
            expr: Sourced::plain(Expr::field("close").unwrap()),
            prefer: "high",
            weight: 1.0,
            enabled: true,
        }],
        top_n: top_n.map(Int::from),
        period: "day",
        ..Strategy::default()
    }
}

fn condition(name: &str) -> Option<Condition> {
    Some(Condition {
        name: name.into(),
        expr: Sourced::plain(Expr::field("limit_up").unwrap()),
        enabled: true,
    })
}

/// A market condition; what it says is given apart.
fn market_condition(otherwise: &'static str) -> Option<MarketCondition> {
    Some(MarketCondition {
        index: "000300.SH",
        expr: Sourced::plain(Expr::field("limit_up").unwrap()),
        otherwise,
        enabled: true,
    })
}

/// The section of decision rows with the factor's value of each stock, NaN for one without a score.
fn section<const N: usize>(strategy: &Strategy, traded: Array2<bool>, rows: &[(usize, [f64; N])]) -> Section {
    let shape = (rows.len(), N);
    let evaluated = Evaluated {
        rows: rows.iter().map(|(row, _)| *row).collect(),
        verdicts: vec![("universe".into(), Array2::from_elem(shape, 1))],
        factors: vec![("f".into(), Array2::from_shape_fn(shape, |(i, col)| rows[i].1[col]))],
        formula: None,
        values: Vec::new(),
        listed: Array2::from_elem(shape, true),
        traded,
    };
    cross_section(strategy, evaluated)
}

fn traded<const N: usize>(market: &Market<'_>, rows: &[(usize, [f64; N])]) -> Array2<bool> {
    Array2::from_shape_fn((rows.len(), N), |(i, col)| market.traded.get(rows[i].0, col))
}

fn backtest(strategy: Strategy, cash: f64) -> Backtest {
    Backtest {
        strategy,
        start: None,
        end: None,
        cash,
        execution: free(),
        benchmark: None,
        metrics: Default::default(),
        data: Default::default(),
    }
}

/// The formulas' values, day by day.
type Formula<'a, const N: usize> = Option<&'a [[i8; N]]>;

/// The strategy played on the grids, its decisions given by each stock's factor.
fn play<const N: usize>(
    grids: &Grids,
    strategy: &Strategy,
    cash: f64,
    rows: &[(usize, [f64; N])],
    formulas: [Formula<'_, N>; 2],
) -> Result<Outcome, RunError> {
    play_when(grids, strategy, cash, rows, formulas, None)
}

/// [`play`] with what the market condition says at each close.
fn play_when<const N: usize>(
    grids: &Grids,
    strategy: &Strategy,
    cash: f64,
    rows: &[(usize, [f64; N])],
    [sell, keep]: [Formula<'_, N>; 2],
    verdicts: Option<&[Verdict]>,
) -> Result<Outcome, RunError> {
    let market = grids.market();
    let section = section(strategy, traded(&market, rows), rows);
    let grid =
        |cells: Formula<'_, N>| cells.map(|cells| Array2::from_shape_fn((cells.len(), N), |(t, col)| cells[t][col]));
    let (sell, keep) = (grid(sell), grid(keep));
    let backtest = backtest(strategy.clone(), cash);
    let inputs = Inputs {
        backtest: &backtest,
        market: &market,
        section: &section,
        sell: sell.as_ref(),
        keep: keep.as_ref(),
        verdicts,
    };
    run(&inputs, &mut |_| true)
}

/// Day, stock, side, shares and price of each order, 0 shares for a refused one.
fn fills(outcome: &Outcome) -> Vec<(usize, usize, &'static str, f64, Option<f64>)> {
    let orders = outcome.ledger.orders.iter();
    orders
        .map(|order| (order.row, order.col, order.side, order.shares, order.price))
        .collect()
}

/// The stocks of a mask.
fn those(mask: &[bool]) -> Vec<usize> {
    (0..mask.len()).filter(|&col| mask[col]).collect()
}

fn near(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-9, "{found}, not {expected}");
}
