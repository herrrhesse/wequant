//! The fixtures tools/diff/rules_fixtures.py writes: one cases.json of inputs and what wequant.rules answers.

#![allow(dead_code)] // each test file uses part of this module

use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value as Json;
use wq_rules::date::days_from_civil;

/// cases.json, read once. They are generated, not committed (D20 keeps data files out of the repository).
pub fn cases() -> &'static Json {
    static CASES: OnceLock<Json> = OnceLock::new();
    CASES.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cases.json");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "no fixtures in {}: they are generated, not committed (D20); run `uv run python -m tools.fixtures rules` first",
                path.display()
            )
        });
        serde_json::from_str(&text).expect("cases.json is JSON")
    })
}

/// The cases of one section.
pub fn section(name: &str) -> &'static [Json] {
    cases()[name]
        .as_array()
        .unwrap_or_else(|| panic!("cases.json has no {name}"))
}

/// Days since 1970-01-01 of a YYYY-MM-DD.
pub fn day(text: &str) -> i32 {
    let mut parts = text.split('-').map(|p| p.parse::<u32>().expect("YYYY-MM-DD"));
    let (y, m, d) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
    days_from_civil(y as i32, m, d)
}

/// A JSON date or null.
pub fn maybe_day(value: &Json) -> Option<i32> {
    value.as_str().map(day)
}
