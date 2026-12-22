//! What an account reads of the market: a panel's days, stocks, prices, limits and delistings.

use wq_rules::{Board, Exchange};
use wq_store::Matrix;

use crate::panel::{Delisted, Panel, PanelError};

/// A panel as an account reads it, day × stock; prices and amounts in yuan, NaN where a stock did not trade.
pub struct Market<'a> {
    pub dates: &'a [i32],
    pub boards: Vec<Board>,
    pub exchanges: Vec<Exchange>,
    pub traded: &'a Matrix<bool>,
    pub open: &'a Matrix<f64>,
    pub close: &'a Matrix<f64>,
    pub amount: &'a Matrix<f64>,
    /// The back-adjustment factor in force, never NaN.
    pub factor: &'a Matrix<f64>,
    /// NaN where the limit is unknown, infinite where there is none.
    pub limit_up: &'a Matrix<f64>,
    pub limit_down: &'a Matrix<f64>,
    pub delistings: Vec<Delisted>,
}

impl<'a> Market<'a> {
    pub fn of(panel: &'a Panel<'_>) -> Result<Market<'a>, PanelError> {
        let unknown = |what: &str, name: &str| PanelError::Invalid(format!("no {what} is called {name:?}"));
        let boards = panel.boards().into_iter();
        let exchanges = panel.exchanges().into_iter();
        Ok(Market {
            dates: panel.dates(),
            boards: boards
                .map(|name| Board::parse(name).ok_or_else(|| unknown("board", name)))
                .collect::<Result<_, _>>()?,
            exchanges: exchanges
                .map(|name| Exchange::parse(name).ok_or_else(|| unknown("exchange", name)))
                .collect::<Result<_, _>>()?,
            traded: panel.traded()?,
            open: panel.raw("open")?,
            close: panel.raw("close")?,
            amount: panel.raw("amount")?,
            factor: panel.factor()?,
            limit_up: panel.limit_up_price()?,
            limit_down: panel.limit_down_price()?,
            delistings: panel.delistings()?,
        })
    }

    /// How many stocks it has.
    pub fn stocks(&self) -> usize {
        self.boards.len()
    }

    /// The prices orders fill at, by an execution's price.
    pub(super) fn fill_prices(&self, price: &str) -> &'a Matrix<f64> {
        if price == "close" { self.close } else { self.open }
    }
}
