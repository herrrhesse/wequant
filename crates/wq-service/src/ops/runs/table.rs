//! runs table-export: every order of a run, what it held at each day's close, or every trade, as a CSV file. A page has
//! them 500 rows or one day at a time, which takes minutes for a whole run.

use std::collections::BTreeSet;
use std::path::Path;

use wq_core::account::{Holding, Order};
use wq_core::backtest::trades::Trade;

use super::opened::Opened;
use super::orders::{Decided, by_day, positions};
use super::trades::rows;
use super::{located, names, opened};
use crate::Context;
use crate::csv::{Cell, Csv};
use crate::error::usage;
use crate::models::{
    ErrorDetail, OrderReason, OrderRow, OrderStatus, RunTable, RunTableRequest, RunTableWritten, Side, TradeRow,
};
use crate::operations::Answer;
use crate::ops::exports::exported;
use crate::ops::homes::home;
use crate::ops::labels::{ORDER_REASONS, ORDER_STATUSES, order_cause_text};
use crate::runs::NotRead;

const ORDERS: [&str; 15] = [
    "成交日",
    "代码",
    "名称",
    "方向",
    "状态",
    "目标股数",
    "成交股数",
    "价格（元）",
    "金额（元）",
    "佣金（元）",
    "印花税（元）",
    "过户费（元）",
    "滑点（元）",
    "原因",
    "没成交的原因",
];
const POSITIONS: [&str; 6] = ["日期", "代码", "名称", "股数", "市值（元）", "权重（%）"];
const TRADES: [&str; 12] = [
    "状态",
    "代码",
    "名称",
    "买入日",
    "清仓日",
    "持有交易日",
    "投入（元）",
    "卖出收回（元）",
    "市值（元）",
    "盈亏（元）",
    "盈亏比例（%）",
    "清仓原因",
];
/// What an order for a whole holding asks for, in the place of a number of shares.
const WHOLE: &str = "全部持仓";

/// Write a run's orders, those of a status or a reason alone if one is asked for, its daily holdings or its trades.
pub fn runs_table_export(request: RunTableRequest, context: &Context) -> Answer<RunTableWritten> {
    let (home, _) = home(context)?;
    if request.table != RunTable::Orders {
        only_of_orders(&request)?;
    }
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let (csv, rows) = match request.table {
        RunTable::Orders => {
            let asked = |order: &&Order| {
                let status = request.status.map(OrderStatus::as_str);
                let reason = request.reason.map(OrderReason::as_str);
                status.is_none_or(|status| order.status.name() == status)
                    && reason.is_none_or(|reason| order.reason.is_some_and(|why| why.name() == reason))
            };
            let asked: Vec<&Order> = run.ledger.orders.iter().filter(asked).collect();
            (orders(&home, &run, &asked).map_err(refused)?, asked.len())
        }
        RunTable::Positions => (holdings(&home, &run).map_err(refused)?, run.ledger.positions.len()),
        RunTable::Trades => {
            let all: Vec<&Trade> = run.traded().map_err(refused)?.all().collect();
            (trades(&home, &run, &all).map_err(refused)?, all.len())
        }
    };
    let name = || format!("{}-{}.csv", request.id, request.table.as_str());
    let written = exported(&home, request.path.as_deref(), name, &csv.into_bytes())?;
    Ok(RunTableWritten {
        path: written.path,
        rows: rows as i64,
    })
}

/// Refuses a filter that only orders can be asked by.
fn only_of_orders(request: &RunTableRequest) -> Answer<()> {
    let given = [
        ("status", request.status.is_some()),
        ("reason", request.reason.is_some()),
    ];
    let detail = |(field, _): (&str, bool)| {
        let message = format!("{field} picks orders, and table is {}", request.table.as_str());
        ErrorDetail {
            hint: Some(
                "状态和没成交的原因只能用来筛选订单，每日持仓和每笔交易没有这两项：请去掉它们，或者改成导出订单".into(),
            ),
            ..ErrorDetail::new("requires", message, vec![field.into()])
        }
    };
    let wrong: Vec<ErrorDetail> = given.into_iter().filter(|(_, given)| *given).map(detail).collect();
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(usage(wrong, true)),
    }
}

fn orders(home: &Path, run: &Opened, asked: &[&Order]) -> Result<Csv, NotRead> {
    let names = names(home, traded(run, asked.iter().map(|order| order.col)));
    let mut csv = Csv::new(ORDERS);
    let decided = Decided::before(run, asked, None)?;
    for row in decided.orders(run, asked, &names) {
        order(&mut csv, &row?);
    }
    Ok(csv)
}

fn order(csv: &mut Csv, order: &OrderRow) {
    let label = |table: &[(&'static str, &'static str, &str)], code: &str| {
        table
            .iter()
            .find(|(known, ..)| *known == code)
            .map(|(_, label, _)| *label)
    };
    csv.row([
        order.date.to_string().as_str().into(),
        order.code.as_str().into(),
        order.name.as_deref().into(),
        match order.side {
            Side::Buy => "买",
            Side::Sell => "卖",
        }
        .into(),
        label(ORDER_STATUSES, order.status.as_str()).into(),
        order.requested.map_or(WHOLE.into(), Cell::Number),
        order.shares.into(),
        order.price.into(),
        order.value.into(),
        order.commission.into(),
        order.stamp_tax.into(),
        order.transfer_fee.into(),
        order.slippage.into(),
        order_cause_text(order.cause, &order.cause_params).as_str().into(),
        order
            .reason
            .and_then(|reason| label(ORDER_REASONS, reason.as_str()))
            .into(),
    ]);
}

fn holdings(home: &Path, run: &Opened) -> Result<Csv, NotRead> {
    let names = names(
        home,
        traded(run, run.ledger.positions.iter().map(|held: &Holding| held.col)),
    );
    let mut held = by_day(run);
    let mut csv = Csv::new(POSITIONS);
    for day in &run.ledger.daily {
        let date = run.date(run.dates[day.row])?.to_string();
        for row in positions(run, day, held.remove(&day.row).unwrap_or_default(), &names) {
            csv.row([
                date.as_str().into(),
                row.code.as_str().into(),
                row.name.as_deref().into(),
                row.shares.into(),
                row.value.into(),
                percent(row.weight).into(),
            ]);
        }
    }
    Ok(csv)
}

fn trades(home: &Path, run: &Opened, all: &[&Trade]) -> Result<Csv, NotRead> {
    let names = names(home, traded(run, all.iter().map(|trade| trade.col)));
    let mut csv = Csv::new(TRADES);
    for row in rows(run, all, &names)? {
        trade(&mut csv, &row);
    }
    Ok(csv)
}

fn trade(csv: &mut Csv, trade: &TradeRow) {
    let sold = trade.sold.map(|sold| sold.to_string());
    let why = trade.cause.map(|cause| order_cause_text(cause, &trade.cause_params));
    csv.row([
        if sold.is_some() { "已清仓" } else { "还持有" }.into(),
        trade.code.as_str().into(),
        trade.name.as_deref().into(),
        trade.bought.to_string().as_str().into(),
        sold.as_deref().into(),
        (trade.days as f64).into(),
        trade.invested.into(),
        trade.returned.into(),
        trade.value.into(),
        trade.profit.into(),
        percent(trade.profit_rate).into(),
        why.as_deref().into(),
    ]);
}

/// Each stock of some columns once.
fn traded(run: &Opened, cols: impl Iterator<Item = usize>) -> impl Iterator<Item = &String> {
    let cols: BTreeSet<usize> = cols.collect();
    cols.into_iter().map(|col| &run.codes[col])
}

/// A share in percent, without the last digits that the multiplication alone brings: 5.35 for 0.0535.
fn percent(share: f64) -> f64 {
    (share * 1e12).round() / 1e10
}
