//! The preclose of a merged bar whose snapshot gives none (empty or not positive), derived from the code's bar before
//! it, suspensions skipped: its close divided by the factor step when the merged factors have an event between the
//! two bars (2), else its close (1, or 3 when a daily factor table lists an event the factors lack). Without a bar
//! before it the preclose stays empty (-1).

use wq_store::fields::{NA_I32, PRECLOSE_FACTOR_MISSING, PRECLOSE_FROM_CLOSE, PRECLOSE_FROM_FACTOR, PRECLOSE_NONE};

use super::audit::in_force;
use super::factors::Factors;
use super::grid::Grids;

/// Each code's ex_dates as the merge's daily factor tables list them, by column.
pub type Listed = Vec<Vec<i32>>;

/// Fill the preclose of every bar of a wanted cell that has none.
pub fn derive(
    grids: &mut Grids,
    wanted: &dyn Fn(usize, usize) -> bool,
    bar_rows: &[Vec<usize>],
    factors: &Factors,
    listed: &Listed,
    calendar: &[i32],
) {
    for (col, bars) in bar_rows.iter().enumerate() {
        for (at, &row) in bars.iter().enumerate() {
            if grids.preclose.get(row, col) != NA_I32 || !wanted(row, col) {
                continue;
            }
            let Some(&prev) = at.checked_sub(1).map(|i| &bars[i]) else {
                grids.preclose_source.set(row, col, PRECLOSE_NONE);
                continue;
            };
            let (from, to) = (calendar[prev], calendar[row]);
            let between = |days: &[i32]| days.iter().any(|&d| from < d && d <= to);
            let ex_dates: Vec<i32> = factors[col].iter().map(|e| e.0).collect();
            let close = grids.close.get(prev, col);
            let (value, source) = if between(&ex_dates) {
                let step = in_force(&factors[col], to).0 / in_force(&factors[col], from).0;
                (half_up_fen(f64::from(close) / step), PRECLOSE_FROM_FACTOR)
            } else if between(&listed[col]) {
                (close, PRECLOSE_FACTOR_MISSING)
            } else {
                (close, PRECLOSE_FROM_CLOSE)
            };
            grids.preclose.set(row, col, value);
            grids.preclose_source.set(row, col, source);
        }
    }
}

/// A price in 厘 rounded half-up to the fen (the user's rule for a derived preclose), in 厘.
pub fn half_up_fen(li: f64) -> i32 {
    ((li / 10.0 + 0.5).floor() * 10.0) as i32
}

#[cfg(test)]
mod tests {
    use wq_store::Matrix;
    use wq_store::fields::{NA_I32, NA_I64, PRECLOSE_NONE, PRECLOSE_SOURCED};

    use super::*;

    /// One code over days 0..4, a bar on each day in bars with close 10_090 and no preclose on the merged rows.
    fn grids(bars: &[usize], merged: &[usize]) -> Grids {
        let mut g = Grids {
            open: Matrix::filled(4, 1, NA_I32),
            high: Matrix::filled(4, 1, NA_I32),
            low: Matrix::filled(4, 1, NA_I32),
            close: Matrix::filled(4, 1, NA_I32),
            preclose: Matrix::filled(4, 1, NA_I32),
            preclose_source: Matrix::filled(4, 1, PRECLOSE_NONE),
            volume: Matrix::filled(4, 1, NA_I64),
            amount: Matrix::filled(4, 1, f64::NAN),
            turn: Matrix::filled(4, 1, f64::NAN),
            tradestatus: Matrix::filled(4, 1, -1),
            st: Matrix::filled(4, 1, -1),
        };
        for &row in bars {
            g.close.set(row, 0, 10_090);
            if !merged.contains(&row) {
                g.preclose.set(row, 0, 10_090);
                g.preclose_source.set(row, 0, PRECLOSE_SOURCED);
            }
        }
        g
    }

    /// The (preclose, preclose_source) of row 3 after derive, with bars on rows 0 and 3, row 3 merged.
    fn derived(factors: Vec<(i32, f64)>, listed: Vec<i32>) -> (i32, i8) {
        let mut g = grids(&[0, 3], &[3]);
        derive(
            &mut g,
            &|row, _| row == 3,
            &[vec![0, 3]],
            &vec![factors],
            &vec![listed],
            &[100, 101, 102, 103],
        );
        (g.preclose.get(3, 0), g.preclose_source.get(3, 0))
    }

    #[test]
    fn without_an_event_since_the_bar_before_a_missing_preclose_is_that_bar_s_close() {
        assert_eq!(derived(vec![(50, 1.0)], vec![]), (10_090, PRECLOSE_FROM_CLOSE));
    }

    #[test]
    fn after_an_event_it_is_that_close_over_the_factor_step_rounded_half_up_to_the_fen() {
        assert_eq!(
            derived(vec![(50, 1.0), (102, 2.0)], vec![]),
            (5_050, PRECLOSE_FROM_FACTOR)
        );
    }

    #[test]
    fn an_event_on_the_bar_before_s_own_day_is_not_after_it() {
        assert_eq!(derived(vec![(100, 2.0)], vec![]), (10_090, PRECLOSE_FROM_CLOSE));
    }

    #[test]
    fn an_event_a_daily_factor_table_lists_and_the_factors_lack_keeps_the_close_marked_3() {
        assert_eq!(derived(vec![(50, 1.0)], vec![103]), (10_090, PRECLOSE_FACTOR_MISSING));
    }

    #[test]
    fn a_first_bar_keeps_no_preclose_and_rows_not_merged_are_left_alone() {
        let mut g = grids(&[1, 2], &[1]);
        g.preclose.set(2, 0, NA_I32); // a stored bar without a preclose, not merged now
        g.preclose_source.set(2, 0, PRECLOSE_NONE);
        derive(
            &mut g,
            &|row, _| row == 1,
            &[vec![1, 2]],
            &vec![vec![]],
            &vec![vec![]],
            &[100, 101, 102, 103],
        );
        assert_eq!(g.preclose.column(0), [NA_I32; 4]);
        assert_eq!(g.preclose_source.column(0), [PRECLOSE_NONE; 4]);
    }
}
