//! Python's text of values, where messages quote them as the Python version does: repr of a str and a float
//! (wq-store's), of a list of str, and str.title().

use std::sync::OnceLock;

use regex::Regex;
pub use wq_store::pytext::{repr_float, repr_str};
use wq_store::pyunicode::is_printable;

use crate::json::JsonValue;

/// str(list) of str items: ['a', 'b'].
pub fn repr_strs<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let items: Vec<String> = items.into_iter().map(repr_str).collect();
    format!("[{}]", items.join(", "))
}

/// Python's repr of a JSON value as json.loads gives it.
pub fn repr(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "None".into(),
        JsonValue::Bool(true) => "True".into(),
        JsonValue::Bool(false) => "False".into(),
        JsonValue::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => repr_float(f),
            _ => n.to_string(),
        },
        JsonValue::String(s) => repr_str(s),
        JsonValue::Array(items) => format!("[{}]", items.iter().map(repr).collect::<Vec<_>>().join(", ")),
        JsonValue::Object(o) => {
            let pairs: Vec<String> = o.iter().map(|(k, v)| format!("{}: {}", repr_str(k), repr(v))).collect();
            format!("{{{}}}", pairs.join(", "))
        }
    }
}

/// A number's digits with a comma between each three before the point.
pub fn grouped(number: &str) -> String {
    let whole = number.find('.').unwrap_or(number.len());
    let mut out = String::new();
    for (at, c) in number.char_indices() {
        let left = whole.saturating_sub(at);
        if at > 0 && left > 0 && left % 3 == 0 && !out.ends_with('-') {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// re's \w for a str pattern: a letter or a number of any script (str.isalnum()) or an underscore.
pub fn is_word(c: char) -> bool {
    static WORD: OnceLock<Regex> = OnceLock::new();
    if c.is_ascii() {
        return c == '_' || c.is_ascii_alphanumeric();
    }
    // is_printable: assigned in Python's Unicode, which is older than regex's
    let word = WORD.get_or_init(|| Regex::new(r"[\p{L}\p{N}]").expect("the pattern compiles"));
    is_printable(c) && word.is_match(c.encode_utf8(&mut [0; 4]))
}

/// str.title(): each run of letters starts upper-case and goes on lower-case.
pub fn title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_word = false;
    for c in s.chars() {
        if c.is_alphabetic() {
            if in_word {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            in_word = true;
        } else {
            out.push(c);
            in_word = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_quoted_as_python_quotes_them() {
        assert_eq!(repr_str("60000"), "'60000'");
        assert_eq!(repr_str("it's"), "\"it's\"");
        assert_eq!(repr_str("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(repr_str("a\\b\n"), "'a\\\\b\\n'");
        assert_eq!(repr_str("中文\u{3000}"), "'中文\\u3000'");
        assert_eq!(repr_str("\u{7}"), "'\\x07'");
        assert_eq!(repr_strs(["a", "b"]), "['a', 'b']");
    }

    /// Results are written by serde_json, whose floats are pydantic's: plain from 1e-5 up to below 1e16, else in
    /// exponent form without repr's zero padding. A serde_json that wrote them otherwise fails here.
    #[test]
    fn serde_json_writes_floats_as_pydantic_writes_them() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1e-5, "0.00001"),
            (1.23e-5, "0.0000123"),
            (1e-6, "1e-6"),
            (1.5e-6, "1.5e-6"),
            (123.0, "123.0"),
            (0.1 + 0.2, "0.30000000000000004"),
            (5e-324, "5e-324"),
            (-1.7976931348623157e308, "-1.7976931348623157e+308"),
        ];
        for (x, text) in cases {
            assert_eq!(serde_json::to_string(&x).unwrap(), text);
        }
    }

    #[test]
    fn titles_capitalise_each_word() {
        assert_eq!(title("min list days"), "Min List Days");
        assert_eq!(title("top n"), "Top N");
        assert_eq!(title("abc1def"), "Abc1Def");
    }
}
