//! The rules layer (code_read.py _rules): the core's strategy, read as a form's is, else its errors at the fields they
//! are about.

use wq_core::expr::vocab::field_names;
use wq_core::formula::close_match;
use wq_core::strategy::{FormError, SpecError, Strategy};
use wq_store::pytext::quoted;

use super::{CLOSE, Written, general_text, params, said};
use crate::hints::hint;
use crate::jsontext::Part;
use crate::models::{CodeIssue, CodeIssueLayer, IssueLevel};
use crate::pyfmt::is_word;
use crate::pyjson::{PyValue, form};
use crate::types::{Loc, Param, Params};

/// The strategy; else its errors but those of the formulas at refused, and whether its rules across fields ran.
pub fn rules(written: &Written, refused: &[Vec<Loc>]) -> Result<Strategy, (Vec<CodeIssue>, bool)> {
    Strategy::from_form(&form(&written.value)).map_err(|error| match error {
        FormError::Spec(errors) => {
            let located = errors
                .errors
                .iter()
                .map(|error| (error.loc.iter().map(Loc::from).collect(), error));
            let others = located.filter(|(loc, _)| !refused.contains(loc));
            (
                others.map(|(loc, error)| rule_issue(written, loc, error)).collect(),
                errors.complete,
            )
        }
        // a formula's own error, which the formulas say
        FormError::Expr(_) | FormError::Value(_) => (Vec::new(), false),
    })
}

/// A core error at the field (and the place in its expression) it is about; a field name's at its string.
fn rule_issue(written: &Written, loc: Vec<Loc>, error: &SpecError) -> CodeIssue {
    let whole: Vec<Loc> = loc
        .iter()
        .cloned()
        .chain(error.path.iter().map(|&i| i.into()))
        .collect();
    let name = match value_at(&written.value, &whole) {
        Some(PyValue::Str(name)) => Some(name),
        _ => None,
    };
    let in_tree = !error.path.is_empty();
    let part = if in_tree || name.is_some() {
        Part::Value
    } else {
        Part::Whole
    };
    let found = match name.filter(|_| error.code == "unknown_field") {
        Some(name) => unknown_field(name, in_tree),
        None => {
            let words = hint(error.code, &loc, &error.message);
            let text = words.unwrap_or_else(|| general_text(error.code, &error.message));
            refusal(error.code, text, Params::new())
        }
    };
    CodeIssue {
        loc,
        path: error.path.iter().map(|&i| i as i64).collect(),
        position: written.at(&whole, part),
        ..found
    }
}

fn refusal(code: &str, text: String, params: Params) -> CodeIssue {
    said(IssueLevel::Error, CodeIssueLayer::Rules, code, text, params)
}

fn value_at<'v>(value: &'v PyValue, loc: &[Loc]) -> Option<&'v PyValue> {
    loc.iter().try_fold(value, |value, step| match (value, step) {
        (PyValue::Dict(_), Loc::Key(key)) => value.get(key),
        (PyValue::List(items), Loc::Index(i)) => items.get(usize::try_from(*i).ok()?),
        _ => None,
    })
}

/// A string that names no field: a formula written as a plain string, else the field closest to it.
fn unknown_field(name: &str, in_tree: bool) -> CodeIssue {
    if !in_tree && is_formula_like(name) {
        let fixed = format!("{{\"text\": {}}}", quoted(name));
        let text = format!("{name} 是公式，不是字段名：公式要写成公式对象 {fixed}");
        let params = params([("field", name.into()), ("formula", fixed.as_str().into())]);
        return CodeIssue {
            fix: Some(format!("改成 {fixed}")),
            replacement: Some(fixed),
            ..refusal("unknown_field", text, params)
        };
    }
    let names: Vec<(String, String)> = field_names()
        .into_iter()
        .map(|name| (name.to_lowercase(), name))
        .collect();
    let close = close_match(
        &name.to_lowercase(),
        names.iter().map(|(lower, _)| lower.as_str()),
        CLOSE,
    );
    let close = close
        .and_then(|close| names.iter().rev().find(|(lower, _)| lower == close))
        .map(|(_, name)| name);
    let mut params = params([("field", name.into())]);
    params.insert("close".into(), close.map(|close| Param::from(close.as_str())));
    let Some(close) = close else {
        let text = format!("没有字段 {name}：这里的字符串只能是字段名，例如 close；公式要写成 {{\"text\": \"…\"}}");
        return refusal("unknown_field", text, params);
    };
    CodeIssue {
        fix: Some(format!("把 {name} 改成 {close}")),
        replacement: Some(format!("\"{close}\"")),
        ..refusal(
            "unknown_field",
            format!("没有字段 {name}，是不是想写 {close}？"),
            params,
        )
    }
}

/// Whether a string is written as TDX writes formulas: brackets, operators, CLOSE or C.
fn is_formula_like(name: &str) -> bool {
    let name = name.split('@').next().unwrap_or_default();
    let capitals = |word: &str| {
        word.starts_with(|c: char| c.is_ascii_uppercase())
            && word
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    };
    name.contains(|c| "()+-*/<>=!&|,".contains(c)) || name.split(|c| !is_word(c)).any(capitals)
}
