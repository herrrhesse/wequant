//! The trades of a run, from its records: a stock bought while none of it was held, until all of it is sold or cleared.
//! What is bought and sold in between belongs to the trade.
//!
//! Its money is what moved: a purchase with its costs, a sale less its costs, slippage among them. A dividend is no
//! money of its own: the account turns it into shares, as it does bonus shares, and the sales return it. So the profits
//! of all trades are together what the run made: its last equity less its cash at the start.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::account::{Holding, Ledger, Order};

#[derive(Clone, Debug, PartialEq)]
pub struct Trade {
    pub col: usize,
    /// The row of the day it was first bought on.
    pub bought: usize,
    /// The sale that ended it, by its place among the run's orders; None while it is held.
    pub sale: Option<usize>,
    /// How many closes it was held at.
    pub days: usize,
    /// Yuan: the most of one's own money that was in it, purchases less sales up to any of its orders.
    pub invested: f64,
    /// Yuan its sales returned.
    pub returned: f64,
    /// Yuan it is worth at the run's last close; None once it has ended.
    pub value: Option<f64>,
    /// Yuan: what the sales returned and what is left is worth, less what the purchases cost.
    pub profit: f64,
}

impl Trade {
    /// The profit as a share of what was invested, which the first purchase makes more than 0.
    pub fn rate(&self) -> f64 {
        self.profit / self.invested
    }
}

/// The trades that have ended, by their last sale, then those still held, by their first day and stock. Err for records
/// that sell what was not bought.
pub fn trades(ledger: &Ledger) -> Result<Vec<Trade>, String> {
    let orders = &ledger.orders;
    let mut stocks: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (place, order) in orders.iter().enumerate().filter(|(_, order)| order.shares > 0.0) {
        stocks.entry(order.col).or_default().push(place);
    }
    let last = ledger.daily.last().map_or(0, |day| day.row);
    let sales = orders.iter().filter(|order| order.side == "sell");
    let sold: HashSet<(usize, usize)> = sales.map(|order| (order.row, order.col)).collect();
    let read = |held: &&Holding| held.row == last || sold.contains(&(held.row, held.col));
    let closes = ledger.positions.iter().filter(read);
    let closes: HashMap<_, _> = closes.map(|held| ((held.row, held.col), held)).collect();
    let mut found = Vec::new();
    for (col, places) in stocks {
        let mut now: Option<Open> = None;
        for (n, &place) in places.iter().enumerate() {
            let order = &orders[place];
            if order.side == "buy" {
                now.get_or_insert_with(|| Open::new(order)).pay(order);
                continue;
            }
            let mut open = now.take().ok_or("an order sells a stock that is not held")?;
            open.receive(order);
            let left = closes.get(&(order.row, col)).map_or(0.0, |held| held.shares);
            match sells_all(orders, &places, n, left) {
                true => found.push(open.sold(place, order.row)),
                false => now = Some(open),
            }
        }
        if let Some(open) = now {
            let held = closes
                .get(&(last, col))
                .ok_or("a stock is held that the last day does not have")?;
            found.push(open.held(last, held.value));
        }
    }
    found.sort_by_key(|trade| (trade.sale.is_none(), trade.sale, trade.bought, trade.col));
    Ok(found)
}

/// Whether the n-th order of a stock sells all of it; left are its shares at the day's close. Bought again later that
/// day it is a new trade, and with some bought before the sale it goes on, as those are not sold on the day.
fn sells_all(orders: &[Order], places: &[usize], n: usize, left: f64) -> bool {
    let today = |place: &&usize| orders[**place].row == orders[places[n]].row;
    let bought = |place: &usize| orders[*place].side == "buy";
    let (before, after) = (places[..n].iter().rev().take_while(today), places[n + 1..].iter());
    let after: Vec<&usize> = after.take_while(today).collect();
    let again: f64 = after.iter().map(|place| orders[**place].shares).sum();
    before.into_iter().all(|place| !bought(place)) && after.iter().all(|place| bought(place)) && left <= again
}

/// A trade up to one of its orders: 厘, which add up exactly.
struct Open {
    col: usize,
    bought: usize,
    paid: i128,
    returned: i128,
    invested: i128,
}

impl Open {
    fn new(order: &Order) -> Open {
        Open {
            col: order.col,
            bought: order.row,
            paid: 0,
            returned: 0,
            invested: 0,
        }
    }

    fn pay(&mut self, order: &Order) {
        self.paid += li(order.value) + costs(order);
        self.invested = self.invested.max(self.paid - self.returned);
    }

    fn receive(&mut self, order: &Order) {
        self.returned += li(order.value) - costs(order);
    }

    fn sold(self, place: usize, row: usize) -> Trade {
        Trade {
            sale: Some(place),
            ..self.trade(row - self.bought, None)
        }
    }

    fn held(self, last: usize, value: f64) -> Trade {
        self.trade(last + 1 - self.bought, Some(value))
    }

    fn trade(&self, days: usize, value: Option<f64>) -> Trade {
        Trade {
            col: self.col,
            bought: self.bought,
            sale: None,
            days,
            invested: yuan(self.invested),
            returned: yuan(self.returned),
            value,
            profit: yuan(self.returned - self.paid) + value.unwrap_or(0.0),
        }
    }
}

fn costs(order: &Order) -> i128 {
    [order.commission, order.stamp_tax, order.transfer_fee, order.slippage]
        .map(li)
        .iter()
        .sum()
}

/// The records have a whole number of 厘, divided by 1000.
fn li(yuan: f64) -> i128 {
    (yuan * 1000.0).round() as i128
}

fn yuan(li: i128) -> f64 {
    li as f64 / 1000.0
}

/// What some trades came to. One that neither gained nor lost counts as neither; a mean of none is None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    /// Yuan.
    pub profit: f64,
    pub win_rate: Option<f64>,
    /// Yuan, and as shares of what was invested.
    pub mean_gain: Option<f64>,
    pub mean_gain_rate: Option<f64>,
    /// Below 0.
    pub mean_loss: Option<f64>,
    pub mean_loss_rate: Option<f64>,
    pub mean_days: Option<f64>,
}

impl Tally {
    pub fn of(trades: &[&Trade]) -> Tally {
        let (wins, others): (Vec<&Trade>, Vec<&Trade>) = trades.iter().partition(|trade| trade.profit > 0.0);
        let losses: Vec<&Trade> = others.into_iter().filter(|trade| trade.profit < 0.0).collect();
        let share = |part: usize| (!trades.is_empty()).then(|| part as f64 / trades.len() as f64);
        Tally {
            trades: trades.len(),
            wins: wins.len(),
            losses: losses.len(),
            profit: trades.iter().map(|trade| trade.profit).sum(),
            win_rate: share(wins.len()),
            mean_gain: mean(&wins, |trade| trade.profit),
            mean_gain_rate: mean(&wins, Trade::rate),
            mean_loss: mean(&losses, |trade| trade.profit),
            mean_loss_rate: mean(&losses, Trade::rate),
            mean_days: mean(trades, |trade| trade.days as f64),
        }
    }
}

fn mean(trades: &[&Trade], of: impl Fn(&Trade) -> f64) -> Option<f64> {
    let total: f64 = trades.iter().map(|trade| of(trade)).sum();
    (!trades.is_empty()).then(|| total / trades.len() as f64)
}
