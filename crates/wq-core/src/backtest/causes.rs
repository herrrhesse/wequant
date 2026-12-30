//! Why each order of a run was placed, from the run's own decisions (wequant/runs/causes.py): what was decided about
//! the stock at the close before, the pick's rank, and how far a kept holding's weight had drifted from its target.

use std::collections::{HashMap, HashSet};

use crate::account::{Day, Ledger, Order};
use crate::record::{Decision, Exit};
use crate::strategy::Pick;

/// Why an order was placed, with what its sentence tells; None where the run has no such number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause<'r> {
    /// A new target bought.
    Enter { rank: Option<u32> },
    /// A backup bought in a target's place.
    Backup { rank: Option<u32> },
    /// A kept holding brought to its target weight; drift is what it held above that.
    Rebalance { weight: Option<f64>, drift: Option<f64> },
    /// Sold: out of the pool, by step.
    ExitPool { step: Option<&'r str> },
    /// Sold: a filter fails.
    ExitFilter { step: Option<&'r str> },
    /// Sold: a factor has no value.
    ExitNoScore { step: Option<&'r str> },
    /// Sold: ranked out of the holding range.
    ExitRank { rank: Option<u32>, limit: Option<u32> },
    /// Sold: the slots went to better-ranked stocks.
    ExitSlots { rank: Option<u32>, limit: Option<u32> },
    /// Cleared by the rule for delistings.
    Delisting,
    /// Sold by the sell rule that marked it.
    Rule(&'r Exit),
    /// No decision explains it.
    Unrecorded,
}

/// What a run decided before some of its orders, by the ledger day it did and the stock.
pub struct Causes<'r> {
    days: &'r [Day],
    decisions: HashMap<(usize, usize), &'r Decision>,
    picks: HashMap<(usize, usize), &'r Pick>,
    exits: HashMap<(usize, usize), &'r Exit>,
    /// The value of each holding at each close.
    held: HashMap<(usize, usize), f64>,
}

impl<'r> Causes<'r> {
    /// Of the orders given alone: a page shows a few hundred, and a run may have hundreds of thousands.
    pub fn of(
        ledger: &'r Ledger,
        (decisions, picks, exits): (&'r [Decision], &'r [Pick], &'r [Exit]),
        orders: &[&Order],
    ) -> Causes<'r> {
        let cells = decided_on(ledger, orders);
        let decisions = decisions.iter().filter(|one| cells.contains(&(one.row, one.col)));
        let picks = picks.iter().filter(|one| cells.contains(&(one.row, one.col)));
        let exits = exits.iter().filter(|one| cells.contains(&(one.row, one.col)));
        let held = ledger
            .positions
            .iter()
            .filter(|one| cells.contains(&(one.row, one.col)));
        Causes {
            days: &ledger.daily,
            decisions: decisions.map(|one| ((one.row, one.col), one)).collect(),
            picks: picks.map(|one| ((one.row, one.col), one)).collect(),
            exits: exits.map(|one| ((one.row, one.col), one)).collect(),
            held: held.map(|one| ((one.row, one.col), one.value)).collect(),
        }
    }

    /// Why the order was placed.
    pub fn why(&self, order: &Order) -> Cause<'r> {
        if order.forced() {
            return Cause::Delisting;
        }
        let Some(day) = day_before(self.days, order) else {
            return Cause::Unrecorded;
        };
        let at = (day.row, order.col);
        if let (Some(&exit), "sell") = (self.exits.get(&at), order.side) {
            return Cause::Rule(exit);
        }
        let pick = self.picks.get(&at);
        let Some(&decision) = self.decisions.get(&at) else {
            return Cause::Unrecorded;
        };
        match (&*decision.action, pick.map(|pick| pick.role)) {
            ("sell", _) => sold(decision),
            ("buy", _) => Cause::Enter { rank: decision.rank },
            ("keep", _) => {
                let weight = pick.and_then(|pick| pick.weight);
                let held = self.held.get(&at).copied().unwrap_or_default() / day.equity;
                let drift = weight.map(|weight| held - weight);
                Cause::Rebalance { weight, drift }
            }
            (_, Some("backup")) => Cause::Backup { rank: decision.rank },
            _ => Cause::Unrecorded,
        }
    }
}

/// The day some orders were decided on and the stock of each: what is known of these tells why they were placed.
pub fn decided_on(ledger: &Ledger, orders: &[&Order]) -> HashSet<(usize, usize)> {
    let cell = |order: &&Order| Some((day_before(&ledger.daily, order)?.row, order.col));
    orders.iter().filter_map(cell).collect()
}

/// The day at whose close the order was decided on.
fn day_before<'r>(days: &'r [Day], order: &Order) -> Option<&'r Day> {
    let before = days.partition_point(|day| day.row < order.row);
    before.checked_sub(1).map(|at| &days[at])
}

fn sold(decision: &Decision) -> Cause<'_> {
    let Some(sell) = &decision.sell else {
        return Cause::Unrecorded;
    };
    let step = sell.step.as_deref();
    let (rank, limit) = (sell.rank.or(decision.rank), sell.limit);
    match &*sell.kind {
        "universe" => Cause::ExitPool { step },
        "filter" => Cause::ExitFilter { step },
        "no_score" => Cause::ExitNoScore { step },
        "rank" => Cause::ExitRank { rank, limit },
        "slots" => Cause::ExitSlots { rank, limit },
        _ => Cause::Unrecorded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Status;
    use crate::record::Sell;

    fn ledger(rows: &[usize]) -> Ledger {
        let day = |&row| Day {
            row,
            equity: 1000.0,
            cash: 0.0,
            bought: 0.0,
            sold: 0.0,
        };
        Ledger {
            daily: rows.iter().map(day).collect(),
            ..Ledger::default()
        }
    }

    fn sale(row: usize) -> Order {
        Order {
            row,
            col: 0,
            status: Status::Filled,
            side: "sell",
            requested: f64::INFINITY,
            shares: 100.0,
            price: Some(1.0),
            value: 100.0,
            day_amount: None,
            commission: 0.0,
            stamp_tax: 0.0,
            transfer_fee: 0.0,
            slippage: 0.0,
            reason: None,
        }
    }

    fn sold_by(row: usize, kind: &str) -> Decision {
        Decision {
            row,
            col: 0,
            scored: true,
            rank: Some(7),
            held: true,
            action: "sell".into(),
            sell: Some(Sell {
                kind: kind.into(),
                step: None,
                rank: Some(7),
                limit: Some(5),
            }),
        }
    }

    /// Within the holding range, but every slot was a better one's: no fixture's run has such a sale.
    #[test]
    fn a_stock_whose_slot_went_to_a_better_one_says_so() {
        let (ledger, decisions) = (ledger(&[3, 4]), [sold_by(3, "slots")]);
        let causes = Causes::of(&ledger, (&decisions, &[], &[]), &[&sale(4)]);
        let expected = Cause::ExitSlots {
            rank: Some(7),
            limit: Some(5),
        };
        assert_eq!(causes.why(&sale(4)), expected);
    }

    /// The mark asks for a sale: an order to buy the stock has another reason.
    #[test]
    fn a_sell_rule_explains_a_sale_and_no_purchase() {
        let ledger = ledger(&[3, 4]);
        let mark = Exit {
            row: 3,
            col: 0,
            rule: "stop_loss".into(),
            first: 100,
            value: Some(0.1),
            cost: 10.0,
            close: Some(9.0),
            peak: 11.0,
            days: None,
            limit: None,
            name: None,
            period: None,
        };
        let exits = [mark];
        let bought = Order { side: "buy", ..sale(4) };
        let causes = Causes::of(&ledger, (&[], &[], &exits), &[&sale(4), &bought]);
        assert_eq!(causes.why(&sale(4)), Cause::Rule(&exits[0]));
        assert_eq!(causes.why(&bought), Cause::Unrecorded);
    }

    /// Only the close before an order explains it: neither an older decision, nor one of the order's own day.
    #[test]
    fn an_order_without_a_decision_at_the_close_before_is_unrecorded() {
        let ledger = ledger(&[3, 4, 5, 6]);
        let decisions = [sold_by(3, "rank"), sold_by(5, "rank")];
        let orders = [3, 5, 6].map(sale);
        let causes = Causes::of(&ledger, (&decisions, &[], &[]), &orders.each_ref());
        assert_eq!(causes.why(&sale(5)), Cause::Unrecorded);
        assert_ne!(causes.why(&sale(6)), Cause::Unrecorded);
        assert_eq!(
            causes.why(&sale(3)),
            Cause::Unrecorded,
            "the first day has none before it"
        );
    }
}
