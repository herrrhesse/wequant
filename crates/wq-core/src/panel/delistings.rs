//! The panel's stocks that left the market, or look as if they did, and the trading day on which an account handles a
//! holding of each (wequant.data.delistings.classify). Their kinds are the version's own, set when it was written.

use wq_store::Security;
use wq_store::date::parse_iso;
use wq_store::fields::TRADED;

use super::{Panel, Result};

/// A stock of the panel that left the market.
#[derive(Clone, Debug, PartialEq)]
pub struct Delisted {
    /// Its column on the panel.
    pub col: usize,
    /// The trading day at whose open a holding is handled; None until the calendar reaches it.
    pub day: Option<i32>,
    /// day follows last_date, as the stock has no official dates; never of one that is only suspended.
    pub approximate: bool,
    /// The calendar's row of its last bar; None for a stock that never traded.
    pub last_bar: Option<usize>,
    /// One of wq_store::delistings::KINDS.
    pub kind: String,
}

impl Panel<'_> {
    /// The panel's delisted stocks, by column.
    pub fn delistings(&self) -> Result<Vec<Delisted>> {
        let left = self.held.iter().enumerate();
        let left: Vec<(usize, &Security, &str)> = left
            .filter_map(|(col, security)| Some((col, *security, security.delisting.as_ref()?.kind.as_str())))
            .collect();
        let columns: Vec<usize> = left.iter().map(|&(col, ..)| self.cols[col]).collect();
        let calendar = self.store.calendar();
        let status = self.store.field::<i8>("status")?;
        let status = status.matrix_cols(0..calendar.len(), &columns)?;
        let found = left.into_iter().enumerate().map(|(k, (col, security, kind))| {
            let guessed = security.list_date.is_none() && kind != "suspension";
            let last_bar = status.column(k).iter().rposition(|&status| status == TRADED);
            Ok(Delisted {
                col,
                day: calendar.get(row(security, guessed, calendar, last_bar)?).copied(),
                approximate: guessed,
                last_bar,
                kind: kind.to_string(),
            })
        });
        found.collect()
    }
}

/// The calendar row of the day: with official dates the first on or after the delisting date and after the last bar,
/// guessed the first after last_date; the calendar's length while it has no such day.
fn row(security: &Security, guessed: bool, calendar: &[i32], last_bar: Option<usize>) -> Result<usize> {
    if guessed {
        let last = day(security, &security.last_date)?;
        return Ok(calendar.partition_point(|&d| d <= last));
    }
    let Some(date) = &security.delist_date else {
        return Ok(calendar.len()); // still listed: a long suspension
    };
    let date = day(security, date)?;
    let official = calendar.partition_point(|&d| d < date);
    Ok(official.max(last_bar.map_or(0, |row| row + 1)))
}

/// A day as meta/securities writes it.
fn day(security: &Security, text: &str) -> Result<i32> {
    parse_iso(text).ok_or_else(|| {
        let message = format!("{}: {text:?} is no day", security.code);
        let path = "meta/securities".into();
        wq_store::Error::Format { path, message }.into()
    })
}
