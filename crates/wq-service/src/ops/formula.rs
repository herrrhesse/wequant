//! formula check and formula format (wequant/service/formula.py, S4.1): TDX-style formula text checked as it is
//! typed, and expression trees written back as text.

use wq_core::expr::{Kind, from_form};
use wq_core::formula::{CompileError, FormulaError, Term, Variable, compile_formula, format_formula};

use crate::Context;
use crate::hints::try_hint;
use crate::json::{JsonValue, form_of, of_form};
use crate::models::{
    ErrorBody, ErrorDetail, FormatRequest, Formatted, FormattedFormula, FormulaCheck, FormulaIssue, FormulaRequest,
    FormulaVariable, Period, VariableKind,
};
use crate::operations::Answer;
use crate::ops::expr::{expr_detail, kind};
use crate::pyfmt::{repr_float, repr_str};
use crate::types::{Exit, Loc};
use crate::validate::lax_float;

/// The hint of a formula nesting deeper than wq_core's MAX_NESTING, which only the App refuses (Python's recursion
/// fails sooner: app_only::DIFFERENT_ANSWERS).
pub const NESTING_HINT: &str = "公式里的括号、函数或正负号嵌套超过 500 层：请把里面的一部分拆成变量（名字 := ...）";

/// Compile the formula without data; what is wrong comes back in errors, not as a failure.
pub fn formula_check(request: FormulaRequest, _: &Context) -> Answer<FormulaCheck> {
    let role = request.role.map(|r| r.as_str());
    let compiled = match compile_formula(&request.text, request.period.as_str(), role) {
        Ok(compiled) => compiled,
        Err(error) => {
            let nesting = matches!(&error, CompileError::Formula(e) if e.is_too_nested());
            return refused(issue(&error, nesting.then(|| NESTING_HINT.to_string()))?);
        }
    };
    if let Some((error, hint)) = compiled.variables.iter().find_map(not_finite) {
        return refused(issue(&CompileError::Formula(error), hint)?);
    }
    let warnings = compiled
        .warnings
        .iter()
        .map(|w| issue(&CompileError::Formula(w.clone()), None))
        .collect::<Answer<_>>()?;
    Ok(FormulaCheck {
        ok: true,
        tree: of_form(&compiled.expr.form()),
        key: Some(compiled.expr.key()),
        kind: Some(kind(compiled.expr.kind())),
        output: compiled.output.clone(),
        variables: compiled.variables.iter().map(variable).collect(),
        errors: Vec::new(),
        warnings,
    })
}

fn refused(error: FormulaIssue) -> Answer<FormulaCheck> {
    Ok(FormulaCheck {
        ok: false,
        tree: JsonValue::Null,
        key: None,
        kind: None,
        output: None,
        variables: Vec::new(),
        errors: vec![error],
        warnings: Vec::new(),
    })
}

/// A constant line whose value is no finite number, and the App's own hint, if any. Python's FormulaVariable takes a
/// float, so it reads a quoted name as a number (" 1_000 " is 1000.0) and fails INTERNAL on any other, and on inf
/// and nan; the App refuses those as Python refuses them used (app_only::DIFFERENT_ANSWERS).
fn not_finite(v: &Variable) -> Option<(FormulaError, Option<String>)> {
    match &v.value {
        Term::Text(text) if lax_float(text).is_err() => {
            let message = format!("a quoted name {} cannot be computed with", repr_str(text));
            Some((FormulaError::new("needs_series", message, Some(v.span), None), None))
        }
        Term::Num(x) if !x.is_finite() => {
            let (name, value) = (&v.name, repr_float(*x));
            let message = format!("{name} must be a finite number, not {value}");
            let hint = format!("常数 {name} 的值是 {value}，不是有限的数：数的大小不能超过约 1.8e308，请检查它的写法");
            Some((
                FormulaError::new("bad_constant", message, Some(v.span), None),
                Some(hint),
            ))
        }
        _ => None,
    }
}

fn variable(v: &Variable) -> FormulaVariable {
    let (kind, value) = match &v.value {
        Term::Tree(expr) => match expr.kind() {
            Kind::Num => (VariableKind::Num, None),
            Kind::Bool => (VariableKind::Bool, None),
        },
        Term::Num(x) => (VariableKind::Const, Some(*x)),
        Term::Text(text) => (VariableKind::Const, lax_float(text).ok()),
    };
    FormulaVariable {
        name: v.name.clone(),
        line: i64::try_from(v.line).unwrap_or(i64::MAX),
        kind,
        value,
        output: v.output,
        used: v.used,
    }
}

/// The issue of an error or warning, with the App's own hint or else Python's; INTERNAL where Python's hint fails
/// (hints::try_hint).
fn issue(error: &CompileError, hint: Option<String>) -> Answer<FormulaIssue> {
    let (code, message) = (error.code(), error.message());
    let hint = match hint {
        Some(hint) => Some(hint),
        None => try_hint(code, &[Loc::Key("text".into())], message)
            .map_err(|why| ErrorBody::new(Exit::Internal, format!("ValueError: {why}"), Vec::new(), true))?,
    };
    let place = match error {
        CompileError::Formula(FormulaError {
            span: Some(span),
            token,
            ..
        }) => Some((span, token.clone())),
        _ => None,
    };
    let at =
        |f: fn(&wq_core::formula::Span) -> usize| place.as_ref().map(|(s, _)| i64::try_from(f(s)).unwrap_or(i64::MAX));
    Ok(FormulaIssue {
        code: code.to_string(),
        message: message.to_string(),
        hint,
        line: at(|s| s.line),
        col: at(|s| s.col),
        end_line: at(|s| s.end_line),
        end_col: at(|s| s.end_col),
        token: place.and_then(|(_, token)| token),
    })
}

/// Each tree written as TDX-style text, without variables; a WEEK or MONTH at its root becomes the period.
pub fn formula_format(request: FormatRequest, _: &Context) -> Answer<Formatted> {
    let formulas = request
        .forms
        .iter()
        .enumerate()
        .map(|(i, form)| formatted(form, i))
        .collect();
    Ok(Formatted { formulas })
}

fn formatted(form: &JsonValue, i: usize) -> FormattedFormula {
    let loc = vec![Loc::from("forms"), Loc::from(i)];
    let error = match from_form(&form_of(form)) {
        Err(error) => expr_detail(&error, loc),
        Ok(expr) => match format_formula(&expr) {
            Ok((text, period)) => {
                let period = match period {
                    "week" => Period::Week,
                    "month" => Period::Month,
                    _ => Period::Day,
                };
                return FormattedFormula {
                    text: Some(text),
                    period: Some(period),
                    error: None,
                };
            }
            Err(message) => ErrorDetail::new("not_a_form", message, loc),
        },
    };
    FormattedFormula {
        text: None,
        period: None,
        error: Some(error),
    }
}
