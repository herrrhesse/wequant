//! Cash and positions of one run, moved one trading day at a time, through the one order validation
//! (wequant/account/account.py).

use std::collections::BTreeMap;

use wq_rules::book::{Lot, RuleBook};
use wq_rules::fees::{Side, trade_fees};
use wq_rules::lots::{max_buy, max_sell};
use wq_store::Matrix;
use wq_store::date::iso;

use crate::account::execution::{Costs, initial_cash};
use crate::account::money::{add, li, pay, proceeds, whole, yuan};
use crate::account::{
    AccountError, Cleared, Day, Execution, Exit, Holding, Ledger, Market, Order, Reason, Status, Treatment, exits,
};
use crate::numpy;

type Result<T> = std::result::Result<T, AccountError>;

/// Cash and positions of one run on a market: begin(t), trade(...) any number of times, end(); begin also clears the
/// holdings whose delisting day it is, as the execution's delisting says. After an error it is not to be used.
pub struct Account<'m> {
    market: &'m Market<'m>,
    costs: Costs,
    prices: &'m Matrix<f64>,
    exits: BTreeMap<usize, Vec<Exit>>,
    /// The base day's row: the run's closes are those after it.
    start: usize,
    /// The open day's row, or the last closed one's.
    t: usize,
    open: bool,
    /// A batch traded on the open day.
    traded: bool,
    /// 厘.
    cash: i64,
    equity: f64,
    /// Shares held at the open less today's sales: what may be sold (T+1).
    held: Vec<f64>,
    /// Shares bought today.
    bought: Vec<f64>,
    /// 厘 bought and sold for today.
    turnover: (i64, i64),
    ledger: Ledger,
}

/// What an order got: money in 厘, the costs commission, stamp tax, transfer fee and slippage.
struct Fill {
    shares: f64,
    value: i64,
    costs: [i64; 4],
    status: Status,
    reason: Option<Reason>,
}

impl Fill {
    fn rejected(reason: Reason) -> Fill {
        Fill {
            shares: 0.0,
            value: 0,
            costs: [0; 4],
            status: Status::Rejected,
            reason: Some(reason),
        }
    }

    /// Filled in full unless reason says why not.
    fn of(shares: f64, value: i64, costs: [i64; 4], reason: Option<Reason>) -> Fill {
        let status = if reason.is_some() {
            Status::Partial
        } else {
            Status::Filled
        };
        Fill {
            shares,
            value,
            costs,
            status,
            reason,
        }
    }
}

impl<'m> Account<'m> {
    /// cash yuan and nothing else at the close of row start, the base day.
    pub fn new(market: &'m Market<'m>, cash: f64, start: usize, execution: &Execution) -> Result<Account<'m>> {
        let cash = initial_cash(cash).map_err(AccountError::Cash)?;
        let equity = yuan(cash);
        let base = Day {
            row: start,
            equity,
            cash: equity,
            bought: 0.0,
            sold: 0.0,
        };
        Ok(Account {
            market,
            costs: execution.costs(),
            prices: market.fill_prices(execution.price),
            exits: exits(market, execution),
            start,
            t: start,
            open: false,
            traded: false,
            cash,
            equity,
            held: vec![0.0; market.stocks()],
            bought: vec![0.0; market.stocks()],
            turnover: (0, 0),
            ledger: Ledger {
                daily: vec![base],
                ..Ledger::default()
            },
        })
    }

    pub fn market(&self) -> &'m Market<'m> {
        self.market
    }

    /// The open day's row, or the last closed one's.
    pub fn row(&self) -> usize {
        self.t
    }

    /// A day is open and nothing has traded on it yet.
    pub fn fresh(&self) -> bool {
        self.open && !self.traded
    }

    /// Yuan, now.
    pub fn cash(&self) -> f64 {
        yuan(self.cash)
    }

    /// Equity at the last close (the initial cash before the first) less what today's delistings wrote off; a trade
    /// leaves it unchanged.
    pub fn equity(&self) -> f64 {
        self.equity
    }

    /// The shares held of each stock; fractional after ex-dates.
    pub fn shares(&self) -> Vec<f64> {
        self.held
            .iter()
            .zip(&self.bought)
            .map(|(held, bought)| held + bought)
            .collect()
    }

    /// The shares that may be sold now: held at the open less today's sales (T+1).
    pub fn sellable(&self) -> &[f64] {
        &self.held
    }

    /// Yuan of each holding at the run's last close of it, in today's adjustment; NaN for a stock bought today that
    /// has no close in the run yet.
    pub fn values(&self) -> Vec<f64> {
        let shares = self.shares().into_iter().enumerate();
        shares
            .map(|(col, shares)| if shares > 0.0 { shares * self.mark(col) } else { 0.0 })
            .collect()
    }

    /// What each stock's orders are sized at: today's fill price, else yesterday's close in today's adjustment; NaN when
    /// neither is above 0.
    pub(super) fn sizing_prices(&self) -> Vec<f64> {
        let (close, factor, t) = (self.market.close, self.market.factor, self.t);
        let price = |col: usize| match self.prices.get(t, col) {
            fill if fill > 0.0 => fill,
            _ => close.get(t - 1, col) * factor.get(t - 1, col) / factor.get(t, col),
        };
        let above_0 = |price: f64| if price > 0.0 { price } else { f64::NAN };
        (0..self.market.stocks()).map(|col| above_0(price(col))).collect()
    }

    /// The price an order of col fills at today; None without a bar.
    fn fill_price(&self, col: usize) -> Option<f64> {
        let price = self.prices.get(self.t, col);
        (self.market.traded.get(self.t, col) && price > 0.0).then_some(price)
    }

    /// The closed days' records.
    pub fn ledger(&self) -> Result<&Ledger> {
        if self.open {
            return Err(turn("a day is open: end() it before taking the ledger"));
        }
        Ok(&self.ledger)
    }

    /// The closed days' records, the account being done.
    pub fn into_ledger(self) -> Result<Ledger> {
        self.ledger()?;
        Ok(self.ledger)
    }

    /// Open row t, the day after the last: the holdings scaled by the change of their factor, all of them sellable,
    /// then those cleared whose delisting day it is.
    pub fn begin(&mut self, t: usize) -> Result<()> {
        if self.open {
            return Err(turn(format!("cannot open row {t}: a day is open")));
        }
        if t != self.t + 1 || t >= self.market.dates.len() {
            return Err(turn(format!("cannot open row {t}: the last is {}", self.t)));
        }
        let factor = self.market.factor;
        for (col, (held, bought)) in self.held.iter_mut().zip(&mut self.bought).enumerate() {
            let shares = *held + std::mem::take(bought);
            *held = if shares > 0.0 {
                shares * (factor.get(t, col) / factor.get(t - 1, col))
            } else {
                0.0
            };
        }
        (self.t, self.open, self.traded, self.turnover) = (t, true, false, (0, 0));
        match self.exits.remove(&t) {
            Some(due) => self.delist(&due),
            None => Ok(()),
        }
    }

    /// Validate and fill one batch of (column, quantity) at the day's price, every sell before every buy: above 0 buys
    /// shares, below 0 sells them, -inf the whole position. What each got, in the batch's order.
    pub fn trade(&mut self, batch: &[(usize, f64)]) -> Result<&[Order]> {
        self.require_open()?;
        let stocks = self.market.stocks();
        for &(col, qty) in batch {
            if col >= stocks {
                return Err(AccountError::Order(format!("column {col} is outside [0, {stocks})")));
            }
            if qty == 0.0 || qty.is_nan() || qty == f64::INFINITY {
                return Err(AccountError::Order("a quantity is 0, NaN or +inf".into()));
            }
        }
        // every rule a fill needs, before anything fills
        for &(col, _) in batch.iter().filter(|(col, _)| self.market.traded.get(self.t, *col)) {
            self.lot(col)?;
            self.costs(Side::Buy, col, 1, 1)?;
        }
        let sells = (0..batch.len()).filter(|&k| batch[k].1 < 0.0);
        let buys = (0..batch.len()).filter(|&k| batch[k].1 > 0.0);
        let mut done = Vec::with_capacity(batch.len());
        for k in sells.chain(buys) {
            let (col, qty) = batch[k];
            let price = self.fill_price(col);
            let fill = self.fill(col, qty, price)?;
            done.push((k, self.order(col, qty, price, &fill)));
        }
        done.sort_by_key(|&(k, _)| k);
        let first = self.ledger.orders.len();
        self.ledger.orders.extend(done.into_iter().map(|(_, order)| order));
        self.traded = true;
        Ok(&self.ledger.orders[first..])
    }

    /// Close the day: each holding at its raw close, or without a bar at its last one in the run × the change of its
    /// factor since. The equity.
    pub fn end(&mut self) -> Result<f64> {
        self.require_open()?;
        self.open = false;
        let first = self.ledger.positions.len();
        for col in 0..self.held.len() {
            let shares = self.held[col] + self.bought[col];
            if shares > 0.0 {
                self.ledger.positions.push(Holding {
                    row: self.t,
                    col,
                    shares,
                    value: shares * self.mark(col),
                });
            }
        }
        let values: Vec<f64> = self.ledger.positions[first..].iter().map(|held| held.value).collect();
        self.equity = yuan(self.cash) + numpy::sum(&values);
        self.ledger.daily.push(Day {
            row: self.t,
            equity: self.equity,
            cash: yuan(self.cash),
            bought: yuan(self.turnover.0),
            sold: yuan(self.turnover.1),
        });
        Ok(self.equity)
    }

    // ------------------------------------------------------------ delistings

    /// Clear the holdings of due at their share of the last close, without costs: the cash counts as sold, and what was
    /// written off leaves today's equity.
    fn delist(&mut self, due: &[Exit]) -> Result<()> {
        let (mut worth, mut returned) = (Vec::new(), 0);
        for &Exit {
            col,
            treatment,
            recovery,
        } in due
        {
            let shares = self.held[col];
            if shares <= 0.0 {
                continue;
            }
            let mark = self.mark(col);
            let (price, value) = (mark * recovery, shares * mark);
            let cash = proceeds(shares, li(price))?;
            let reason = match treatment {
                Treatment::WriteDown => Reason::DelistWriteDown,
                _ => Reason::DelistExit,
            };
            let fill = Fill {
                status: Status::Filled,
                ..Fill::of(shares, cash, [0; 4], Some(reason))
            };
            let order = self.order(col, -shares, Some(price), &fill);
            self.ledger.orders.push(order);
            self.ledger.delisted.push(Cleared {
                row: self.t,
                col,
                treatment,
                shares,
                value,
                cash: yuan(cash),
            });
            self.held[col] = 0.0;
            worth.push(value);
            returned = add(returned, cash)?;
        }
        self.cash = add(self.cash, returned)?;
        self.turnover.1 = returned;
        self.equity -= numpy::sum(&worth) - yuan(returned);
        Ok(())
    }

    // ------------------------------------------------------------ one order

    /// The record of an order of qty shares (< 0 sells) that got fill.
    fn order(&self, col: usize, qty: f64, price: Option<f64>, fill: &Fill) -> Order {
        let amount = self.market.amount.get(self.t, col);
        let [commission, stamp_tax, transfer_fee, slippage] = fill.costs.map(yuan);
        Order {
            row: self.t,
            col,
            status: fill.status,
            side: if qty < 0.0 { "sell" } else { "buy" },
            requested: qty.abs(),
            shares: fill.shares,
            price,
            value: yuan(fill.value),
            day_amount: (!amount.is_nan()).then_some(amount),
            commission,
            stamp_tax,
            transfer_fee,
            slippage,
            reason: fill.reason,
        }
    }

    /// Validate and fill an order at price; the first check it fails names the reason.
    fn fill(&mut self, col: usize, qty: f64, price: Option<f64>) -> Result<Fill> {
        let sell = qty < 0.0;
        if sell && self.held[col] + self.bought[col] <= 0.0 {
            return Ok(Fill::rejected(Reason::NoPosition));
        }
        let Some(price) = price else {
            return Ok(Fill::rejected(Reason::NoBar));
        };
        let up = self.market.limit_up.get(self.t, col);
        let down = self.market.limit_down.get(self.t, col);
        if up.is_nan() {
            return Ok(Fill::rejected(Reason::LimitUnknown));
        }
        if sell && price <= down {
            return Ok(Fill::rejected(Reason::LimitDown));
        }
        if !sell && price >= up {
            return Ok(Fill::rejected(Reason::LimitUp));
        }
        if sell {
            self.sell(col, -qty, li(price))
        } else {
            self.buy(col, qty, li(price))
        }
    }

    #[allow(clippy::float_cmp)] // max_sell hands the whole position back as it is
    fn sell(&mut self, col: usize, asked: f64, li: i64) -> Result<Fill> {
        let held = self.held[col];
        if held <= 0.0 {
            return Ok(Fill::rejected(Reason::T1));
        }
        let shares = max_sell(self.lot(col)?, asked.min(held), held);
        if shares == 0.0 {
            return Ok(Fill::rejected(Reason::Lot));
        }
        let (value, costs) = (proceeds(shares, li)?, self.costs(Side::Sell, col, whole(shares), li)?);
        let cash = pay(add(self.cash, value)?, &costs).ok_or(AccountError::Overflow)?;
        if cash < 0 {
            return Ok(Fill::rejected(Reason::Cash));
        }
        self.cash = cash;
        self.turnover.1 = add(self.turnover.1, value)?;
        self.held[col] = if shares == held { 0.0 } else { held - shares };
        let short = asked > held && self.bought[col] > 0.0;
        Ok(Fill::of(shares, value, costs, short.then_some(Reason::T1)))
    }

    fn buy(&mut self, col: usize, asked: f64, li: i64) -> Result<Fill> {
        let lot = self.lot(col)?;
        let want = max_buy(lot, whole(asked));
        if want == 0 {
            return Ok(Fill::rejected(Reason::Lot));
        }
        let Some((size, costs)) = self.affordable(col, li, lot, want)? else {
            return Ok(Fill::rejected(Reason::Cash));
        };
        let value = size * li; // the cash pays for it and its costs
        self.cash = pay(self.cash - value, &costs).ok_or(AccountError::Overflow)?;
        self.turnover.0 = add(self.turnover.0, value)?;
        self.bought[col] += size as f64;
        let short = (size < want).then_some(Reason::Cash);
        Ok(Fill::of(size as f64, value, costs, short))
    }

    /// The largest valid buy of at most want shares at li 厘 that the cash pays for with its costs, and those costs;
    /// want first.
    fn affordable(&self, col: usize, li: i64, lot: &Lot, want: i64) -> Result<Option<(i64, [i64; 4])>> {
        if let Some(costs) = self.payable(col, want, li)? {
            return Ok(Some((want, costs)));
        }
        let top = max_buy(lot, want.min(self.cash / li));
        let mut best = None;
        // the cost grows with the size: steps of the lot up to low are payable, those above high are not
        let (mut low, mut high) = (-1, if top > 0 { (top - lot.min_qty) / lot.step } else { -1 });
        while low < high {
            let middle = low + (high - low + 1) / 2;
            let size = lot.min_qty + middle * lot.step;
            match self.payable(col, size, li)? {
                Some(costs) => (best, low) = (Some((size, costs)), middle),
                None => high = middle - 1,
            }
        }
        Ok(best)
    }

    /// The costs of buying size shares at li 厘 when the cash pays for both.
    fn payable(&self, col: usize, size: i64, li: i64) -> Result<Option<[i64; 4]>> {
        let Some(value) = size.checked_mul(li).filter(|&value| value <= self.cash) else {
            return Ok(None);
        };
        let costs = self.costs(Side::Buy, col, size, li)?;
        let left = pay(self.cash - value, &costs);
        Ok(left.is_some_and(|left| left >= 0).then_some(costs))
    }

    /// Commission, stamp tax, transfer fee and slippage of whole shares at li 厘; all 0 for none.
    fn costs(&self, side: Side, col: usize, shares: i64, li: i64) -> Result<[i64; 4]> {
        if shares == 0 {
            return Ok([0; 4]);
        }
        let value = shares.checked_mul(li).ok_or(AccountError::Overflow)?;
        let (exchange, day) = (self.market.exchanges[col], self.today());
        let fees = trade_fees(RuleBook::packaged(), exchange, day, side, shares, li)
            .ok_or_else(|| no_rule("stamp_tax or transfer_fee", exchange.name(), day))?;
        Ok([
            self.costs.commission(value),
            fees.stamp_tax,
            fees.transfer_fee,
            self.costs.slippage(value),
        ])
    }

    // ------------------------------------------------------------ helpers

    fn today(&self) -> i32 {
        self.market.dates[self.t]
    }

    /// The lot rule of col in force today.
    fn lot(&self, col: usize) -> Result<&'static Lot> {
        let (board, day) = (self.market.boards[col], self.today());
        RuleBook::packaged()
            .lot(board, day)
            .ok_or_else(|| no_rule("lot", board.name(), day))
    }

    /// The last close of col in the run, in today's adjustment: shares held now times it are their value.
    fn mark(&self, col: usize) -> f64 {
        let closed = self.start + 1..self.t + usize::from(!self.open);
        let traded = &self.market.traded.column(col)[closed];
        let Some(k) = traded.iter().rposition(|&traded| traded) else {
            return f64::NAN;
        };
        let (row, factor) = (self.start + 1 + k, self.market.factor);
        self.market.close.get(row, col) * (factor.get(row, col) / factor.get(self.t, col))
    }

    fn require_open(&self) -> Result<()> {
        if self.open {
            return Ok(());
        }
        Err(turn("no day is open: call begin(t) first"))
    }
}

fn turn(message: impl Into<String>) -> AccountError {
    AccountError::Turn(message.into())
}

fn no_rule(table: &str, key: &str, day: i32) -> AccountError {
    AccountError::NoRule(format!("no {table} rule for {key} on {}", iso(day)))
}
