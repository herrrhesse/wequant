//! Each delisted code's classification (wequant.data.delistings.classify), an override before the rule.

use wq_store::fields::TRADED;
use wq_store::{Delisting, Matrix};

use super::{Inputs, Listed};

/// In a name at delisting: a forced delisting.
const FORCED_MARK: char = '退';
/// 厘: a last close below one yuan ends in a forced delisting (面值退市).
const FACE_VALUE: i32 = 1000;

/// Per column, None for a code not held or that has not left the market (no delist_date and data up to the calendar's
/// last day); else the override's kind, or the rule's: suspension for a code without a delist_date that has a
/// list_date or whose data only did not go on (Inputs::not_joined), forced for a name with 退 or a last close below one
/// yuan, merger for a named official delisting, else unknown. The last close is that of the code's last traded day.
pub fn kinds(inputs: &Inputs, status: &Matrix<i8>) -> Vec<Option<Delisting>> {
    let end = inputs.calendar.last().copied();
    let rows = inputs.calendar.len();
    let classify = |col: usize, listed: &Listed| {
        let left = listed.delist_date.is_some() || end.is_some_and(|e| listed.last_date < e);
        if !left {
            return None;
        }
        if let Some(given) = &inputs.overrides[col] {
            return Some(Delisting {
                kind: given.kind.clone(),
                by: "override".into(),
                evidence: Some(given.evidence.clone()),
                source: Some(given.source.clone()),
            });
        }
        let last_close = (0..rows)
            .rev()
            .find(|&row| status.get(row, col) == TRADED)
            .map(|row| inputs.close.get(row, col));
        Some(Delisting {
            kind: rule(listed, inputs.not_joined.contains(&col), last_close).into(),
            by: "rule".into(),
            evidence: None,
            source: None,
        })
    };
    let held = inputs.securities.iter().enumerate();
    held.map(|(col, listed)| listed.as_ref().and_then(|l| classify(col, l)))
        .collect()
}

fn rule(listed: &Listed, not_joined: bool, last_close: Option<i32>) -> &'static str {
    let named = listed.name.as_deref();
    if listed.delist_date.is_none() && (listed.list_date.is_some() || not_joined) {
        "suspension"
    } else if named.is_some_and(|n| n.contains(FORCED_MARK)) || last_close.is_some_and(|c| c < FACE_VALUE) {
        "forced"
    } else if listed.delist_date.is_some() && named.is_some() {
        "merger"
    } else {
        "unknown"
    }
}
