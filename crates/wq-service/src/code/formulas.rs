//! The formulas layer (code_read.py _formulas): each formula object's text compiled on its own, its errors and
//! warnings carried back from the formula to the JSON text it is written in.

use wq_core::formula::{CompileError, FormulaError, PERIODS, Span, compile_formula};
use wq_store::pyunicode::is_space;

use super::texts::{expression_role, place};
use super::{Written, general_text, said};
use crate::hints::hint;
use crate::jsontext::{Part, decoded_offsets, formula_offsets};
use crate::models::{CodeIssue, CodeIssueLayer, IssueLevel, TextPosition};
use crate::ops::formula::NESTING_HINT;
use crate::pyjson::PyValue;
use crate::types::{Loc, Param, Params};

pub fn formulas(written: &Written) -> Vec<CodeIssue> {
    let mut found = Vec::new();
    for Object { loc, form, role } in objects(&written.value) {
        let period = match form.get("period") {
            None => Some("day"),
            Some(PyValue::Str(period)) => PERIODS.iter().find(|known| *known == period).copied(),
            Some(_) => None,
        };
        let (Some(PyValue::Str(text)), Some(period)) = (form.get("text"), period) else {
            continue; // the structure says why
        };
        match compile_formula(text, period, role) {
            Ok(compiled) => {
                let warnings = compiled.warnings.iter();
                found.extend(warnings.map(|w| formula_issue(written, &loc, text, w, IssueLevel::Warning)));
            }
            Err(CompileError::Formula(error)) => {
                found.push(formula_issue(written, &loc, text, &error, IssueLevel::Error));
            }
            Err(CompileError::Expr(error)) => {
                let text = sentence(error.code, &error.message);
                let whole = said(
                    IssueLevel::Error,
                    CodeIssueLayer::Formulas,
                    error.code,
                    text,
                    Params::new(),
                );
                found.push(CodeIssue {
                    position: written.at(&loc, Part::Whole),
                    loc,
                    ..whole
                });
            }
        }
    }
    found
}

/// A formula object in a strategy's JSON value: its place and the role its formula is compiled for.
struct Object<'v> {
    loc: Vec<Loc>,
    form: &'v PyValue,
    role: Option<&'static str>,
}

/// Each formula object, in the text's order (code_read.formula_objects).
fn objects(value: &PyValue) -> Vec<Object<'_>> {
    fn walk<'v>(node: &'v PyValue, loc: &[Loc], found: &mut Vec<Object<'v>>) {
        let place = place(loc);
        match node {
            PyValue::Dict(pairs) => {
                if let Some(role) = expression_role(&place) {
                    let loc = loc.to_vec();
                    found.push(Object { loc, form: node, role });
                    return;
                }
                for (key, item) in pairs {
                    walk(item, &[loc, &[key.as_str().into()]].concat(), found);
                }
            }
            PyValue::List(items) if ["filters", "filters[].conditions", "factors"].contains(&place.as_str()) => {
                for (i, item) in items.iter().enumerate() {
                    walk(item, &[loc, &[i.into()]].concat(), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    if matches!(value, PyValue::Dict(_)) {
        walk(value, &[], &mut found);
    }
    found
}

fn sentence(code: &str, message: &str) -> String {
    hint(code, &["text".into()], message).unwrap_or_else(|| general_text(code, message))
}

/// A formula's error or warning, its place inside the formula carried back through the string's escapes.
fn formula_issue(written: &Written, loc: &[Loc], formula: &str, error: &FormulaError, level: IssueLevel) -> CodeIssue {
    let text = match error.is_too_nested() {
        true => NESTING_HINT.to_string(),
        false => sentence(error.code, &error.message),
    };
    let token = error.token.as_deref().filter(|token| !token.is_empty()); // "" at the formula's end
    let meant = token.zip(suggestion(&error.message)); // the name it says is unknown, and the closest one
    let mut params = Params::new();
    let words = [("token", token), ("close", meant.map(|(_, close)| close))];
    params.extend(
        words
            .into_iter()
            .filter_map(|(name, word)| Some((name.to_string(), Some(Param::from(word?))))),
    );
    let found = CodeIssue {
        loc: loc.to_vec(),
        ..said(level, CodeIssueLayer::Formulas, error.code, text, params)
    };
    let text_loc = [loc, &["text".into()]].concat();
    let literal = written
        .place
        .find(&text_loc)
        .expect("the formula's text is written")
        .value;
    let Some(inner) = error.span.map(|span| inner_position(span, error.token.clone())) else {
        return CodeIssue {
            position: written.position(literal),
            ..found
        };
    };
    let offsets = decoded_offsets(written.text, literal);
    let (start, end) = formula_offsets(&formula.chars().collect::<Vec<_>>(), &inner);
    let (start, end) = (offsets[start], offsets[end.max(start)]);
    let span = (start, end.max(start + 1)); // a place between characters (the formula's end): its next character
    let written_as = |name: &str| written.text[span.0..span.1].iter().copied().eq(name.chars());
    CodeIssue {
        position: written.position(span),
        formula_position: Some(inner),
        fix: meant.map(|(name, close)| format!("把 {name} 改成 {close}")),
        replacement: meant
            .filter(|(name, _)| written_as(name))
            .map(|(_, close)| close.to_string()),
        ..found
    }
}

fn inner_position(span: Span, token: Option<String>) -> TextPosition {
    TextPosition {
        line: span.line as i64,
        col: span.col as i64,
        end_line: span.end_line as i64,
        end_col: span.end_col as i64,
        token,
    }
}

/// The closest name a formula's error gives: did you mean X?
fn suggestion(message: &str) -> Option<&str> {
    let (_, after) = message.split_once("did you mean ")?;
    let word = &after[..after.find(is_space).unwrap_or(after.len())];
    word.find('?').filter(|&end| end > 0).map(|end| &word[..end])
}
