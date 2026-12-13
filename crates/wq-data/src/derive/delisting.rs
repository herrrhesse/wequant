//! delisting and delisting_days: the delisting period (退市整理期) on the grid (wequant.panel.build.delisting).

use wq_rules::delisting::period_days;
use wq_store::Matrix;

use super::Inputs;

/// The period is the last N bars of a code whose name carries 退 and that has a delist_date, N by the rules in force on
/// its last bar; suspended days have no bar and do not count. On the grid each of those bars holds its day of the
/// period (1 to N), every other cell 0; delisting_days holds N for a code with such bars, else 0.
pub fn delisting(inputs: &Inputs) -> (Matrix<i16>, Vec<i16>) {
    let (rows, cols) = inputs.shape();
    let mut grid = Matrix::filled(rows, cols, 0i16);
    let mut days = vec![0i16; cols];
    for (col, listed) in inputs.securities.iter().enumerate() {
        let Some(listed) = listed else { continue };
        let named = listed.name.as_deref().is_some_and(|n| n.contains('退'));
        if !named || listed.delist_date.is_none() {
            continue;
        }
        let bars: Vec<usize> = (0..rows).filter(|&row| inputs.bar(row, col)).collect();
        let Some(&last) = bars.last() else { continue };
        let n = period_days(inputs.calendar[last]) as i16;
        for (back, &row) in bars.iter().rev().enumerate().take(n.max(0) as usize) {
            grid.set(row, col, n - back as i16);
        }
        if n > 0 {
            days[col] = n;
        }
    }
    (grid, days)
}
