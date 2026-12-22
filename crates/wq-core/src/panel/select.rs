//! A panel's rows and columns: the trading days between two days, and the codes asked for or every code the version
//! holds, sorted by code (wequant.panel.panel's _row_range and _columns).

use std::collections::HashSet;
use std::ops::Range;

use wq_store::Store;
use wq_store::date::iso;
use wq_store::pytext::repr_str;

use super::error::{PanelError, Result};

/// The calendar rows of the trading days in [start, end], both included; either end open when None.
pub fn rows(calendar: &[i32], start: Option<i32>, end: Option<i32>) -> Result<Range<usize>> {
    let lo = start.map_or(0, |day| calendar.partition_point(|&d| d < day));
    let hi = end.map_or(calendar.len(), |day| calendar.partition_point(|&d| d <= day));
    if lo >= hi {
        let shown = |day: Option<i32>| day.map_or("None".to_string(), iso);
        let message = format!("no trading day in [{}, {}]", shown(start), shown(end));
        return Err(PanelError::not_in_panel("not_a_trading_day", message));
    }
    Ok(lo..hi)
}

/// The axis columns of the panel's codes, in the panel's order: the codes given, in their order; without them every
/// code the version holds, sorted by code, as Python's panel orders the securities table. The App's axis keeps its own
/// order (codes by first day, docs/app-format.md); the panel never shows it.
pub fn columns(store: &Store, codes: Option<&[String]>) -> Result<Vec<usize>> {
    let securities = store.securities()?;
    let held = |col: usize| securities[col].is_some();
    let Some(codes) = codes else {
        let mut cols: Vec<usize> = (0..securities.len()).filter(|&col| held(col)).collect();
        cols.sort_by(|&a, &b| store.codes()[a].as_bytes().cmp(store.codes()[b].as_bytes()));
        return Ok(cols);
    };
    if codes.iter().collect::<HashSet<_>>().len() != codes.len() {
        return Err(PanelError::Invalid(format!(
            "duplicate codes in {}",
            listed(codes.iter())
        )));
    }
    let found: Vec<Option<usize>> = codes
        .iter()
        .map(|code| store.column_of(code).filter(|&col| held(col)))
        .collect();
    if found.contains(&None) {
        let unknown = codes
            .iter()
            .zip(&found)
            .filter(|(_, col)| col.is_none())
            .map(|(code, _)| code);
        let message = format!("unknown codes: {}", listed(unknown));
        return Err(PanelError::not_in_panel("unknown_code", message));
    }
    Ok(found.into_iter().flatten().collect())
}

/// A list of codes as Python shows it: ['600000.SH', '000001.SZ'].
fn listed<'a>(codes: impl Iterator<Item = &'a String>) -> String {
    format!("[{}]", codes.map(|code| repr_str(code)).collect::<Vec<_>>().join(", "))
}
