//! The syntax layer (code_read.py read_syntax, _slip): each slip of the text as an error with its fix.

use super::{Written, params, said};
use crate::jsontext::{Lines, Slip, Word, parse};
use crate::models::{CodeIssue, CodeIssueLayer, IssueLevel};
use crate::ops::labels::code_issue_text;
use crate::types::{Param, Params};

pub fn read(text: &[char], max: usize) -> Result<Written<'_>, Vec<CodeIssue>> {
    let lines = Lines::new(text);
    match parse(text, max) {
        Ok((value, place)) => Ok(Written {
            text,
            lines,
            value,
            place,
        }),
        Err(slips) => Err(slips.into_iter().map(|slip| slip_issue(&lines, slip)).collect()),
    }
}

/// A slip as an error at its place, its offsets said as line numbers.
fn slip_issue(lines: &Lines, slip: Slip) -> CodeIssue {
    let mut words: Params = Params::new();
    for (name, word) in &slip.words {
        let value = match word {
            Word::None => None,
            Word::Text(text) => Some(Param::from(text.as_str())),
            Word::Number(n) => Some(Param::from(*n)),
            Word::LineOf(offset) => Some(Param::from(lines.at(*offset).0)),
        };
        words.insert(name.to_string(), value);
    }
    match slip.code {
        "json_unfinished" => words.extend(params([("wanted", wanted(&slip).into())])),
        "json_unexpected" => words.extend(params([("advice", wanted(&slip).into())])),
        "json_bad_literal" | "json_bad_number" => words.extend(params([("advice", advice(&slip).into())])),
        _ => {}
    }
    let text = match slip.is_half_character() {
        true => half_character(&slip),
        false => code_issue_text(slip.code, &words),
    };
    CodeIssue {
        position: (slip.code != "code_too_long").then(|| lines.position(slip.span)),
        fix: slip.replacement.as_ref().map(|fixed| match fixed.as_str() {
            "" => "删掉".to_string(),
            fixed => format!("改成 {fixed}"),
        }),
        replacement: slip.replacement,
        ..said(IssueLevel::Error, CodeIssueLayer::Syntax, slip.code, text, words)
    }
}

fn word<'s>(slip: &'s Slip, name: &str) -> Option<&'s str> {
    slip.words.iter().find_map(|(key, word)| match word {
        Word::Text(text) if *key == name => Some(text.as_str()),
        _ => None,
    })
}

/// What the reading wanted where it stopped.
fn wanted(slip: &Slip) -> &'static str {
    match word(slip, "wanted") {
        Some("value") => "一个值：数字、双引号括起来的文字、true、false、null、对象或列表",
        Some("key") => "双引号括起来的字段名",
        Some("colon") => "字段名后面的冒号 :",
        Some("comma") => "逗号 , 或者结束的括号",
        _ => "这个字符 JSON 不认：请删掉，或者写进双引号里",
    }
}

/// How to write a word or a number JSON writes otherwise.
fn advice(slip: &Slip) -> String {
    let percent = word(slip, "number").is_some_and(|number| number.ends_with('%'));
    match word(slip, "fixed") {
        Some(fixed) if percent => format!("比例要写成小数，写成 {fixed}"),
        Some(fixed) => format!("写成 {fixed}"),
        None if slip.code == "json_bad_literal" => "JSON 没有 NaN 和无穷大：请写一个数，或者删掉这一项".into(),
        None => "请写成普通的十进制数，例如 0.5".into(),
    }
}

/// The App's own sentence of half a surrogate pair, which is written as an escape should be.
fn half_character(slip: &Slip) -> String {
    let escape = word(slip, "escape").unwrap_or_default();
    format!("{escape} 只是半个字符：这类转义要两个连着写，例如 \\ud83d\\ude00；请改成字符本身，或者删掉")
}
