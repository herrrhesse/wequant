//! The records of a run (wequant/account/ledger.py). A stock is its column on the panel, a day its row; the fields of
//! each record are the columns of Python's frame in their order, and Option is what may be null there. Money is in
//! yuan, a whole number of 厘 divided by 1000.

use crate::account::Treatment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Filled,
    Partial,
    Rejected,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Filled, Status::Partial, Status::Rejected];

    pub fn name(self) -> &'static str {
        match self {
            Status::Filled => "filled",
            Status::Partial => "partial",
            Status::Rejected => "rejected",
        }
    }
}

/// Why an order got less than it asked for, or what cleared a holding at its delisting day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NoPosition,
    NoBar,
    LimitUnknown,
    LimitUp,
    LimitDown,
    /// The shares were bought today.
    T1,
    /// Too few for the board's lot rule.
    Lot,
    Cash,
    DelistWriteDown,
    DelistExit,
}

impl Reason {
    pub const ALL: [Reason; 10] = [
        Reason::NoPosition,
        Reason::NoBar,
        Reason::LimitUnknown,
        Reason::LimitUp,
        Reason::LimitDown,
        Reason::T1,
        Reason::Lot,
        Reason::Cash,
        Reason::DelistWriteDown,
        Reason::DelistExit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Reason::NoPosition => "no_position",
            Reason::NoBar => "no_bar",
            Reason::LimitUnknown => "limit_unknown",
            Reason::LimitUp => "limit_up",
            Reason::LimitDown => "limit_down",
            Reason::T1 => "t1",
            Reason::Lot => "lot",
            Reason::Cash => "cash",
            Reason::DelistWriteDown => "delist_write_down",
            Reason::DelistExit => "delist_exit",
        }
    }
}

/// The base day or a closed day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub row: usize,
    pub equity: f64,
    pub cash: f64,
    pub bought: f64,
    pub sold: f64,
}

/// A stock held at a day's close.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Holding {
    pub row: usize,
    pub col: usize,
    /// Above 0; fractional after an ex-date.
    pub shares: f64,
    pub value: f64,
}

/// An order and what it got, or a holding cleared at its delisting day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub row: usize,
    pub col: usize,
    pub status: Status,
    /// buy or sell.
    pub side: &'static str,
    /// Shares; infinite for the whole position.
    pub requested: f64,
    /// Fractional only on a sale of the whole position.
    pub shares: f64,
    /// The day's raw fill price; None where the stock has no bar.
    pub price: Option<f64>,
    /// Whole shares × price, plus a sold fraction × price half up to the fen.
    pub value: f64,
    /// The stock's traded amount that day.
    pub day_amount: Option<f64>,
    pub commission: f64,
    pub stamp_tax: f64,
    pub transfer_fee: f64,
    pub slippage: f64,
    /// None when filled in full.
    pub reason: Option<Reason>,
}

impl Order {
    /// It clears a holding at its delisting day: no order of a rebalance.
    pub fn forced(&self) -> bool {
        matches!(self.reason, Some(Reason::DelistWriteDown | Reason::DelistExit))
    }
}

/// A holding cleared at its delisting day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cleared {
    pub row: usize,
    pub col: usize,
    /// WriteDown or Exit.
    pub treatment: Treatment,
    pub shares: f64,
    /// The shares at their last close in the day's adjustment.
    pub value: f64,
    /// What it returned.
    pub cash: f64,
}

/// A run's records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    /// The base day, then each closed day.
    pub daily: Vec<Day>,
    /// By day, then column.
    pub positions: Vec<Holding>,
    /// By day: the holdings cleared at its open, then each batch's orders as they were sent.
    pub orders: Vec<Order>,
    pub delisted: Vec<Cleared>,
}
