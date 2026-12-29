//! Python's text of values, where a file or a message has to hold exactly what the Python version writes: repr of a
//! float and of a str, and the JSON of a data_issues detail (wequant.data.issues.encode: json.dumps with sorted keys,
//! ensure_ascii=False).

use crate::pyunicode::is_printable;

/// repr(x) of a float: the shortest text that reads back as x, in exponent form below 1e-4 and from 1e16 on.
pub fn repr_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let sign = if x.is_sign_negative() { "-" } else { "" };
    let (digits, exponent) = shortest(x.abs());
    if !(-4..16).contains(&exponent) {
        let tail = if digits.len() > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        let esign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{}{tail}e{esign}{:02}", &digits[..1], exponent.abs());
    }
    let point = exponent + 1; // digits before the point
    let text = if point <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-point).unwrap_or(0)))
    } else {
        let point = usize::try_from(point).unwrap_or(0);
        if digits.len() <= point {
            format!("{digits}{}.0", "0".repeat(point - digits.len()))
        } else {
            format!("{}.{}", &digits[..point], &digits[point..])
        }
    };
    format!("{sign}{text}")
}

/// repr(s): single quotes unless s has one and no double quote, backslash escapes, \x/\u/\U for what
/// str.isprintable() refuses.
pub fn repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if !is_printable(c) => {
                let n = u32::from(c);
                if n < 0x100 {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n < 0x10000 {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// The shortest digits that read back as x (finite, not negative) and the exponent of the first. Of two such texts
/// equally near x, Python's repr takes the even one and Rust's {:e} the upper, so an odd upper becomes the lower.
fn shortest(x: f64) -> (String, i32) {
    let (digits, exponent) = scientific(&format!("{x:e}"));
    // a tie needs x's exact value to end one digit past the shortest text, and only 17 exact digits come that close
    if digits.len() < 16 || digits.ends_with(['0', '2', '4', '6', '8']) {
        return (digits, exponent);
    }
    let (exact, at) = scientific(&format!("{x:.767e}")); // every f64 has at most 767 significant digits
    let exact = exact.trim_end_matches('0');
    let lower = &exact[..exact.len().min(digits.len())];
    let tie = at == exponent && exact.len() == digits.len() + 1 && exact.ends_with('5') && lower != digits;
    let back = format!("{}.{}e{exponent}", &lower[..1], &lower[1..]);
    if tie && back.parse::<f64>() == Ok(x) {
        return (lower.to_string(), exponent);
    }
    (digits, exponent)
}

/// The digits and exponent of a {:e} text: d[.ddd]e[-]n.
fn scientific(text: &str) -> (String, i32) {
    let (mantissa, exponent) = text.split_once('e').expect("{:e} has an exponent");
    let digits = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits, exponent.parse().expect("an integer exponent"))
}

/// polars' Expr.round(decimals) of a float: half to even at that many places, x itself where the scaling overflows.
pub fn round_places(x: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    let scaled = x * scale;
    if scaled.is_finite() {
        scaled.round_ties_even() / scale
    } else {
        x
    }
}

/// A value of a detail, as json.dumps writes it.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    /// Finite: the Python writers refuse NaN (allow_nan=False).
    Float(f64),
    Str(String),
}

impl From<Option<i64>> for Json {
    fn from(value: Option<i64>) -> Json {
        value.map_or(Json::Null, Json::Int)
    }
}

impl From<Option<f64>> for Json {
    fn from(value: Option<f64>) -> Json {
        value.map_or(Json::Null, Json::Float)
    }
}

impl From<Option<bool>> for Json {
    fn from(value: Option<bool>) -> Json {
        value.map_or(Json::Null, Json::Bool)
    }
}

impl From<Option<String>> for Json {
    fn from(value: Option<String>) -> Json {
        value.map_or(Json::Null, Json::Str)
    }
}

/// json.dumps(dict(pairs), sort_keys=True, ensure_ascii=False): `{"a": 1, "b": null}`.
pub fn dumps(pairs: &[(&str, Json)]) -> String {
    let mut sorted: Vec<&(&str, Json)> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let items: Vec<String> = sorted
        .iter()
        .map(|(key, value)| format!("{}: {}", quoted(key), text(value)))
        .collect();
    format!("{{{}}}", items.join(", "))
}

fn text(value: &Json) -> String {
    match value {
        Json::Null => "null".into(),
        Json::Bool(b) => if *b { "true" } else { "false" }.into(),
        Json::Int(n) => n.to_string(),
        Json::Float(x) => {
            assert!(x.is_finite(), "a detail holds no NaN or infinity");
            repr_float(*x)
        }
        Json::Str(s) => quoted(s),
    }
}

/// A JSON string as json.dumps writes it with ensure_ascii=False: only the quote, the backslash and control
/// characters escaped.
pub fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_read_as_python_writes_them() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (0.0003, "0.0003"),
            (0.00001, "1e-05"),
            (1.5e-7, "1.5e-07"),
            (123456.789, "123456.789"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.2345e20, "1.2345e+20"),
            (50_000_000.0, "50000000.0"),
            (-2.5, "-2.5"),
            (f64::INFINITY, "inf"),
            (f64::NAN, "nan"),
        ];
        for (x, text) in cases {
            assert_eq!(repr_float(x), text, "{x}");
        }
    }

    #[test]
    fn of_two_shortest_texts_equally_near_the_even_one_is_written() {
        // 529367 + 9/2048 is 529367.00439453125: ...312 and ...313 are both 16 digits, half a unit away
        assert_eq!(repr_float(529_367.0 + 9.0 / 2048.0), "529367.0043945312");
        assert_eq!(repr_float(-(529_367.0 + 9.0 / 2048.0)), "-529367.0043945312");
        assert_eq!(repr_float(529_367.0 + 11.0 / 2048.0), "529367.0053710938"); // the even one is the upper here
    }

    #[test]
    fn rounding_is_half_to_even_at_the_places() {
        assert_eq!(round_places(0.5, 0), 0.0);
        assert_eq!(round_places(1.5, 0), 2.0);
        assert_eq!(round_places(2.5, 0), 2.0);
        assert_eq!(round_places(1.0000005, 6), 1.000001); // 1000000.5000000001 before rounding, as polars has it
        assert_eq!(round_places(0.1234565, 6), 0.123456);
        assert_eq!(round_places(1e300, 9), 1e300);
    }

    #[test]
    fn a_detail_is_python_json_with_sorted_keys() {
        let detail = dumps(&[
            ("step", Json::Float(1.1)),
            ("ex_date", Json::Str("2026-11-09".into())),
            ("gap", Json::Null),
            ("first", Json::Bool(true)),
            ("rows", Json::Int(3)),
            ("name", Json::Str("退市\"A\"\n".into())),
        ]);
        let expected =
            r#"{"ex_date": "2026-11-09", "first": true, "gap": null, "name": "退市\"A\"\n", "rows": 3, "step": 1.1}"#;
        assert_eq!(detail, expected);
    }

    #[test]
    fn control_characters_are_escaped_as_python_escapes_them() {
        // json.dumps("a\x01\x7f\b\f", ensure_ascii=False): DEL stays as it is
        assert_eq!(quoted("a\u{01}\u{7f}\u{08}\u{0c}"), "\"a\\u0001\u{7f}\\b\\f\"");
    }

    #[test]
    fn a_text_is_quoted_with_what_it_does_not_hold() {
        assert_eq!(repr_str("退市"), "'退市'");
        assert_eq!(repr_str("it's"), "\"it's\"");
        assert_eq!(repr_str("'a' \"b\""), "'\\'a\\' \"b\"'");
        assert_eq!(
            repr_str("a\\\n\u{7f}\u{a0}\u{3000}\u{e000}"),
            r"'a\\\n\x7f\xa0\u3000\ue000'"
        );
    }
}
