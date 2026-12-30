//! The batch protocol every engine trades by (wequant/account/batch.py): a day's target weights as one call of sells,
//! then buys and stand-ins.

use std::cmp::Ordering;

use crate::account::{Account, AccountError, Order};
use crate::numpy;

/// What to hold after the open, decided at the last close.
#[derive(Clone, Debug, Default)]
pub struct Target {
    /// Of equity, by column: NaN leaves the stock alone, 0 sells all of it, w > 0 aims at w × equity.
    pub weights: Vec<f64>,
    /// Buys go highest first, ties by column, NaN last.
    pub priority: Vec<f64>,
    /// Columns, best first, that stand in for new buys that get no shares.
    pub backups: Vec<usize>,
    /// Nothing is bought, to add to a holding neither.
    pub sells_only: bool,
}

/// The open day's first trades toward target: sells by column, buys by priority, then stand-ins for refused buys; the
/// orders of each call.
///
/// Without a band a held stock with a positive weight is left alone. With one, its value at the last close decides
/// whether it is traded, |value - goal| > band × goal, and today's price for how many shares: goal / price - those held.
/// One with a price neither today nor yesterday cannot trade, and keeps its shares and its slot.
pub fn trade_target(
    account: &mut Account<'_>,
    target: &Target,
    band: Option<f64>,
) -> Result<Vec<Vec<Order>>, AccountError> {
    check(account, target)?;
    let mut morning = Morning::new(account, target, band)?;
    morning.sell()?;
    let slots = morning.buy(&target.priority)?;
    morning.stand_in(slots, &target.backups)?;
    Ok(morning.calls)
}

/// The open day before and while it trades toward a target.
struct Morning<'a, 'm> {
    account: &'a mut Account<'m>,
    equity: f64,
    /// The target's, NaN too for the holdings left alone.
    weights: Vec<f64>,
    /// The stocks held at the open.
    held: Vec<bool>,
    /// Those not to be bought this morning, whoever asks: a target, a holding below its weight or a stand-in.
    barred: Vec<bool>,
    /// Yuan to buy to reach the goal at the sizing prices, below 0 to sell, -inf for all of it; NaN to do nothing.
    gaps: Vec<f64>,
    calls: Vec<Vec<Order>>,
}

impl<'a, 'm> Morning<'a, 'm> {
    fn new(account: &'a mut Account<'m>, target: &Target, band: Option<f64>) -> Result<Self, AccountError> {
        let (equity, values) = (account.equity(), account.values());
        let price = |col: usize| account.sizing_price(col);
        let shares = account.shares();
        let held: Vec<bool> = shares.iter().map(|&shares| shares > 0.0).collect();
        let mut weights = target.weights.clone();
        for col in (0..weights.len()).filter(|&col| held[col] && target.weights[col] > 0.0) {
            let goal = weights[col] * equity;
            let near = band.is_none_or(|band| (values[col] - goal).abs() <= band * goal);
            if near || price(col).is_nan() {
                weights[col] = f64::NAN;
            }
        }
        let gap = |col: usize| match (weights[col], held[col]) {
            (0.0, true) => f64::NEG_INFINITY,
            (weight, true) => weight * equity - shares[col] * price(col),
            (weight, false) => weight * equity,
        };
        let mut gaps: Vec<f64> = (0..weights.len()).map(gap).collect();
        let barred = vec![target.sells_only; weights.len()];
        for (col, gap) in gaps
            .iter_mut()
            .enumerate()
            .filter(|(col, gap)| **gap > 0.0 && barred[*col])
        {
            (weights[col], *gap) = (f64::NAN, f64::NAN);
        }
        let sized = (0..gaps.len()).filter(|&col| weights[col] > 0.0 && gaps[col] != 0.0);
        if sized
            .chain(target.backups.iter().copied())
            .any(|col| price(col).is_nan())
        {
            return Err(AccountError::NoPrice);
        }
        Ok(Morning {
            account,
            equity,
            weights,
            held,
            barred,
            gaps,
            calls: Vec::new(),
        })
    }

    /// Sell what is above its goal, all of a holding whose weight is 0.
    fn sell(&mut self) -> Result<(), AccountError> {
        let above = (0..self.gaps.len()).filter(|&col| self.gaps[col] < 0.0);
        let batch: Vec<(usize, f64)> = above
            .map(|col| match self.weights[col] {
                0.0 => (col, f64::NEG_INFINITY),
                _ => (col, -(-self.gaps[col] / self.account.sizing_price(col)).floor()),
            })
            .collect();
        self.call(&batch)?;
        Ok(())
    }

    /// Buy what is below its goal, the highest priority first; the weights of the new buys that got no shares.
    fn buy(&mut self, priority: &[f64]) -> Result<Vec<f64>, AccountError> {
        let mut cols: Vec<usize> = (0..self.gaps.len()).filter(|&col| self.gaps[col] > 0.0).collect();
        cols.sort_by(|&a, &b| highest_first(priority[a], priority[b]));
        let budgets: Vec<f64> = cols.iter().map(|&col| self.gaps[col]).collect();
        let refused = self.spend(&cols, &budgets)?;
        let refused = cols
            .iter()
            .zip(refused)
            .filter(|&(&col, refused)| refused && !self.held[col]);
        Ok(refused.map(|(&col, _)| self.weights[col]).collect())
    }

    /// Offer the free slots to the backups not held, best first, until every slot is taken or every backup asked. One
    /// sold today may buy back in.
    fn stand_in(&mut self, mut slots: Vec<f64>, backups: &[usize]) -> Result<(), AccountError> {
        let shares = self.account.shares();
        let wanted = |col: usize| self.weights[col] > 0.0;
        let queue: Vec<usize> = backups
            .iter()
            .copied()
            .filter(|&col| shares[col] == 0.0 && !wanted(col) && !self.barred[col])
            .collect();
        let mut queue = queue.as_slice();
        while !slots.is_empty() && !queue.is_empty() {
            let (next, rest) = queue.split_at(slots.len().min(queue.len()));
            let budgets: Vec<f64> = slots[..next.len()].iter().map(|slot| slot * self.equity).collect();
            let refused = self.spend(next, &budgets)?;
            let free = slots.iter().zip(refused).filter(|&(_, refused)| refused);
            slots = free.map(|(&slot, _)| slot).collect();
            queue = rest;
        }
        Ok(())
    }

    /// Buy cols for budgets, scaled together to the cash; whether each got no shares.
    fn spend(&mut self, cols: &[usize], budgets: &[f64]) -> Result<Vec<bool>, AccountError> {
        if cols.is_empty() {
            return Ok(Vec::new());
        }
        let scale = 1.0_f64.min(self.account.cash() / numpy::sum(budgets));
        let sizes = cols.iter().zip(budgets);
        let batch: Vec<(usize, f64)> = sizes
            .map(|(&col, budget)| (col, (budget * scale / self.account.sizing_price(col)).floor()))
            .collect();
        let mut got = self.call(&batch)?.iter().map(|order| order.shares);
        let refused = |&(_, qty): &(usize, f64)| qty == 0.0 || got.next() == Some(0.0);
        Ok(batch.iter().map(refused).collect())
    }

    /// One Account::trade call of the orders with a quantity; none when there is none.
    fn call(&mut self, batch: &[(usize, f64)]) -> Result<&[Order], AccountError> {
        let batch: Vec<(usize, f64)> = batch.iter().copied().filter(|&(_, qty)| qty != 0.0).collect();
        if batch.is_empty() {
            return Ok(&[]);
        }
        self.calls.push(self.account.trade(&batch)?.to_vec());
        Ok(self.calls.last().expect("just made"))
    }
}

/// An error unless the target fits the market, a day is open and nothing has traded on it.
fn check(account: &Account<'_>, target: &Target) -> Result<(), AccountError> {
    let stocks = account.market().stocks();
    let refused = |message: String| Err(AccountError::Order(message));
    if target.weights.len() != stocks || target.priority.len() != stocks {
        return refused(format!("weights and priority must have {stocks} values"));
    }
    if target.weights.iter().any(|&w| w < 0.0 || w.is_infinite()) {
        return refused("a weight is negative or infinite".into());
    }
    if target.backups.iter().any(|&col| col >= stocks) {
        return refused(format!("backups must be columns in [0, {stocks})"));
    }
    if !account.fresh() {
        let message = "trade_target must be the open day's first trade";
        return Err(AccountError::Turn(message.into()));
    }
    Ok(())
}

fn highest_first(a: f64, b: f64) -> Ordering {
    let last = a.is_nan().cmp(&b.is_nan());
    last.then(b.partial_cmp(&a).unwrap_or(Ordering::Equal))
}
