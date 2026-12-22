//! The Python text rules the answers quote by, held to the Python that writes the fixtures: str.isprintable() (what
//! repr escapes), re's \s and \d, and repr of a str.

mod common;

use common::fixture;
use serde_json::Value as Json;
use wq_store::pytext::repr_str;
use wq_store::pyunicode::{decimal, is_printable, is_space};

/// The ranges of code points a test holds, from the fixture's [[first, last], ...].
fn ranges(json: &Json) -> Vec<(u32, u32)> {
    json.as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                u32::try_from(pair[0].as_u64().unwrap()).unwrap(),
                u32::try_from(pair[1].as_u64().unwrap()).unwrap(),
            )
        })
        .collect()
}

/// The ranges of chars a test holds.
fn found(test: impl Fn(char) -> bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for c in (0..=0x10_ffff).filter_map(char::from_u32).filter(|&c| test(c)) {
        let n = u32::from(c);
        match out.last_mut() {
            Some(last) if last.1 + 1 == n => last.1 = n,
            _ => out.push((n, n)),
        }
    }
    out
}

/// The fixture's ranges without the surrogates, which a Rust char cannot be.
fn chars_of(ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for (first, last) in ranges {
        if last < 0xd800 || first > 0xdfff {
            out.push((first, last));
            continue;
        }
        if first < 0xd800 {
            out.push((first, 0xd7ff));
        }
        if last > 0xdfff {
            out.push((0xe000, last));
        }
    }
    out
}

#[test]
fn what_repr_escapes_is_what_python_s_isprintable_refuses() {
    let text = fixture("python_text.json");
    assert_eq!(found(|c| !is_printable(c)), chars_of(ranges(&text["not_printable"])));
}

#[test]
fn a_space_and_a_digit_are_what_python_s_re_matches() {
    let text = fixture("python_text.json");
    assert_eq!(found(is_space), ranges(&text["spaces"]));
    assert_eq!(found(|c| decimal(c).is_some()), ranges(&text["digits"]));
}

#[test]
fn a_digit_has_the_value_python_reads() {
    for (zero, nine) in [('0', '9'), ('٠', '٩'), ('０', '９'), ('𝟎', '𝟗')] {
        assert_eq!((decimal(zero), decimal(nine)), (Some(0), Some(9)));
    }
    assert_eq!(decimal('a'), None);
}

#[test]
fn strings_are_quoted_as_python_quotes_them() {
    let text = fixture("python_text.json");
    let cases = text["repr"].as_array().unwrap();
    let differences: Vec<String> = cases
        .iter()
        .filter(|case| repr_str(case[0].as_str().unwrap()) != case[1].as_str().unwrap())
        .map(|case| format!("{case}: rust {}", repr_str(case[0].as_str().unwrap())))
        .collect();
    common::report("strings", cases.len(), &differences);
}
