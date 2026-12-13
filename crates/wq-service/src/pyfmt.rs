//! Python's text of values, where messages quote them as the Python version does: repr of a str, a float (from
//! wq_store::pytext) and a list of str, and str.title().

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

pub use wq_store::pytext::repr_float;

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
