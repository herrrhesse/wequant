//! The two timestamps the client writes, without a date-time dependency.

use std::time::{SystemTime, UNIX_EPOCH};

/// (year, month, day) of a day counted from 1970-01-01 (Howard Hinnant's civil_from_days).
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Days from 1970-01-01 to (year, month, day) (Howard Hinnant's days_from_civil); the fake server's and the tests'.
#[cfg(any(test, feature = "fake"))]
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(feature = "test-clock")]
static NOW: std::sync::OnceLock<fn() -> i64> = std::sync::OnceLock::new();

/// From now on the time is what now says, in seconds since 1970-01-01T00:00:00Z; the first one asked for stays.
#[cfg(feature = "test-clock")]
pub fn follow(now: fn() -> i64) {
    NOW.get_or_init(|| now);
}

fn now_seconds() -> i64 {
    #[cfg(feature = "test-clock")]
    if let Some(now) = NOW.get() {
        return now();
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parts(offset_seconds: i64) -> (i64, u32, u32, i64, i64, i64) {
    let now = now_seconds() + offset_seconds;
    let (year, month, day) = civil(now.div_euclid(86_400));
    let second = now.rem_euclid(86_400);
    (year, month, day, second / 3600, second / 60 % 60, second % 60)
}

/// Now in UTC, `2026-12-12T08:00:00Z`.
pub(crate) fn utc_now() -> String {
    let (y, mo, d, h, mi, s) = parts(0);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Today in Shanghai, `2026-12-12`.
pub(crate) fn shanghai_day() -> String {
    let (y, mo, d, ..) = parts(8 * 3600);
    format!("{y:04}-{mo:02}-{d:02}")
}

/// Now in Shanghai (UTC+8, no daylight saving), `20261212160000`, as logout's timestamp.
pub(crate) fn shanghai_stamp() -> String {
    let (y, mo, d, h, mi, s) = parts(8 * 3600);
    format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        for days in [-800_000, -1, 0, 11_016, 20_000, 2_932_896] {
            let (y, m, d) = civil(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(shanghai_stamp().len(), 14);
        assert_eq!(utc_now().len(), 20);
    }
}
