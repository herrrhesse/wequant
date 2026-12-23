//! expr check and expr eval (wequant/service/expr.py): a signal expression's canonical form, in JSON text, built and
//! checked without data, or its values on a panel.

use std::collections::HashMap;

use wq_core::expr::{Expr, ExprError, Kind, evaluate, from_form};
use wq_core::panel::{Load, Panel};

use super::data::{epoch_days, not_found, open};
use super::homes::home;
use super::panel::{cells, of_panel};
use crate::Context;
use crate::error::usage;
use crate::models::{ErrorDetail, EvalRequest, EvalResult, ExprCheck, ExprKind, ExprRequest};
use crate::operations::Answer;
use crate::pyjson;
use crate::types::{Date, Loc};

/// The form's canonical key and kind; a refused form is a usage error.
pub fn expr_check(request: ExprRequest, _: &Context) -> Answer<ExprCheck> {
    let expr = parse(&request.form)?;
    Ok(ExprCheck {
        key: expr.key(),
        kind: kind(expr.kind()),
    })
}

/// The form's value in each cell of [start, end], computed from the first trading day so windows see all history. A
/// cross-sectional operator ranks among the request's stocks only, as Python's does.
pub fn expr_eval(request: EvalRequest, context: &Context) -> Answer<EvalResult> {
    let expr = parse(&request.form)?;
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let codes: Vec<String> = request.codes.iter().map(|code| code.0.clone()).collect();
    let load = Load {
        end: request.end.map(epoch_days),
        codes: Some(&codes),
        ..Load::default()
    };
    let rows = of_panel(&home, &store, [Some("codes"), None], |store| {
        let panel = Panel::load(store, load)?;
        let first = request
            .start
            .map_or(0, |day| panel.dates().partition_point(|&d| d < epoch_days(day)));
        if first == panel.dates().len() {
            return Ok(None);
        }
        let grid = evaluate(&expr, &panel, None, &HashMap::new())?;
        Ok(Some(cells(&panel, &[("value", grid)], first)?))
    })?;
    let shown = |day: Option<Date>| day.map_or("None".to_string(), |day| day.to_string());
    let range = || format!("no trading day in [{}, {}]", shown(request.start), shown(request.end));
    Ok(EvalResult {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        key: expr.key(),
        kind: kind(expr.kind()),
        rows: rows.ok_or_else(|| not_found("not_a_trading_day", range(), vec!["start".into()]))?,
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
