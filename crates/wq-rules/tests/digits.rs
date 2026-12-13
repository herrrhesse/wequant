//! The rule books' decimals have at most 15 significant digits, so the shortest form of their f64 is the decimal as
//! written and decimal::exact gives the fraction Python's Decimal does.

use toml::de::{DeTable, DeValue};
use wq_rules::decimal::{Fraction, exact};
use wq_rules::{DELISTING_TOML, RULES_TOML};

/// The text of every float of a TOML document, as written (underscores dropped).
fn floats(text: &str) -> Vec<String> {
    fn walk(value: &DeValue, found: &mut Vec<String>) {
        match value {
            DeValue::Float(f) => found.push(f.as_str().replace('_', "")),
            DeValue::Array(items) => items.iter().for_each(|v| walk(v.get_ref(), found)),
            DeValue::Table(table) => table.values().for_each(|v| walk(v.get_ref(), found)),
            _ => {}
        }
    }
    let table = DeTable::parse(text).expect("a TOML document");
    let mut found = Vec::new();
    table.get_ref().values().for_each(|v| walk(v.get_ref(), &mut found));
    found
}

/// The digits from the first non-zero one to the last, the point left out.
fn significant(text: &str) -> usize {
    let digits: String = text
        .chars()
        .take_while(|c| *c != 'e' && *c != 'E')
        .filter(char::is_ascii_digit)
        .collect();
    digits.trim_start_matches('0').trim_end_matches('0').len()
}

/// The fraction a plain decimal stands for, from its digits alone.
fn written(text: &str) -> Fraction {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    Fraction::new(format!("{whole}{part}").parse().unwrap(), 10i64.pow(part.len() as u32))
}

#[test]
fn every_decimal_of_the_rule_books_has_at_most_15_significant_digits() {
    let all: Vec<String> = [RULES_TOML, DELISTING_TOML].iter().flat_map(|t| floats(t)).collect();
    assert!(!all.is_empty());
    for text in &all {
        assert!(significant(text) <= 15, "{text} has more than 15 significant digits");
    }
}

#[test]
fn every_decimal_of_the_rule_books_comes_back_as_written() {
    for text in [RULES_TOML, DELISTING_TOML].iter().flat_map(|t| floats(t)) {
        let value = toml::Value::Float(text.parse().unwrap());
        assert_eq!(exact(&value), Some(written(&text)), "{text}");
    }
}

#[test]
fn significant_digits_skip_leading_and_trailing_zeros() {
    assert_eq!(significant("0.000375"), 3);
    assert_eq!(significant("0.10"), 1);
    assert_eq!(significant("1.234567890123456"), 16);
}
