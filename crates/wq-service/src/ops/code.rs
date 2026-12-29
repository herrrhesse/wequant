//! strategy code-check (wequant/service/code.py, S4.9): a strategy written as JSON text, checked layer by layer, every
//! issue placed in the text.

use wq_core::strategy::summary::{sentence, summary};

use crate::Context;
use crate::code::{Written, checked, is_error, issue, sort, trial};
use crate::models::{CodeCheck, CodeCheckRequest, CodeIssue, CodeIssueLayer, CodeLayer, IssueLevel, ScreenRequest};
use crate::operations::Answer;
use crate::ops::data::{open, reading};
use crate::ops::homes::home;
use crate::ops::scopes::Data;
use crate::ops::screen::screen;
use crate::ops::strategies::{library, spec_of};

/// The strategy's JSON text checked layer by layer, each issue with where it is and how to fix it.
pub fn strategy_code_check(request: CodeCheckRequest, context: &Context) -> Answer<CodeCheck> {
    let (home, _) = home(context)?;
    let text: Vec<char> = request.code.chars().collect();
    let data = open(&home, None).and_then(|store| reading(&home, &store, Data::of));
    let mut read = checked(&text, data.as_ref().ok()); // data that does not read: checked as without any
    let mut tried = None;
    if let Some(strategy) = read.strategy.clone().filter(|_| request.trial) {
        let request = ScreenRequest {
            strategy: Some(spec_of(&strategy)?),
            ..ScreenRequest::default()
        };
        match data.and_then(|_| screen(request, context)) {
            Ok(found) => {
                let written = Written::read(&text, usize::MAX).expect("a text read before");
                read.add(CodeLayer::Trial, trial::issues(&written, &strategy, &found));
                tried = Some(trial::tried(&found));
            }
            Err(failure) => {
                let why = failure.detail.into_iter().next().expect("a refusal has a detail");
                if why.code == "no_store" {
                    read.issues.push(warning("trial_no_data", None)); // the layer stays skipped
                } else {
                    let reason = why.hint.unwrap_or(why.message);
                    read.add(CodeLayer::Trial, vec![warning("trial_failed", Some(&reason))]);
                }
            }
        }
    }
    let layers = read.layers();
    let (strategy, mut issues) = (read.strategy, read.issues);
    sort(&mut issues);
    let hash = strategy.as_ref().map(wq_core::strategy::Strategy::hash);
    Ok(CodeCheck {
        ok: !issues.iter().any(is_error),
        form: strategy.as_ref().map(spec_of).transpose()?,
        summary: strategy.as_ref().map(|strategy| sentence(&summary(strategy))),
        saved_as: hash
            .as_ref()
            .map_or_else(Vec::new, |hash| library(&home).saved_as(hash)),
        strategy_hash: hash,
        issues,
        layers,
        trial: tried,
    })
}

fn warning(code: &str, reason: Option<&str>) -> CodeIssue {
    let (level, layer) = (IssueLevel::Warning, CodeIssueLayer::Trial);
    match reason {
        Some(reason) => issue(level, layer, code, [("reason", reason.into())]),
        None => issue(level, layer, code, []),
    }
}
