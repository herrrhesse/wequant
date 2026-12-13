//! Python's text of values, where messages quote them as the Python version does: repr of a str, a float and a list
//! of str, and str.title().

/// repr(s): single quotes unless s has one and no double quote, backslash escapes, \x/\u/\U for what Python does not
/// print.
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
            c if !printable(c) => {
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

/// str.isprintable() of one character, for the characters a request may hold: controls, separators other than the
/// space, format characters and private use are not printable. (Unassigned code points, which Python also escapes,
/// are printed as they are.)
fn printable(c: char) -> bool {
    let n = u32::from(c);
    !matches!(n,
        0x00..=0x1f | 0x7f..=0xa0 | 0xad
        | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x890..=0x891 | 0x8e2 | 0x1680 | 0x180e
        | 0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x2064 | 0x2066..=0x206f | 0x3000
        | 0xd800..=0xf8ff | 0xfeff | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f
        | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f
        | 0xf0000..=0x10ffff)
}

/// repr(x) of a float: the shortest text that reads back as x, in exponent form below 1e-4 and from 1e16 on.
/// The same as wq_store::pytext::repr_float, kept here so the app's executable does not take wq-store's crates.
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

/// str(list) of str items: ['a', 'b'].
pub fn repr_strs<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let items: Vec<String> = items.into_iter().map(repr_str).collect();
    format!("[{}]", items.join(", "))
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
    fn strings_are_quoted_as_python_quotes_them() {
        assert_eq!(repr_str("60000"), "'60000'");
        assert_eq!(repr_str("it's"), "\"it's\"");
        assert_eq!(repr_str("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(repr_str("a\\b\n"), "'a\\\\b\\n'");
        assert_eq!(repr_str("中文\u{3000}"), "'中文\\u3000'");
        assert_eq!(repr_str("\u{7}"), "'\\x07'");
        assert_eq!(repr_strs(["a", "b"]), "['a', 'b']");
    }

    #[test]
    fn titles_capitalise_each_word() {
        assert_eq!(title("min list days"), "Min List Days");
        assert_eq!(title("top n"), "Top N");
        assert_eq!(title("abc1def"), "Abc1Def");
    }
}
