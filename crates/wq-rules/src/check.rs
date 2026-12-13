//! The limit check (wequant.rules.check): a bar outside its price limits becomes a data issue that voids the day's
//! limits.

use crate::limits::{LIMITED, Limit};

/// The data issue kind of a bar outside its limits.
pub const KIND: &str = "limit_breach";
/// Its action: the day's limits read as unknown.
pub const ACTION: &str = "limits_voided";

/// Whether a LIMITED bar's high (厘) lies above its upper limit or its low below its lower one; a missing price
/// breaches nothing.
pub fn breaches(limit: &Limit, high: Option<i64>, low: Option<i64>) -> bool {
    if limit.state != LIMITED {
        return false;
    }
    let above = matches!((high, limit.up), (Some(h), Some(up)) if h > up);
    let below = matches!((low, limit.down), (Some(l), Some(down)) if l < down);
    above || below
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::FREE;

    fn limit(state: i8) -> Limit<'static> {
        Limit {
            up: Some(11_000),
            down: Some(9_000),
            rule: Some("band"),
            state,
        }
    }

    #[test]
    fn a_high_above_the_upper_limit_or_a_low_below_the_lower_breaches() {
        assert!(breaches(&limit(LIMITED), Some(11_010), Some(9_500)));
        assert!(breaches(&limit(LIMITED), Some(10_500), Some(8_990)));
        assert!(!breaches(&limit(LIMITED), Some(11_000), Some(9_000)));
    }

    #[test]
    fn a_bar_without_a_band_breaches_nothing() {
        assert!(!breaches(&limit(FREE), Some(20_000), Some(1_000)));
    }
}
