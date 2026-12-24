//! Days as the files hold them: i32 days since 1970-01-01, the proleptic Gregorian calendar (numpy's datetime64[D]).

use std::time::{SystemTime, UNIX_EPOCH};

/// Days since 1970-01-01 of a civil date (H. Hinnant's days_from_civil).
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i32 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) as i32
}

/// (year, month, day) of days since 1970-01-01.
pub fn civil_from_days(days: i32) -> (i32, u32, u32) {
    let z = i64::from(days) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + i64::from(month <= 2)) as i32, month, day)
}

pub fn year_of(days: i32) -> i32 {
    civil_from_days(days).0
}

/// YYYY-MM-DD.
pub fn iso(days: i32) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days of a YYYY-MM-DD date; None when it is not one.
pub fn parse_iso(text: &str) -> Option<i32> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year: i32 = text[0..4].parse().ok()?;
    let month: u32 = text[5..7].parse().ok()?;
    let day: u32 = text[8..10].parse().ok()?;
    let days = days_from_civil(year, month, day);
    (civil_from_days(days) == (year, month, day)).then_some(days)
}

/// The current UTC time as YYYY-MM-DDTHH:MM:SS+00:00, the form the Python store stamps manifests with.
pub fn utc_now() -> String {
    timestamp(now_seconds())
}

/// Seconds since 1970-01-01T00:00:00Z, now.
pub fn now_seconds() -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    #[cfg(feature = "test-clock")]
    let now = now + crate::test_clock::ahead_now();
    now
}

/// secs as YYYY-MM-DDTHH:MM:SS+00:00.
pub fn timestamp(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    format!(
        "{}T{:02}:{:02}:{:02}+00:00",
        iso(days as i32),
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Seconds since 1970-01-01T00:00:00Z of YYYY-MM-DDTHH:MM:SS, then optional fractional seconds (dropped), then Z or
/// an offset ±HH:MM: the stamps both writers put in version files. None for anything else, a time without a zone
/// included.
pub fn parse_timestamp(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() < 20 || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let day = i64::from(parse_iso(text.get(..10)?)?);
    let part = |r: std::ops::Range<usize>, max: i64| -> Option<i64> {
        let digits = text.get(r)?;
        let n: i64 = digits
            .bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| digits.parse().ok())??;
        (n <= max).then_some(n)
    };
    let (h, m, s) = (part(11..13, 23)?, part(14..16, 59)?, part(17..19, 59)?);
    let mut rest = text.get(19..)?;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &frac[digits..];
    }
    let offset = match rest.as_bytes() {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let digits = [h1, h2, m1, m2].map(|c| c.is_ascii_digit().then(|| i64::from(c - b'0')));
            let [Some(h1), Some(h2), Some(m1), Some(m2)] = digits else {
                return None;
            };
            let (hours, minutes) = (h1 * 10 + h2, m1 * 10 + m2);
            if minutes > 59 {
                return None;
            }
            let secs = hours * 3600 + minutes * 60;
            if *sign == b'+' { secs } else { -secs }
        }
        _ => return None,
    };
    Some(day * 86_400 + h * 3600 + m * 60 + s - offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_read_as_both_writers_write_them() {
        let t = parse_timestamp("2026-01-01T00:00:00+00:00").unwrap();
        assert_eq!(t, i64::from(days_from_civil(2026, 1, 1)) * 86_400);
        assert_eq!(timestamp(t), "2026-01-01T00:00:00+00:00");
        assert_eq!(parse_timestamp("2026-01-01T08:00:00+08:00"), Some(t));
        assert_eq!(parse_timestamp("2025-12-31T23:30:00-00:30"), Some(t));
        assert_eq!(parse_timestamp("2026-01-01T00:00:00.123456Z"), Some(t));
        let now = now_seconds();
        assert_eq!(parse_timestamp(&timestamp(now)), Some(now));
        for bad in [
            "2026-01-01T00:00:00",
            "2026-01-01 00:00:00+00:00",
            "2026-02-30T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:00+0800",
            "2026-01-01T00:00:00.Z",
            "2026-01-01T0a:00:00Z",
            "2026-01-01T00:00:0\u{e9}Z",
            "2026-01-01T00:00:00+\u{e9}:00",
        ] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn days_and_dates_agree_with_numpy() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 4), 10_960); // np.datetime64("2000-01-04").astype(int)
        assert_eq!(days_from_civil(2026, 11, 6), 20_763);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
        for days in -800_000..800_000 {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(iso(20_763), "2026-11-06");
        assert_eq!(parse_iso("2024-02-29"), Some(days_from_civil(2024, 2, 29)));
        assert_eq!(parse_iso("2023-02-29"), None);
        assert_eq!(year_of(days_from_civil(2024, 12, 31)), 2024);
    }
}
