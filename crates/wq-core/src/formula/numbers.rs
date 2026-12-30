//! The numbers written in a formula's text, to try others in their places: each is known by which one it is, and shown
//! with the text around it.

use std::ops::Range;

use super::FormulaError;
use super::syntax::{Token, TokenKind, is_name_char, tokens};

/// Characters of its line shown on each side of a number.
const AROUND: usize = 30;

/// A number of a formula, with the minus that makes it negative.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub value: f64,
    /// Its line's text up to it, the number itself, and what follows it there.
    pub before: String,
    pub text: String,
    pub after: String,
    /// Which characters of the formula it is.
    chars: Range<usize>,
    /// What it follows is an operator of arithmetic: a minus of its own would not stand well beside it.
    is_operand: bool,
}

/// The formula's numbers in the order they are written, but for those in comments and quotes.
pub fn numbers(text: &str) -> Result<Vec<Written>, FormulaError> {
    let (tokens, chars) = (tokens(text)?, text.chars().collect::<Vec<char>>());
    let found = (0..tokens.len()).filter(|&i| tokens[i].kind == TokenKind::Number);
    Ok(found.map(|i| written(&tokens, i, &chars)).collect())
}

/// The formula with value for its k-th number, and every other character as it was.
pub fn with_number(text: &str, k: usize, value: f64) -> Result<String, FormulaError> {
    let number = &numbers(text)?[k];
    let chars: Vec<char> = text.chars().collect();
    let (before, after) = (&chars[..number.chars.start], &chars[number.chars.end..]);
    let plain = value.to_string(); // never with an exponent, and an integer without a point
    let is_negative = plain.starts_with('-');
    let joins = !is_negative && before.last().is_some_and(|&c| is_name_char(c)); // AND-5 is not to become AND5
    let new = match (is_negative && number.is_operand, joins) {
        (true, _) => format!("({plain})"),
        (_, true) => format!(" {plain}"),
        _ => plain,
    };
    Ok(before
        .iter()
        .copied()
        .chain(new.chars())
        .chain(after.iter().copied())
        .collect())
}

/// The number that token i is.
fn written(tokens: &[Token], i: usize, chars: &[char]) -> Written {
    let (token, is_end) = (&tokens[i], |token: &&Token| {
        token.text == ";" || token.kind == TokenKind::End
    });
    let line = tokens[..i].iter().rfind(is_end).map_or(0, |end| end.chars.end);
    let end = tokens[i..]
        .iter()
        .find(is_end)
        .map_or(chars.len(), |end| end.chars.start);
    let is_signed = is_signed(tokens, i);
    let start = if is_signed {
        token.chars.start - 1
    } else {
        token.chars.start
    };
    let follows = |ops: &[&str]| i > 0 && ops.contains(&tokens[i - 1].text.as_str());
    Written {
        value: if is_signed { -token.number() } else { token.number() },
        before: end_of(&one_line(&chars[line..start])),
        text: chars[start..token.chars.end].iter().collect(),
        after: start_of(&one_line(&chars[token.chars.end..end])),
        chars: start..token.chars.end,
        is_operand: !is_signed && follows(&["+", "-", "*", "/"]),
    }
}

/// Whether a minus right before token i makes it negative, instead of taking it from something.
fn is_signed(tokens: &[Token], i: usize) -> bool {
    let is_minus = |token: &Token| token.text == "-" && token.chars.end == tokens[i].chars.start;
    let ends_operand = |token: &Token| match token.kind {
        TokenKind::Name => !["AND", "OR", "NOT"].contains(&token.text.as_str()),
        TokenKind::Op => token.text == ")",
        _ => true,
    };
    i > 0 && is_minus(&tokens[i - 1]) && !(i > 1 && ends_operand(&tokens[i - 2]))
}

/// chars with each run of blanks and line breaks as one blank.
fn one_line(chars: &[char]) -> Vec<char> {
    let blank = |&i: &usize| i > 0 && chars[i].is_whitespace() && chars[i - 1].is_whitespace();
    let kept = (0..chars.len()).filter(|i| !blank(i));
    kept.map(|i| if chars[i].is_whitespace() { ' ' } else { chars[i] })
        .collect()
}

/// The last characters of a text, with an ellipsis for those left out.
fn end_of(chars: &[char]) -> String {
    let text = chars.iter().collect::<String>().trim_start().to_string();
    let left_out = text.chars().count().saturating_sub(AROUND);
    match left_out {
        0 => text,
        _ => format!("…{}", text.chars().skip(left_out).collect::<String>()),
    }
}

fn start_of(chars: &[char]) -> String {
    let text = chars.iter().collect::<String>().trim_end().to_string();
    match text.chars().count() > AROUND {
        false => text,
        true => format!("{}…", text.chars().take(AROUND).collect::<String>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each number with its value, and the text of its line with it in brackets.
    fn shown(text: &str) -> Vec<(f64, String)> {
        let shown = |n: Written| (n.value, format!("{}[{}]{}", n.before, n.text, n.after));
        numbers(text).unwrap().into_iter().map(shown).collect()
    }

    #[test]
    fn a_number_is_shown_in_its_line_with_its_sign() {
        let text = "{5 days} N:=20; \n X:=REF(C,\n  N)-1.5;\nC/X>-.5 AND '7'<>'890' AND C-3>0 {of 9}";
        let found = shown(text);
        let expected = [
            (20.0, "{5 days} N:=[20]"),
            (1.5, "X:=REF(C, N)-[1.5]"),
            (-0.5, "C/X>[-.5] AND '7'<>'890' AND C-3>0 {of …"),
            (3.0, "C/X>-.5 AND '7'<>'890' AND C-[3]>0 {of 9}"),
            (0.0, "…/X>-.5 AND '7'<>'890' AND C-3>[0] {of 9}"),
        ];
        assert_eq!(found, expected.map(|(value, text)| (value, text.to_string())));
    }

    /// By place, which stays though another number was changed before.
    #[test]
    fn one_number_is_changed_and_no_other_character() {
        let text = "{均线 5} MA(C, 5)>MA( C,２０ ) ;";
        let one = with_number(text, 0, 7.0).unwrap();
        assert_eq!(with_number(&one, 1, 90.0).unwrap(), "{均线 5} MA(C, 7)>MA( C,90 ) ;");
        for (text, value, changed) in [
            ("C-5", -5.0, "C-(-5)"),
            ("C>5", -0.1, "C>-0.1"),
            ("C>-5", 0.00001, "C>0.00001"),
            ("C>0 AND-5<C", 5.0, "C>0 AND 5<C"),
        ] {
            let k = numbers(text).unwrap().len() - 1;
            let changed_one = with_number(text, k, value).unwrap();
            assert_eq!(changed_one, changed);
            assert_eq!(numbers(&changed_one).unwrap()[k].value, value, "{changed}");
        }
    }
}
