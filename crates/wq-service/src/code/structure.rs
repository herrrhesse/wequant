//! The structure layer (code_read.py _structure): the value as StrategySpec, its fields, types, choices and ranges
//! checked strictly (no value is ever coerced).

use wq_core::formula::{MAX_TEXT, close_match};

use super::texts::{choices, choices_text, field_words, key_named, keys_at, shown, value_words, wrapper_text};
use super::{CLOSE, Written, general_text, issue, params, said};
use crate::hints::hint;
use crate::jsontext::Part;
use crate::models::{CodeIssue, CodeIssueLayer, IssueLevel};

use crate::pyjson::PyValue;
use crate::types::{Loc, Param, Params};
use crate::validate::{EXPRESSION, LineError, check};

/// What is wrong with the value; none: a StrategySpec takes it.
pub fn structure(written: &Written) -> Vec<CodeIssue> {
    if !matches!(written.value, PyValue::Dict(_)) {
        let given = [("value", value_words(&written.value).into())];
        return vec![CodeIssue {
            position: written.position(written.place.value),
            ..issue(IssueLevel::Error, CodeIssueLayer::Structure, "not_an_object", given)
        }];
    }
    let errors = check("StrategySpec", &written.value).err().unwrap_or_default();
    let others = errors.iter().filter(|error| error.kind != EXPRESSION); // the rules say where it is
    others.map(|error| field_issue(written, error)).collect()
}

fn error(code: &str, text: String, params: Params) -> CodeIssue {
    said(IssueLevel::Error, CodeIssueLayer::Structure, code, text, params)
}

/// One pydantic error as an issue: an unknown key at the key, a missing one at its object, else at the value.
fn field_issue(written: &Written, refused: &LineError) -> CodeIssue {
    let (loc, given) = (&refused.loc[..], refused.input);
    match refused.kind {
        "extra_forbidden" => return unknown_key(written, loc, given),
        "missing" => {
            let (key, object) = loc.split_last().expect("a missing key has a place");
            let text = format!("{}缺少必填的 {}", owner(loc), field_words(loc));
            return CodeIssue {
                loc: loc.to_vec(),
                position: written.position(written.place.opening(object)),
                ..error(refused.code, text, params([("key", key.to_string().into())]))
            };
        }
        _ => {}
    }
    let words = hint(refused.code, loc, &refused.message);
    let place = |found: CodeIssue| CodeIssue {
        loc: loc.to_vec(),
        position: written.at(loc, Part::Value),
        ..found
    };
    let mut params = Params::new();
    if !matches!(given, PyValue::List(_) | PyValue::Dict(_)) {
        params.insert("value".into(), param(given));
    }
    if refused.code == "not_a_choice" {
        return place(choice(loc, given, words, params));
    }
    if let Some(wanted) = type_words(refused.kind) {
        let text =
            words.unwrap_or_else(|| format!("{}要写成{wanted}，这里写的是{}", field_words(loc), value_words(given)));
        let fixed = converted(refused.kind, given);
        return place(CodeIssue {
            fix: fixed.as_ref().map(|fixed| format!("把 {} 改成 {fixed}", shown(given))),
            replacement: fixed,
            ..error(refused.code, text, params)
        });
    }
    let text = words.unwrap_or_else(|| match refused.kind {
        // the one range without a hint of its own
        "string_too_long" => {
            let name = field_words(loc);
            format!("{name}最多 {MAX_TEXT} 个字符，这里写的是 {}", shown(given))
        }
        _ => format!("{}：{}", field_words(loc), general_text(refused.code, &refused.message)),
    });
    place(error(refused.code, text, params))
}

/// What a field of a type wants, in words, by the pydantic error of another type there.
fn type_words(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "int_type" | "int_from_float" => "整数",
        "float_type" => "数字",
        "bool_type" => "布尔值 true 或 false（不加引号）",
        "string_type" => "双引号括起来的文字",
        "list_type" => "列表 [...]",
        "model_type" | "dict_type" => "对象 {...}",
        "date_type" | "date_from_datetime_parsing" => r#"日期 "YYYY-MM-DD""#,
        _ => return None,
    })
}

/// An unknown key at the key: the key that level has closest to it, or the one its Chinese name names.
fn unknown_key(written: &Written, loc: &[Loc], object: &PyValue) -> CodeIssue {
    let (last, parent) = loc.split_last().expect("an unknown key has a place");
    let key = last.to_string();
    let place = |found: CodeIssue| CodeIssue {
        loc: loc.to_vec(),
        position: written.at(loc, Part::Key),
        ..found
    };
    if let Some(text) = wrapper_text(&key).filter(|_| parent.is_empty()) {
        return place(error("unknown_key", text.into(), params([("key", key.into())])));
    }
    let keys = keys_at(parent, object);
    let named = key_named(parent, &keys, &key);
    let close = named.or_else(|| close_match(&key, keys.iter().copied(), CLOSE));
    let mut params = params([("key", key.as_str().into())]);
    params.insert("close".into(), close.map(Param::from));
    let Some(close) = close else {
        let text = format!("不认识的字段 {key}：这一层能写的字段是 {}", keys.join("、"));
        return place(error("unknown_key", text, params));
    };
    let text = match named {
        Some(_) => format!("字段名要写英文：{key} 写成 {close}"),
        None => format!("不认识的字段 {key}，是不是想写 {close}？"),
    };
    place(CodeIssue {
        fix: Some(format!("把 {key} 改成 {close}")),
        replacement: Some(format!("\"{close}\"")),
        ..error("unknown_key", text, params)
    })
}

/// A value outside its field's choices, with the closest choice.
fn choice(loc: &[Loc], given: &PyValue, words: Option<String>, mut params: Params) -> CodeIssue {
    let text = words.unwrap_or_else(|| {
        let (field, given) = (field_words(loc), value_words(given));
        format!("{field}只能是 {}，这里写的是{given}", choices_text(loc))
    });
    let better = match given {
        PyValue::Str(given) => {
            let choices = choices(loc);
            let named = choices
                .iter()
                .rev()
                .find(|(_, name)| name == given)
                .map(|(code, _)| *code);
            named.or_else(|| close_match(given, choices.iter().map(|(code, _)| *code), CLOSE))
        }
        _ => None,
    };
    let Some(better) = better else {
        return error("not_a_choice", text, params);
    };
    params.insert("close".into(), Some(better.into()));
    CodeIssue {
        fix: Some(format!("把 {} 改成 \"{better}\"", shown(given))),
        replacement: Some(format!("\"{better}\"")),
        ..error("not_a_choice", text, params)
    }
}

/// The object a missing key belongs to, in words: 第 2 个筛选条件, 第 1 个因子.
fn owner(loc: &[Loc]) -> String {
    match loc {
        [.., list, Loc::Index(i), _] => {
            let items = match list.to_string().as_str() {
                "filters" => "个筛选条件",
                "conditions" => "个组里的条件",
                "factors" => "个因子",
                _ => "项",
            };
            format!("第 {} {items}", i + 1)
        }
        [] | [_] => String::new(),
        [object @ .., _] => format!("{} ", field_words(object)),
    }
}

/// The JSON a value of the wrong type was probably meant as: "5" for 5, 5.0 for 5, "true" for true.
fn converted(kind: &str, given: &PyValue) -> Option<String> {
    let text = match given {
        PyValue::Str(text) => text.trim_matches(wq_store::pyunicode::is_space),
        PyValue::Float(x) if kind == "int_type" && x.fract() == 0.0 => return Some(whole(&format!("{x:.0}"))),
        _ => return None,
    };
    match kind {
        "int_type" => int(text),
        "float_type" => crate::jsontext::is_json_number(text).then(|| text.to_string()),
        "bool_type" => {
            let lower = text.to_ascii_lowercase();
            ["true", "false"].contains(&lower.as_str()).then_some(lower)
        }
        _ => None,
    }
}

/// str(int(text)) of a text that is an int: digits of any script, a minus before them. Where Python takes a text for
/// one that is not (²,  --5, more digits than its int reads) and fails, no fix is offered.
fn int(text: &str) -> Option<String> {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let digits = unsigned.chars().map(wq_store::pyunicode::decimal);
    let digits: String = digits
        .map(|d| d.and_then(|d| char::from_digit(d, 10)))
        .collect::<Option<_>>()?;
    if digits.is_empty() || digits.len() > crate::jsontext::MAX_DIGITS {
        return None;
    }
    let sign = if text.starts_with('-') { "-" } else { "" };
    Some(whole(&format!("{sign}{digits}")))
}

/// An int's text without leading zeros, 0 without a sign.
fn whole(text: &str) -> String {
    let digits = text.trim_start_matches('-').trim_start_matches('0');
    match digits {
        "" => "0".into(),
        digits if text.starts_with('-') => format!("-{digits}"),
        digits => digits.into(),
    }
}

/// A scalar as pydantic keeps it among an issue's params (int | float | str | None): a bool as 1 or 0.
fn param(given: &PyValue) -> Option<Param> {
    Some(match given {
        PyValue::Bool(b) => Param::Int(i64::from(*b)),
        PyValue::Int(n) => Param::Int(*n),
        PyValue::BigInt(digits) => Param::Big(digits.clone()),
        PyValue::Float(x) => Param::Float(*x),
        PyValue::Str(text) => Param::from(text.as_str()),
        PyValue::Null | PyValue::List(_) | PyValue::Dict(_) => return None,
    })
}
