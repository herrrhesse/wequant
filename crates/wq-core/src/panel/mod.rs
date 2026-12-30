//! Date × stock matrices of one store version (wequant/panel/panel.py): the trading days between two days, and the
//! codes asked for or every code the version holds, sorted by code. Each matrix loads on first use; every value is
//! Python's panel's, bit for bit.

mod anomalies;
mod delistings;
mod error;
mod index;
mod periods;
mod reader;
mod select;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use wq_store::date::iso;
use wq_store::fields::{MISSING, NOT_LISTED, SUSPENDED, TRADED};
use wq_store::pytext::repr_str;
use wq_store::{Matrix, Security, Store, views};

pub use anomalies::{AnomalyCell, EXCLUDABLE};
pub use delistings::Delisted;
pub use error::{PanelError, Result};
pub(crate) use periods::starts;
pub use periods::{Period, PeriodView, period_ends, weekday};
pub use reader::Reader;

/// The raw bar fields: Python's RAW_FIELDS, then the turnover rate.
pub const RAW_FIELDS: [&str; 8] = ["open", "high", "low", "close", "preclose", "volume", "amount", "turn"];
/// The price fields, which also come back-adjusted (Python's PRICE_FIELDS).
pub const PRICE_FIELDS: [&str; 5] = ["open", "high", "low", "close", "preclose"];
/// The st grid's value where daily_status has no row (Python's NO_ROW).
const NO_ROW: i8 = -1;

/// What to load: the trading days in [start, end] (either end open when None), the codes given (in their order) or
/// every code the version holds, the anomaly levels whose days read as missing data, and the trading day after the
/// store's last when a published calendar knows it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Load<'a> {
    pub start: Option<i32>,
    pub end: Option<i32>,
    pub codes: Option<&'a [String]>,
    pub exclude: &'a [&'a str],
    pub after: Option<i32>,
}

/// Date × stock matrices of one store version; each loads on first use.
pub struct Panel<'s> {
    store: &'s Store,
    rows: Range<usize>,
    cols: Vec<usize>,
    codes: Vec<String>,
    held: Vec<&'s Security>,
    excluded: Vec<&'static str>,
    following: Option<i32>,
    grids: Grids,
}

/// The matrices loaded so far.
#[derive(Default)]
struct Grids {
    raw: [OnceLock<Matrix<f64>>; RAW_FIELDS.len()],
    adjusted: [OnceLock<Matrix<f64>>; 5],
    factor: OnceLock<Matrix<f64>>,
    status: OnceLock<Matrix<i8>>,
    masks: [OnceLock<Matrix<bool>>; 4],
    st: OnceLock<Matrix<i8>>,
    st_masks: [OnceLock<Matrix<bool>>; 2],
    list_days: OnceLock<Matrix<i16>>,
    delisting: OnceLock<Matrix<i16>>,
    limit_prices: [OnceLock<Matrix<f64>>; 2],
    limit_masks: [OnceLock<Matrix<bool>>; 4],
    anomalies: OnceLock<Vec<AnomalyCell>>,
    periods: [OnceLock<periods::Frame>; 2],
}

impl<'s> Panel<'s> {
    /// The panel of store over load's days and codes (Python's load_panel).
    pub fn load(store: &'s Store, load: Load<'_>) -> Result<Panel<'s>> {
        let rows = select::rows(store.calendar(), load.start, load.end)?;
        let cols = select::columns(store, load.codes)?;
        let excluded = anomalies::exclusion(load.exclude)?;
        let securities = store.securities()?;
        let held: Vec<&Security> = cols
            .iter()
            .map(|&col| securities[col].as_ref().expect("held"))
            .collect();
        let codes = held.iter().map(|security| security.code.clone()).collect();
        let grids = Grids::default();
        Ok(Panel {
            store,
            rows,
            cols,
            codes,
            held,
            excluded,
            following: load.after,
            grids,
        })
    }

    /// The panel of some of its stocks, by column.
    pub fn stocks(&self, cols: &[usize]) -> Result<Panel<'s>> {
        self.part(0..self.rows.len(), cols)
    }

    /// The panel of some of its days, by row.
    pub fn days(&self, rows: Range<usize>) -> Result<Panel<'s>> {
        let cols: Vec<usize> = (0..self.cols.len()).collect();
        self.part(rows, &cols)
    }

    fn part(&self, rows: Range<usize>, cols: &[usize]) -> Result<Panel<'s>> {
        let grids = Grids::default();
        if !self.excluded.is_empty() {
            let at: HashMap<usize, usize> = cols.iter().enumerate().map(|(at, &col)| (col, at)).collect();
            let cells = self.anomalies()?.iter().filter(|cell| rows.contains(&cell.row));
            let cells = cells.filter_map(|cell| {
                Some(AnomalyCell {
                    row: cell.row - rows.start,
                    col: *at.get(&cell.col)?,
                    ..cell.clone()
                })
            });
            let _ = grids.anomalies.set(cells.collect());
        }
        Ok(Panel {
            store: self.store,
            rows: self.rows.start + rows.start..self.rows.start + rows.end,
            cols: cols.iter().map(|&col| self.cols[col]).collect(),
            codes: cols.iter().map(|&col| self.codes[col].clone()).collect(),
            held: cols.iter().map(|&col| self.held[col]).collect(),
            excluded: self.excluded.clone(),
            following: self.following,
            grids,
        })
    }

    /// The panel's trading days, ascending (days since 1970-01-01).
    pub fn dates(&self) -> &[i32] {
        &self.store.calendar()[self.rows.clone()]
    }

    /// The panel's codes, in its column order.
    pub fn codes(&self) -> &[String] {
        &self.codes
    }

    /// The axis column of each of the panel's codes.
    pub fn columns(&self) -> &[usize] {
        &self.cols
    }

    /// Rows of the store's calendar before the panel's first day.
    pub fn calendar_offset(&self) -> usize {
        self.rows.start
    }

    /// What the panel's values depend on besides its days and codes (Python's Panel.key): the version's content and
    /// the anomaly levels read as missing. The content is its version file's digest, not its id, which another data
    /// directory (or this one rebuilt) can give other data; the file names every data file by its content's sha256,
    /// so the limit prices and delisting periods are covered too (Python's key adds its rule book and overrides file).
    pub fn key(&self) -> String {
        format!("{}-x{}", self.store.digest(), self.excluded.join(","))
    }

    /// The trading day after the panel's last: the store's next one, else the one load was given; None when neither
    /// knows it.
    pub fn after(&self) -> Option<i32> {
        self.store.calendar().get(self.rows.end).copied().or(self.following)
    }

    /// Whether the panel's last day is the store's.
    pub fn to_the_end(&self) -> bool {
        self.rows.end == self.store.calendar().len()
    }

    /// The row of a trading day; NotInPanel when it is not one of the panel's days.
    pub fn row(&self, day: i32) -> Result<usize> {
        self.dates().binary_search(&day).map_err(|_| {
            let message = format!("{} is not a trading day of this panel", iso(day));
            PanelError::not_in_panel("not_a_trading_day", message)
        })
    }

    // ------------------------------------------------------------ bars

    /// An unadjusted field: prices and amount in yuan, volume in shares, the turnover rate in percent of the tradable
    /// shares; NaN where the stock did not trade or it is not known.
    pub fn raw(&self, field: &str) -> Result<&Matrix<f64>> {
        let Some(at) = RAW_FIELDS.iter().position(|&f| f == field) else {
            return Err(PanelError::Invalid(format!(
                "{} is not one of {}",
                repr_str(field),
                tuple(&RAW_FIELDS)
            )));
        };
        memo(&self.grids.raw[at], || {
            let grid = match field {
                "volume" => views::shares(&self.matrix(field)?),
                "amount" | "turn" => self.matrix(field)?,
                _ => views::yuan(&self.matrix(field)?),
            };
            self.excluding(grid, f64::NAN)
        })
    }

    /// The back-adjusted price field, raw × factor: for signals, never for execution.
    pub fn adjusted(&self, field: &str) -> Result<&Matrix<f64>> {
        let Some(at) = PRICE_FIELDS.iter().position(|&f| f == field) else {
            return Err(PanelError::Invalid(format!(
                "{} is not a price field {}",
                repr_str(field),
                tuple(&PRICE_FIELDS)
            )));
        };
        memo(&self.grids.adjusted[at], || {
            Ok(self.raw(field)?.zip(self.factor()?, |v, f| v * f))
        })
    }

    /// The back-adjustment factor in force: 1.0 before a code's first event, never NaN.
    pub fn factor(&self) -> Result<&Matrix<f64>> {
        memo(&self.grids.factor, || {
            Ok(views::factor_of(self.store, self.rows.clone(), &self.cols)?)
        })
    }

    /// The board of each code: main, chinext, star or bse.
    pub fn boards(&self) -> Vec<&str> {
        self.held.iter().map(|security| security.board.as_str()).collect()
    }

    /// The exchange of each code: SH, SZ or BJ.
    pub fn exchanges(&self) -> Vec<&str> {
        self.held.iter().map(|security| security.exchange.as_str()).collect()
    }

    // ------------------------------------------------------------ status and masks

    /// NOT_LISTED, TRADED, SUSPENDED or MISSING; descriptive where daily_status has no row.
    pub fn status(&self) -> Result<&Matrix<i8>> {
        memo(&self.grids.status, || {
            self.excluding(self.matrix::<i8>("status")?, MISSING)
        })
    }

    /// status != NOT_LISTED.
    pub fn listed(&self) -> Result<&Matrix<bool>> {
        self.status_mask(0, |s| s != NOT_LISTED)
    }

    /// A bar exists: status == TRADED (point-in-time).
    pub fn traded(&self) -> Result<&Matrix<bool>> {
        self.status_mask(1, |s| s == TRADED)
    }

    /// status == SUSPENDED.
    pub fn suspended(&self) -> Result<&Matrix<bool>> {
        self.status_mask(2, |s| s == SUSPENDED)
    }

    /// status == MISSING: daily_status says traded or a source bar was dropped, and the store has no bar.
    pub fn missing(&self) -> Result<&Matrix<bool>> {
        self.status_mask(3, |s| s == MISSING)
    }

    /// daily_status marks the stock ST.
    pub fn st(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.st_masks[0], || Ok(self.st_grid()?.map(|v| v == 1)))
    }

    /// daily_status has a row for the cell.
    pub fn st_known(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.st_masks[1], || Ok(self.st_grid()?.map(|v| v != NO_ROW)))
    }

    /// Trading days since each code's listing day, that day counted as 1; 0 before it (a lower bound where
    /// list_days_bound).
    pub fn list_days(&self) -> Result<&Matrix<i16>> {
        memo(&self.grids.list_days, || self.matrix::<i16>("list_days"))
    }

    /// The day of the code's delisting period (1 to delisting_days) on its bars in it; 0 elsewhere.
    pub fn delisting(&self) -> Result<&Matrix<i16>> {
        memo(&self.grids.delisting, || self.matrix::<i16>("delisting"))
    }

    /// Trading days of each code's delisting period; 0 without one.
    pub fn delisting_days(&self) -> Vec<i16> {
        self.held.iter().map(|security| security.delisting_days).collect()
    }

    /// The data names the code.
    pub fn named(&self) -> Vec<bool> {
        self.held.iter().map(|security| security.name.is_some()).collect()
    }

    /// list_days is a lower bound: the listing day unknown or before the calendar.
    pub fn list_days_bound(&self) -> Vec<bool> {
        self.held.iter().map(|security| security.list_days_bound).collect()
    }

    /// mask as an ops condition: 1.0/0.0 on traded cells, NaN elsewhere.
    pub fn on_bars(&self, mask: &Matrix<bool>) -> Result<Matrix<f64>> {
        let traded = self.traded()?;
        let shape = |m: &Matrix<bool>| (m.rows(), m.cols());
        assert_eq!(shape(mask), shape(traded), "mask shape != panel shape");
        Ok(traded.zip(mask, |t, m| if t { f64::from(u8::from(m)) } else { f64::NAN }))
    }

    // ------------------------------------------------------------ limits

    /// Yuan: finite where a limit applies, +inf where none does, NaN where unknown or without a bar.
    pub fn limit_up_price(&self) -> Result<&Matrix<f64>> {
        memo(&self.grids.limit_prices[0], || {
            self.excluding(self.limit_price("limit_up", f64::INFINITY)?, f64::NAN)
        })
    }

    /// Yuan: finite where a limit applies, -inf where none does, NaN where unknown or without a bar.
    pub fn limit_down_price(&self) -> Result<&Matrix<f64>> {
        memo(&self.grids.limit_prices[1], || {
            self.excluding(self.limit_price("limit_down", f64::NEG_INFINITY)?, f64::NAN)
        })
    }

    /// A limit rule is known: traded, and a limit applies or none does.
    pub fn limit_known(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.limit_masks[0], || {
            Ok(self.limit_up_price()?.map(|p| !p.is_nan()))
        })
    }

    /// Closed at the up limit; never where no limit applies or it is unknown.
    pub fn limit_up(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.limit_masks[1], || {
            Ok(self.raw("close")?.zip(self.limit_up_price()?, |c, p| c == p))
        })
    }

    /// Closed at the down limit; never where no limit applies or it is unknown.
    pub fn limit_down(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.limit_masks[2], || {
            Ok(self.raw("close")?.zip(self.limit_down_price()?, |c, p| c == p))
        })
    }

    /// 一字板: high == low and closed at a limit.
    pub fn limit_locked(&self) -> Result<&Matrix<bool>> {
        memo(&self.grids.limit_masks[3], || {
            let flat = self.raw("high")?.zip(self.raw("low")?, |h, l| h == l);
            let at_limit = self.limit_up()?.zip(self.limit_down()?, |u, d| u || d);
            Ok(flat.zip(&at_limit, |f, a| f && a))
        })
    }

    // ------------------------------------------------------------ anomalies

    /// The anomaly levels whose days read as missing data, in LEVELS' order.
    pub fn excluded(&self) -> &[&'static str] {
        &self.excluded
    }

    /// Every anomalous cell of the panel, sorted by row, column and kind; excluded where its level is excluded and
    /// its class one a missing day removes.
    pub fn anomalies(&self) -> Result<&[AnomalyCell]> {
        let cells = memo(&self.grids.anomalies, || {
            anomalies::cells(self.store, self.dates(), &self.codes, &self.excluded)
        })?;
        Ok(cells)
    }

    // ------------------------------------------------------------ periods

    /// The panel's ended weeks or months as bars.
    pub fn periods(&self, period: Period) -> PeriodView<'_, 's> {
        let at = period as usize;
        let frame = self.grids.periods[at].get_or_init(|| periods::Frame::new(self.dates(), period, self.after()));
        PeriodView::new(self, period, frame)
    }

    // ------------------------------------------------------------ indexes

    /// Membership of an index_members index: 1 a member, 0 not, -1 outside the index's stored span.
    pub fn member(&self, index: &str) -> Result<Matrix<i8>> {
        Ok(views::member_of(self.store, index, self.rows.clone(), &self.cols)?)
    }

    /// The first start and last end of an index's members, or None when the store has no member of it.
    pub fn index_span(&self, index: &str) -> Result<Option<(i32, i32)>> {
        Ok(views::index_span(self.store, index)?)
    }

    /// An index's close in points on each of the panel's days; NaN where it has no bar.
    pub fn index_close(&self, code: &str) -> Result<Vec<f64>> {
        Ok(views::index_close(self.store, code, self.rows.clone())?)
    }

    // ------------------------------------------------------------ reading

    fn matrix<T: wq_store::GridElement>(&self, name: &str) -> Result<Matrix<T>> {
        Ok(self
            .store
            .field::<T>(name)?
            .matrix_cols(self.rows.clone(), &self.cols)?)
    }

    /// grid with the excluded cells set to fill: what a day without data reads as.
    fn excluding<T: Copy>(&self, mut grid: Matrix<T>, fill: T) -> Result<Matrix<T>> {
        if !self.excluded.is_empty() {
            for cell in self.anomalies()?.iter().filter(|cell| cell.excluded) {
                grid.set(cell.row, cell.col, fill);
            }
        }
        Ok(grid)
    }

    fn status_mask(&self, at: usize, keep: fn(i8) -> bool) -> Result<&Matrix<bool>> {
        memo(&self.grids.masks[at], || Ok(self.status()?.map(keep)))
    }

    fn st_grid(&self) -> Result<&Matrix<i8>> {
        memo(&self.grids.st, || self.matrix::<i8>("st"))
    }

    /// A limit price in yuan from the stored 厘 and limit_state: free where no limit applies, NaN where unknown.
    fn limit_price(&self, name: &str, free: f64) -> Result<Matrix<f64>> {
        Ok(views::limit_yuan(
            &self.matrix(name)?,
            &self.matrix("limit_state")?,
            free,
        ))
    }
}

/// The value in cell, built by build on first use.
fn memo<T>(cell: &OnceLock<T>, build: impl FnOnce() -> Result<T>) -> Result<&T> {
    if let Some(found) = cell.get() {
        return Ok(found);
    }
    let built = build()?;
    Ok(cell.get_or_init(|| built))
}

/// A tuple of names as Python shows it: ('open', 'high').
fn tuple(names: &[&str]) -> String {
    format!(
        "({})",
        names.iter().map(|name| repr_str(name)).collect::<Vec<_>>().join(", ")
    )
}
