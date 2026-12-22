//! strategy validate (wequant/service/strategies.py): a strategy given inline or as a saved version, checked.

use std::path::Path;

use wq_core::strategy::{FormError, Key, SpecError, SpecErrors, Strategy, weight_shares};

use crate::Context;
use crate::error::usage;
use crate::json::{self, JsonValue};
use crate::library::{Library, NotRead, read_warnings};
use crate::models::{ErrorBody, ErrorDetail, StrategyCheck, StrategyRequest, StrategySpec, TextPosition, Warning};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::pools::{pool_drift, scope_warnings};
use crate::types::{Exit, Loc};

/// Check a strategy: its hash, canonical form, weight shares and the saved versions with the same content.
pub fn strategy_validate(request: StrategyRequest, context: &Context) -> Answer<StrategyCheck> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let (strategy, mut warnings) = resolve(&request, &library)?;
    let found = strategy.hash();
    warnings.extend(scope_warnings(&strategy, &home));
    Ok(StrategyCheck {
        form: spec_of(&strategy)?,
        saved_as: library.saved_as(&found),
        strategy_hash: found,
        weight_shares: weight_shares(&strategy).into_iter().collect(),
        warnings,
        pool_drift: pool_drift(&strategy, &home),
    })
}

/// The saved strategies of the data root.
pub fn library(home: &Path) -> Library {
    Library::new(home.join("strategies"))
}

/// The core strategy of an inline or a saved strategy, with the warnings of reading a saved one.
pub fn resolve(request: &StrategyRequest, library: &Library) -> Answer<(Strategy, Vec<Warning>)> {
    if let Some(spec) = &request.strategy {
        return Ok((to_strategy(spec, &["strategy"])?, Vec::new()));
    }
    let saved = request.saved.as_ref().expect("the request gives strategy or saved");
    let (entry, version, strategy) = library.load(&saved.id, saved.n).map_err(|e| located(e, "saved"))?;
    let warnings = read_warnings(&entry, &version, &strategy);
    Ok((strategy, warnings))
}

/// The core strategy of a StrategySpec; USAGE with every field error located under loc.
pub fn to_strategy(spec: &StrategySpec, loc: &[&str]) -> Answer<Strategy> {
    let form = json::form_of(&JsonValue::of(spec));
    Strategy::from_form(&form).map_err(|error| refused(error, loc))
}

/// The strategy as the core reads it, every default filled in (StrategySpec.model_validate(strategy.form)).
fn spec_of(strategy: &Strategy) -> Answer<StrategySpec> {
    serde::Deserialize::deserialize(json::of_form(&strategy.form())).map_err(|e: serde::de::value::Error| {
        ErrorBody::new(Exit::Internal, format!("ValidationError: {e}"), Vec::new(), true)
    })
}

/// A library's refusal as the service's, located under loc: NOT_FOUND, or USAGE (strategies.located).
fn located(error: NotRead, loc: &str) -> ErrorBody {
    match error {
        NotRead::NotSaved(code, message) => {
            let field = if code == "unknown_version" { "n" } else { "id" };
            let detail = ErrorDetail::new(code, message.clone(), vec![loc.into(), field.into()]);
            ErrorBody::new(Exit::NotFound, message, vec![detail], true)
        }
        NotRead::Newer(message) => usage(
            vec![ErrorDetail::new("bad_file", message, vec![loc.into(), "id".into()])],
            true,
        ),
        NotRead::Spec(error) => usage(spec_details(&error.into(), &[loc]), true),
        NotRead::Form(error) => refused(error, &[loc]),
    }
}

/// A form's refusal as USAGE under loc. An ExprError outside any place in a formula's text (Python lets it through,
/// INTERNAL) is refused at loc; a ValueError (MetricSpec's, which no strategy form reads) is Python's INTERNAL.
fn refused(error: FormError, loc: &[&str]) -> ErrorBody {
    match error {
        FormError::Spec(errors) => usage(spec_details(&errors, loc), errors.complete),
        FormError::Expr(error) => {
            let mut detail = ErrorDetail::new(error.code, error.message.clone(), locate(loc, &[]));
            detail.path = error.path.iter().map(|&i| i as i64).collect();
            usage(vec![detail], true)
        }
        FormError::Value(message) => ErrorBody::new(Exit::Internal, format!("ValueError: {message}"), vec![], true),
    }
}

/// One detail per field error of a description (details.spec_details).
pub fn spec_details(errors: &SpecErrors, loc: &[&str]) -> Vec<ErrorDetail> {
    errors.errors.iter().map(|error| spec_detail(error, loc)).collect()
}

fn spec_detail(error: &SpecError, loc: &[&str]) -> ErrorDetail {
    let mut detail = ErrorDetail::new(error.code, error.message.clone(), locate(loc, &error.loc));
    detail.path = error.path.iter().map(|&i| i as i64).collect();
    detail.position = error.position.as_ref().map(|p| TextPosition {
        line: p.span.line as i64,
        col: p.span.col as i64,
        end_line: p.span.end_line as i64,
        end_col: p.span.end_col as i64,
        token: p.token.clone(),
    });
    detail
}

fn locate(prefix: &[&str], keys: &[Key]) -> Vec<Loc> {
    let keys = keys.iter().map(|key| match key {
        Key::Name(name) => Loc::Key(name.clone()),
        Key::Index(i) => Loc::Index(*i as i64),
    });
    prefix.iter().map(|&k| Loc::Key(k.into())).chain(keys).collect()
}
