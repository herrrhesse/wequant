//! strategy validate | summary | list | versions | show (wequant/service/strategies.py): strategies and their saved
//! versions, read only.

use std::path::Path;

use wq_core::strategy::summary::{Number, Part, sentence, summary};
use wq_core::strategy::{FormError, Int, Key, SpecError, SpecErrors, Strategy, weight_shares};

use crate::Context;
use crate::app_only::SAVED_BEYOND_HINT;
use crate::error::usage;
use crate::json::{self, JsonValue};
use crate::library::{Entry, Library, NotRead, read_warnings};
use crate::models::{
    ErrorBody, ErrorDetail, SavedStrategy, ShowRequest, StrategyCheck, StrategyInfo, StrategyList, StrategyListRequest,
    StrategyRequest, StrategySpec, StrategySummary, StrategyVersionInfo, StrategyVersions, SummaryPart, TextPosition,
    UnreadableStrategy, UnreadableVersion, VersionsRequest, Warning,
};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::pools::{pool_drift, scope_warnings};
use crate::pyjson;
use crate::types::{Exit, Loc, Param};
use crate::validate::validated;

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

/// The strategy in one Chinese sentence, with the fields each fragment describes.
pub fn strategy_summary(request: StrategyRequest, context: &Context) -> Answer<StrategySummary> {
    let (home, _) = home(context)?;
    let (strategy, _) = resolve(&request, &library(&home))?;
    let parts = summary(&strategy);
    Ok(StrategySummary {
        strategy_hash: strategy.hash(),
        text: sentence(&parts),
        parts: parts.into_iter().map(summary_part).collect(),
    })
}

fn summary_part(part: Part) -> SummaryPart {
    let number = |number| match number {
        Number::Int(Int::Small(n)) => Param::Int(n),
        // none is beyond i64: a request's integers fit it, a version file's are checked (fits_a_request)
        Number::Int(Int::Big(digits)) => Param::Float(digits.parse().unwrap_or(f64::INFINITY)),
        Number::Float(x) => Param::Float(x),
        Number::Text(text) => Param::Str(text),
    };
    let fields = part.loc.into_iter();
    SummaryPart {
        loc: fields.map(|keys| keys.into_iter().map(Loc::from).collect()).collect(),
        text: part.text,
        params: part
            .params
            .into_iter()
            .map(|(name, n)| (name, Some(number(n))))
            .collect(),
    }
}

/// The saved strategies by id, archived ones only when asked for; those the App cannot open are named with why,
/// archived or not (their meta.json may not say).
pub fn strategy_list(request: StrategyListRequest, context: &Context) -> Answer<StrategyList> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let listed = library.listed();
    let rows = listed
        .entries
        .iter()
        .filter(|entry| request.archived || !entry.archived);
    Ok(StrategyList {
        rows: rows.map(|entry| strategy_info(entry, &library)).collect(),
        unreadable: listed.unreadable.into_iter().map(unreadable_strategy).collect(),
    })
}

fn strategy_info(entry: &Entry, library: &Library) -> StrategyInfo {
    let current = entry.current();
    StrategyInfo {
        id: entry.id.clone(),
        name: entry.name.clone(),
        created_at: entry.created_at.clone(),
        archived: entry.archived,
        versions: entry.versions.len() as i64,
        current_n: current.n,
        current_hash: current.strategy_hash.clone(),
        current_saved_at: current.saved_at.clone(),
        mode: library.mode(&entry.id, current.n),
    }
}

/// A strategy the App cannot open, with the code and hint strategy_show refuses it with.
fn unreadable_strategy((id, name, why): (String, Option<String>, NotRead)) -> UnreadableStrategy {
    let refusal = located(why, &[]);
    let detail = refusal
        .detail
        .into_iter()
        .next()
        .expect("a strategy's refusal has a detail");
    UnreadableStrategy {
        id,
        name,
        code: detail.code,
        hint: detail.hint.expect("a hint for every strategy the App cannot open"),
    }
}

/// One strategy's versions, oldest first, and which of its files do not read.
pub fn strategy_versions(request: VersionsRequest, context: &Context) -> Answer<StrategyVersions> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let entry = library.entry(&request.id).map_err(|e| located(e, &[]))?;
    let current = entry.current().n;
    let row = |v: &crate::library::Version| StrategyVersionInfo {
        n: v.n,
        strategy_hash: v.strategy_hash.clone(),
        saved_at: v.saved_at.clone(),
        strategy_version: v.strategy_version,
        note: v.note.clone(),
        current: v.n == current,
        mode: library.mode(&entry.id, v.n),
    };
    let unreadable = library.unreadable(&entry).into_iter().map(|n| UnreadableVersion {
        n,
        hint: format!("第 {n} 版的文件读不出来，打不开"),
    });
    Ok(StrategyVersions {
        rows: entry.versions.iter().map(row).collect(),
        unreadable: unreadable.collect(),
        id: entry.id.clone(),
        name: entry.name.clone(),
        archived: entry.archived,
    })
}

/// One saved version (the current one without n) with its content and summary.
pub fn strategy_show(request: ShowRequest, context: &Context) -> Answer<SavedStrategy> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let refuse = |why| located(why, &[]);
    let (entry, version, strategy) = library.load(&request.id, request.n).map_err(refuse)?;
    fits_a_request(&strategy, &[])?;
    let code = library.code(&entry, version.n).map_err(refuse)?;
    let mut warnings = read_warnings(&entry, &version, &strategy);
    warnings.extend(scope_warnings(&strategy, &home));
    Ok(SavedStrategy {
        strategy: spec_of(&strategy)?,
        mode: library.mode(&entry.id, version.n),
        code,
        summary: sentence(&summary(&strategy)),
        warnings,
        pool_drift: pool_drift(&strategy, &home),
        id: entry.id,
        name: entry.name,
        n: version.n,
        strategy_hash: version.strategy_hash,
        saved_at: version.saved_at,
        strategy_version: version.strategy_version,
        note: version.note,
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
    let (entry, version, strategy) = library.load(&saved.id, saved.n).map_err(|e| located(e, &["saved"]))?;
    fits_a_request(&strategy, &["saved"])?;
    let warnings = read_warnings(&entry, &version, &strategy);
    Ok((strategy, warnings))
}

/// The core strategy of a StrategySpec; USAGE with every field error located under loc.
pub fn to_strategy(spec: &StrategySpec, loc: &[&str]) -> Answer<Strategy> {
    let form = json::form_of(&JsonValue::of(spec));
    Strategy::from_form(&form).map_err(|error| refused(error, loc))
}

/// Refuse a version file's strategy, under loc, where a request giving it would be: at an int beyond 64 bits.
fn fits_a_request(strategy: &Strategy, loc: &[&str]) -> Answer<()> {
    let Err(error) = spec_of(strategy) else {
        return Ok(());
    };
    let Err((mut details, complete)) = validated("StrategySpec", &pyjson::value(&strategy.form())) else {
        return Err(error);
    };
    for detail in &mut details {
        detail.loc.splice(..0, locate(loc, &[]));
        detail.hint = Some(SAVED_BEYOND_HINT.into());
    }
    Err(usage(details, complete))
}

/// The strategy as the core reads it, every default filled in (StrategySpec.model_validate(strategy.form)).
fn spec_of(strategy: &Strategy) -> Answer<StrategySpec> {
    serde::Deserialize::deserialize(json::of_form(&strategy.form())).map_err(|e: serde::de::value::Error| {
        ErrorBody::new(Exit::Internal, format!("ValidationError: {e}"), Vec::new(), true)
    })
}

/// A library's refusal as the service's, located under loc: NOT_FOUND, or USAGE (strategies.located).
fn located(error: NotRead, loc: &[&str]) -> ErrorBody {
    let under = |field: &str| locate(loc, &[field.into()]);
    match error {
        NotRead::NotSaved(code, message) => {
            let field = if code == "unknown_version" { "n" } else { "id" };
            let detail = ErrorDetail::new(code, message.clone(), under(field));
            ErrorBody::new(Exit::NotFound, message, vec![detail], true)
        }
        NotRead::Newer(message) => usage(vec![ErrorDetail::new("bad_file", message, under("id"))], true),
        NotRead::Spec(error) => usage(spec_details(&error.into(), loc), true),
        NotRead::Form(error) => refused(error, loc),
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
