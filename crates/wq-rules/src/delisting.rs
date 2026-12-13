//! The delisting period (退市整理期) by the date its rules took effect, read from delisting.toml
//! (wequant.rules.delisting).

use std::sync::OnceLock;

use crate::book::BookError;
use crate::date::days_from_civil;

/// From since on, a delisting period lasts days trading days; source names the rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub id: String,
    pub since: i32,
    pub days: i64,
    pub source: String,
}

/// The packaged periods, by since.
pub fn periods() -> &'static [Period] {
    static PERIODS: OnceLock<Vec<Period>> = OnceLock::new();
    PERIODS.get_or_init(|| parse(crate::DELISTING_TOML).expect("the packaged delisting.toml is valid"))
}

/// The trading days of a delisting period whose last trading day was last: the row in force that day, 0 before the
/// first.
pub fn period_days(last: i32) -> i64 {
    periods()
        .iter()
        .take_while(|p| p.since <= last)
        .last()
        .map_or(0, |p| p.days)
}

/// The [[period]] rows of a delisting.toml, each with exactly id, since, days and source, sorted by since.
pub fn parse(text: &str) -> Result<Vec<Period>, BookError> {
    let raw: toml::Table = text.parse().map_err(|e| BookError(format!("delisting.toml: {e}")))?;
    let rows = raw.get("period").and_then(toml::Value::as_array);
    let rows = rows.ok_or_else(|| BookError("delisting.toml has no [[period]] rows".into()))?;
    let mut found: Vec<Period> = rows.iter().map(period).collect::<Result<_, _>>()?;
    found.sort_by_key(|p| p.since);
    Ok(found)
}

fn period(row: &toml::Value) -> Result<Period, BookError> {
    let refused = || {
        BookError(format!(
            "period {row}: needs exactly a string id, a date since, days and a string source"
        ))
    };
    let table = row.as_table().filter(|t| t.len() == 4).ok_or_else(refused)?;
    let text = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
            .ok_or_else(refused)
    };
    let since = match table.get("since").and_then(toml::Value::as_datetime) {
        Some(toml::value::Datetime {
            date: Some(d),
            time: None,
            offset: None,
        }) => days_from_civil(i32::from(d.year), u32::from(d.month), u32::from(d.day)),
        _ => return Err(refused()),
    };
    let days = table
        .get("days")
        .and_then(toml::Value::as_integer)
        .ok_or_else(refused)?;
    Ok(Period {
        id: text("id")?,
        since,
        days,
        source: text("source")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_follows_the_rules_in_force_on_its_last_day() {
        assert_eq!(period_days(days_from_civil(2012, 7, 6)), 0);
        assert_eq!(period_days(days_from_civil(2012, 7, 7)), 30);
        assert_eq!(period_days(days_from_civil(2020, 12, 30)), 30);
        assert_eq!(period_days(days_from_civil(2020, 12, 31)), 15);
    }
}
