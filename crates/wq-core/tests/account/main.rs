//! Accounts (wq_core::account): the hand-computed cases of tests/account, and runs compared with Python's.

#[path = "../common/mod.rs"]
mod common;

mod delisting;
mod golden;
mod metrics;
mod orders;
mod runs;
mod targets;

use wq_core::account::Order;

/// 厘 of an amount in yuan.
#[allow(clippy::cast_possible_truncation)]
fn li(yuan: f64) -> i64 {
    (yuan * 1000.0).round() as i64
}

/// Value, commission, stamp tax, transfer fee and slippage of an order, in 厘.
fn money(order: &Order) -> [i64; 5] {
    let costs = [order.commission, order.stamp_tax, order.transfer_fee, order.slippage];
    [li(order.value), li(costs[0]), li(costs[1]), li(costs[2]), li(costs[3])]
}

/// The same from amounts in yuan.
fn yuan(amounts: [f64; 5]) -> [i64; 5] {
    amounts.map(li)
}

/// An order's status and reason.
fn outcome(order: &Order) -> (&'static str, Option<&'static str>) {
    (order.status.name(), order.reason.map(|reason| reason.name()))
}
