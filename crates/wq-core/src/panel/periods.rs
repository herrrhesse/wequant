//! Weekly and monthly bars made from the daily ones (wequant/panel/periods.py), and their values placed back on the
//! trading days. A stock's bar of a natural week or month takes its first open, highest high, lowest low, last close
//! and summed volume and amount over the days it traded in it; its preclose is the close of its previous bar, else the
//! daily preclose of its first day. A period ends on the row whose next trading day falls in another period, and a
//! value computed on the bars reaches the days from the day its period ends.
//!
//! Python gathers most periods from a cache of the store's whole calendar; each period it reads holds the same days as
//! the panel's own, so gathering every period from the panel's days gives the same cells, bit for bit.

use std::sync::OnceLock;

use wq_store::Matrix;
use wq_store::date::civil_from_days;

use super::{PRICE_FIELDS, Panel, RAW_FIELDS, Result, memo};

/// A natural week (Monday to Sunday) or month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Week,
    Month,
}

impl Period {
    /// Its name as expressions write it.
    pub fn name(self) -> &'static str {
        match self {
            Period::Week => "week",
            Period::Month => "month",
        }
    }

    /// The period day falls in: the Monday of its week, or its month counted from 1970-01.
    fn key(self, day: i32) -> i32 {
        match self {
            Period::Week => day - weekday(day),
            Period::Month => {
                let (year, month, _) = civil_from_days(day);
                (year - 1970) * 12 + month as i32 - 1
            }
        }
    }
}

/// Monday 0 to Sunday 6; day 0, 1970-01-01, was a Thursday.
fn weekday(day: i32) -> i32 {
    (day + 3).rem_euclid(7)
}

/// The weekday after day (numpy's busday_offset(day, 1, roll="forward")): the next trading day as estimated when no
/// calendar knows it.
pub fn following_day(day: i32) -> i32 {
    let next_weekday = |mut d: i32| {
        while weekday(d) >= 5 {
            d += 1;
        }
        d
    };
    next_weekday(next_weekday(day) + 1)
}

/// The rows whose next trading day falls in another period; the last row's next day is after when known, else the
/// weekday after it.
pub fn period_ends(dates: &[i32], period: Period, after: Option<i32>) -> Vec<bool> {
    let Some(&last) = dates.last() else {
        return Vec::new();
    };
    let next = after.unwrap_or_else(|| following_day(last));
    let nexts = dates[1..].iter().chain([&next]);
    dates
        .iter()
        .zip(nexts)
        .map(|(&day, &next)| period.key(day) != period.key(next))
        .collect()
}

/// The first row of each period the dates fall in, ascending.
pub fn starts(dates: &[i32], period: Period) -> Vec<usize> {
    (0..dates.len())
        .filter(|&row| row == 0 || period.key(dates[row]) != period.key(dates[row - 1]))
        .collect()
}

/// The rows of a panel's ended periods, and their bars once read.
pub(super) struct Frame {
    first_rows: Vec<usize>,
    ends: Vec<bool>,
    end_rows: Vec<usize>,
    dates: Vec<i32>,
    raw: [OnceLock<Matrix<f64>>; 7],
    adjusted: [OnceLock<Matrix<f64>>; 5],
    sources: OnceLock<Matrix<i32>>,
}

impl Frame {
    pub(super) fn new(dates: &[i32], period: Period, after: Option<i32>) -> Frame {
        let ends = period_ends(dates, period, after);
        let end_rows: Vec<usize> = (0..ends.len()).filter(|&row| ends[row]).collect();
        let mut first_rows = starts(dates, period);
        first_rows.truncate(end_rows.len()); // every period but the last has ended
        Frame {
            first_rows,
            dates: end_rows.iter().map(|&row| dates[row]).collect(),
            ends,
            end_rows,
            raw: Default::default(),
            adjusted: Default::default(),
            sources: OnceLock::new(),
        }
    }
}

/// A panel's ended weeks or months as bars, (P, N) grids an expression reads as it reads a panel; to_days places a value
/// of each bar back on the panel's days.
pub struct PeriodView<'p, 's> {
    panel: &'p Panel<'s>,
    period: Period,
    frame: &'p Frame,
}

impl<'p, 's> PeriodView<'p, 's> {
    pub(super) fn new(panel: &'p Panel<'s>, period: Period, frame: &'p Frame) -> PeriodView<'p, 's> {
        PeriodView { panel, period, frame }
    }

    pub fn period(&self) -> Period {
        self.period
    }

    /// The day each ended period ends on.
    pub fn dates(&self) -> &[i32] {
        &self.frame.dates
    }

    pub fn codes(&self) -> &[String] {
        self.panel.codes()
    }

    /// Per panel row: a period ends on it.
    pub fn ends(&self) -> &[bool] {
        &self.frame.ends
    }

    /// The panel row each ended period starts on.
    pub fn first_rows(&self) -> &[usize] {
        &self.frame.first_rows
    }

    /// The panel row each ended period ends on.
    pub fn end_rows(&self) -> &[usize] {
        &self.frame.end_rows
    }

    /// An unadjusted bar field: yuan, volume in shares; NaN without a bar. A field that is none refuses with the
    /// panel's ValueError, where Python's view raises a KeyError (no service answer reaches it: its callers pass bar
    /// fields only).
    pub fn raw(&self, field: &str) -> Result<&Matrix<f64>> {
        let own = self.panel.raw(field)?;
        let at = RAW_FIELDS.iter().position(|&f| f == field).expect("a raw field");
        memo(&self.frame.raw[at], || self.bars(own, field, false))
    }

    /// A back-adjusted bar field, gathered from the back-adjusted days.
    pub fn adjusted(&self, field: &str) -> Result<&Matrix<f64>> {
        let own = self.panel.adjusted(field)?;
        let at = PRICE_FIELDS.iter().position(|&f| f == field).expect("a price field");
        memo(&self.frame.adjusted[at], || self.bars(own, field, true))
    }

    /// The column has a bar in the period.
    pub fn traded(&self) -> Result<Matrix<bool>> {
        Ok(self.raw("close")?.map(|close| !close.is_nan()))
    }

    /// The bar each day of the panel reads, -1 for none: the column's latest bar among the periods ended on or before
    /// the day.
    pub fn sources(&self) -> Result<&Matrix<i32>> {
        memo(&self.frame.sources, || {
            let traded = self.traded()?;
            let days = self.frame.ends.len();
            let mut found = Vec::with_capacity(days * traded.cols());
            for col in 0..traded.cols() {
                let (mut ended, mut latest) = (0, -1);
                for &end in &self.frame.ends {
                    if end {
                        if traded.get(ended, col) {
                            latest = ended as i32;
                        }
                        ended += 1;
                    }
                    found.push(latest);
                }
            }
            Ok(Matrix::new(days, traded.cols(), found))
        })
    }

    /// Each day's value of the bar it reads; NaN where it reads none or has no bar itself.
    pub fn to_days(&self, values: &Matrix<f64>) -> Result<Matrix<f64>> {
        let (sources, traded) = (self.sources()?, self.panel.traded()?);
        let shape = (values.rows(), values.cols());
        assert_eq!(shape, (self.frame.dates.len(), sources.cols()), "values of every bar");
        let day = |(&source, &bar): (&i32, &bool), col: usize| {
            if source >= 0 && bar {
                values.get(source as usize, col)
            } else {
                f64::NAN
            }
        };
        let data = (0..sources.cols())
            .flat_map(|col| {
                let cells = sources.column(col).iter().zip(traded.column(col));
                cells.map(move |cell| day(cell, col))
            })
            .collect();
        Ok(Matrix::new(sources.rows(), sources.cols(), data))
    }

    /// own gathered over the ended periods; preclose from the previous bar's close.
    fn bars(&self, own: &Matrix<f64>, field: &str, adjusted: bool) -> Result<Matrix<f64>> {
        let traded = self.panel.traded()?;
        let frame = self.frame;
        let days = frame.end_rows.last().map_or(0, |&row| row + 1);
        let gathered = aggregate(own, traded, &frame.first_rows, days, How::of(field));
        if field != "preclose" {
            return Ok(gathered);
        }
        let close = if adjusted {
            self.adjusted("close")?
        } else {
            self.raw("close")?
        };
        Ok(previous(close, &gathered))
    }
}

/// How a bar field gathers the days of its period (Python's AGGREGATE); preclose is its first day's, before previous.
#[derive(Clone, Copy)]
enum How {
    First,
    Max,
    Min,
    Last,
    Sum,
}

impl How {
    fn of(field: &str) -> How {
        match field {
            "open" | "preclose" => How::First,
            "high" => How::Max,
            "low" => How::Min,
            "close" => How::Last,
            _ => How::Sum,
        }
    }
}

/// daily's first days rows gathered over the periods starting at first_rows, on the cells where bars holds; NaN for a
/// column without a bar in the period, and for a sum when one of its bars has no value.
fn aggregate(daily: &Matrix<f64>, bars: &Matrix<bool>, first_rows: &[usize], days: usize, how: How) -> Matrix<f64> {
    let mut out = Vec::with_capacity(first_rows.len() * daily.cols());
    for col in 0..daily.cols() {
        let (values, traded) = (&daily.column(col)[..days], &bars.column(col)[..days]);
        for (period, &start) in first_rows.iter().enumerate() {
            let end = first_rows.get(period + 1).copied().unwrap_or(days);
            out.push(gather(&values[start..end], &traded[start..end], how));
        }
    }
    Matrix::new(first_rows.len(), daily.cols(), out)
}

/// One column's days of one period gathered.
fn gather(values: &[f64], bars: &[bool], how: How) -> f64 {
    let mut on_bars = values.iter().zip(bars).filter(|(_, bar)| **bar).map(|(&v, _)| v);
    match how {
        How::Max => on_bars.fold(f64::NAN, f64::max), // fmax: NaN only when every value is
        How::Min => on_bars.fold(f64::NAN, f64::min),
        How::First => on_bars.next().unwrap_or(f64::NAN),
        How::Last => on_bars.next_back().unwrap_or(f64::NAN),
        How::Sum => sum(values, bars),
    }
}

/// The sum of the values on bars as numpy's add.reduceat makes it: the first value plus the pairwise sum of the rest,
/// days without a bar counted as 0.0 and inf as the largest finite value (nan_to_num). NaN without a bar, and where a
/// bar has no value: a NaN term carries through the sum, as Python's mask of unknown values gives NaN.
fn sum(values: &[f64], bars: &[bool]) -> f64 {
    if !bars.contains(&true) {
        return f64::NAN;
    }
    let terms: Vec<f64> = values
        .iter()
        .zip(bars)
        .map(|(&v, &bar)| if bar { v.clamp(f64::MIN, f64::MAX) } else { 0.0 })
        .collect();
    match terms.split_first() {
        Some((&first, [])) => first,
        Some((&first, rest)) => first + pairwise_sum(rest),
        None => unreachable!("a period has a day"),
    }
}

/// numpy's pairwise sum of up to 128 float64 values (a period has at most 31 days; numpy halves longer runs): from -0.0
/// one by one below 8 values, else eight running sums over blocks of 8, combined in pairs, then the rest one by one.
fn pairwise_sum(values: &[f64]) -> f64 {
    let n = values.len();
    assert!(n <= 128, "a period of {n} days");
    if n < 8 {
        return values.iter().fold(-0.0, |total, &v| total + v);
    }
    let whole = n - n % 8;
    let mut r: [f64; 8] = values[..8].try_into().expect("eight values");
    for block in values[8..whole].as_chunks::<8>().0 {
        for (total, &v) in r.iter_mut().zip(block) {
            *total += v;
        }
    }
    let head = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
    values[whole..].iter().fold(head, |total, &v| total + v)
}

/// Each bar's preclose: the close of the column's previous bar, else first (its first day's daily preclose).
fn previous(close: &Matrix<f64>, first: &Matrix<f64>) -> Matrix<f64> {
    let mut out = Vec::with_capacity(close.rows() * close.cols());
    for col in 0..close.cols() {
        let mut prior = None;
        for (&c, &f) in close.column(col).iter().zip(first.column(col)) {
            out.push(if c.is_nan() { f } else { prior.unwrap_or(f) });
            if !c.is_nan() {
                prior = Some(c);
            }
        }
    }
    Matrix::new(close.rows(), close.cols(), out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wq_store::date::parse_iso;

    fn day(text: &str) -> i32 {
        parse_iso(text).unwrap()
    }

    /// A week runs Monday to Sunday: a Sunday is in the week of the Monday before it.
    #[test]
    fn a_sunday_ends_its_week() {
        let week = |text| Period::Week.key(day(text));
        assert_eq!(week("2024-03-10"), day("2024-03-04"));
        assert_eq!(week("2024-03-11"), day("2024-03-11"));
    }

    /// numpy's busday_offset(day, 1, roll="forward"), measured: Friday to Monday, Saturday to Tuesday (rolled to Monday
    /// first), Wednesday to Thursday.
    #[test]
    fn the_weekday_after_skips_the_weekend() {
        for (from, to) in [
            ("2024-03-08", "2024-03-11"),
            ("2024-03-09", "2024-03-12"),
            ("2024-03-06", "2024-03-07"),
        ] {
            assert_eq!(following_day(day(from)), day(to), "{from}");
        }
    }

    /// A sum counts only the days with a bar: a value on a day without one is left out, a day with a bar but no value
    /// makes it unknown, and so does a period without a bar.
    #[test]
    fn a_sum_counts_the_days_with_a_bar() {
        assert_eq!(sum(&[1.0, 2.0, 4.0], &[true, false, true]), 5.0);
        assert!(sum(&[1.0, f64::NAN, 4.0], &[true, true, true]).is_nan());
        assert_eq!(sum(&[1.0, f64::NAN, 4.0], &[true, false, true]), 5.0);
        assert!(sum(&[1.0, 2.0], &[false, false]).is_nan());
    }

    /// Python's sum of one period (periods.aggregate, numpy's add.reduceat), bit for bit, for every period length up to
    /// 40 days and 64, 127 and 128, on values no order adds exactly (tools/diff/panel_fixtures.py, SUM_LENGTHS).
    #[test]
    fn a_period_s_sum_is_numpy_s_bit_for_bit() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/panel-fixtures/expected.json");
        let text = std::fs::read_to_string(path)
            .expect("the panel fixture: generate it with `uv run python -m tools.fixtures panel`");
        let expected: serde_json::Value = serde_json::from_str(&text).unwrap();
        let float = |bits: &serde_json::Value| f64::from_bits(bits.as_u64().unwrap());
        let cases = expected["sums"].as_array().unwrap();
        for (n, case) in cases.iter().enumerate() {
            let values: Vec<f64> = case["values"].as_array().unwrap().iter().map(float).collect();
            let bars: Vec<bool> = case["bars"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| b.as_bool().unwrap())
                .collect();
            let (found, python) = (sum(&values, &bars), float(&case["sum"]));
            let same = found.to_bits() == python.to_bits() || (found.is_nan() && python.is_nan());
            assert!(same, "case {n} of {} days: {found:e}, Python {python:e}", values.len());
        }
        assert_eq!(cases.len(), 43 * 6, "every length's sets");
    }

    /// numpy 2.5 starts a pairwise sum below 8 values from -0.0, so a sum of negative zeros keeps its sign (measured
    /// with np.add.reduceat); no stored volume or amount is -0.0, so only this test sees it.
    #[test]
    fn a_short_sum_of_negative_zeros_is_negative_zero() {
        assert!(sum(&[-0.0, -0.0], &[true, true]).is_sign_negative());
        assert!(sum(&[-0.0], &[true]).is_sign_negative());
    }
}
