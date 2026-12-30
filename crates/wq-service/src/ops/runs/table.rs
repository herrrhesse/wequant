//! runs table-export: every order of a run, or what it held at each day's close, as a CSV file. A page has them 500
//! orders or one day at a time, which takes minutes for a whole run.

use std::collections::BTreeSet;
use std::path::Path;

use wq_core::account::{Holding, Order};

use super::opened::Opened;
use super::orders::{by_day, positions};
use super::{located, names, opened};
use crate::Context;
use crate::csv::{Cell, Csv};
use crate::error::usage;
use crate::models::{
    ErrorDetail, OrderReason, OrderRow, OrderStatus, RunTable, RunTableRequest, RunTableWritten, Side,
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
    "委托股数",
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
/// What an order for a whole holding asks for, in the place of a number of shares.
const WHOLE: &str = "全部持仓";

/// Write a run's orders, those of a status or a reason alone if one is asked for, or its daily holdings.
pub fn runs_table_export(request: RunTableRequest, context: &Context) -> Answer<RunTableWritten> {
    let (home, _) = home(context)?;
    if request.table == RunTable::Positions {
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
    };
    let name = || format!("{}-{}.csv", request.id, request.table.as_str());
    let written = exported(&home, request.path.as_deref(), name, &csv.into_bytes())?;
    Ok(RunTableWritten {
        path: written.path,
        rows: rows as i64,
    })
}

/// Refuses a filter that the holdings cannot be asked by.
fn only_of_orders(request: &RunTableRequest) -> Answer<()> {
    let given = [
        ("status", request.status.is_some()),
        ("reason", request.reason.is_some()),
    ];
    let detail = |(field, _): (&str, bool)| {
        let message = format!("{field} picks orders, and table is positions");
        ErrorDetail {
            hint: Some("状态和没成交的原因只能用来筛选订单，每日持仓没有这两项：请去掉它们，或者改成导出订单".into()),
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
    for row in run.decided()?.orders(run, asked, &names) {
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

/// Each stock of some columns once.
fn traded(run: &Opened, cols: impl Iterator<Item = usize>) -> impl Iterator<Item = &String> {
    let cols: BTreeSet<usize> = cols.collect();
    cols.into_iter().map(|col| &run.codes[col])
}

/// A share in percent, without the last digits that the multiplication alone brings: 5.35 for 0.0535.
fn percent(share: f64) -> f64 {
    (share * 1e12).round() / 1e10
}
