//! expr check (wequant/service/expr.py): a signal expression's canonical form, in JSON text, built and checked
//! without data.

use wq_core::expr::{Expr, ExprError, Kind, from_form};

use crate::Context;
use crate::error::usage;
use crate::models::{ErrorDetail, ExprCheck, ExprKind, ExprRequest};
use crate::operations::Answer;
use crate::pyjson;
use crate::types::Loc;

/// The form's canonical key and kind; a refused form is a usage error.
pub fn expr_check(request: ExprRequest, _: &Context) -> Answer<ExprCheck> {
    let expr = parse(&request.form)?;
    Ok(ExprCheck {
        key: expr.key(),
        kind: kind(expr.kind()),
    })
}

/// The checked expression of a form in JSON text; USAGE if the text is not JSON or not a valid form.
pub(crate) fn parse(text: &str) -> Answer<Expr> {
    let form = pyjson::loads_form(text).map_err(|error| {
        usage(
            vec![ErrorDetail::new(
                "not_json",
                format!("the form is not JSON: {error}"),
                Vec::new(),
            )],
            true,
        )
    })?;
    from_form(&pyjson::form(&form)).map_err(|error| usage(vec![expr_detail(&error, Vec::new())], true))
}

/// The detail of a refused expression (details.expr_detail).
pub(crate) fn expr_detail(error: &ExprError, loc: Vec<Loc>) -> ErrorDetail {
    let mut detail = ErrorDetail::new(error.code, &error.message, loc);
    detail.path = error
        .path
        .iter()
        .map(|&i| i64::try_from(i).unwrap_or(i64::MAX))
        .collect();
    detail
}

pub(crate) fn kind(kind: Kind) -> ExprKind {
    match kind {
        Kind::Num => ExprKind::Num,
        Kind::Bool => ExprKind::Bool,
    }
}
