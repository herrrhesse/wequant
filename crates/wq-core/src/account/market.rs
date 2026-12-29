//! What an account reads of the market: a panel's days, stocks, prices, limits and delistings.

use wq_rules::{Board, Exchange};
use wq_store::Matrix;

use crate::panel::{Delisted, Panel, PanelError, Reader};

/// A panel as an account reads it, day × stock; prices and amounts in yuan, NaN where a stock did not trade.
pub struct Market<'a> {
    pub dates: &'a [i32],
    pub boards: Vec<Board>,
    pub exchanges: Vec<Exchange>,
    pub traded: &'a Matrix<bool>,
    pub open: Reader<'a>,
    pub close: Reader<'a>,
    pub amount: Reader<'a>,
    /// The back-adjustment factor in force, never NaN.
    pub factor: Reader<'a>,
    /// NaN where the limit is unknown, infinite where there is none.
    pub limit_up: Reader<'a>,
    pub limit_down: Reader<'a>,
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
            open: panel.read_price("open")?,
            close: panel.read_price("close")?,
            amount: panel.read_amount()?,
            factor: panel.read_factor()?,
            limit_up: panel.read_limit_up()?,
            limit_down: panel.read_limit_down()?,
            delistings: panel.delistings()?,
        })
    }

    /// How many stocks it has.
    pub fn stocks(&self) -> usize {
        self.boards.len()
    }

    /// The prices orders fill at, by an execution's price.
    pub(super) fn fill_prices(&self, price: &str) -> &Reader<'a> {
        if price == "close" { &self.close } else { &self.open }
    }
}
