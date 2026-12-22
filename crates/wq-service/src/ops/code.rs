//! strategy code-check (wequant/service/code.py, S4.9): a strategy written as JSON text, checked layer by layer, every
//! issue placed in the text.

use wq_core::strategy::summary::{sentence, summary};

use crate::Context;
use crate::code::{checked, is_error, issue, sort};
use crate::models::{CodeCheck, CodeCheckRequest, CodeIssue, CodeIssueLayer, CodeLayer, IssueLevel};
use crate::operations::Answer;
use crate::ops::data::{open, reading};
use crate::ops::homes::home;
use crate::ops::pools::Data;
use crate::ops::strategies::{library, spec_of};

/// Why the trial, a screen on the data's last day, does not run (app_only::DIFFERENT_ANSWERS).
// TODO: once screen is ported, the trial screens the strategy, as Python does.
const NO_SCREEN: &str = "试跑要按最新一天的数据选一次股，桌面版还不能做这一步";

/// The strategy's JSON text checked layer by layer, each issue with where it is and how to fix it.
pub fn strategy_code_check(request: CodeCheckRequest, context: &Context) -> Answer<CodeCheck> {
    let (home, _) = home(context)?;
    let text: Vec<char> = request.code.chars().collect();
    let data = open(&home, None).and_then(|store| reading(&home, &store, Data::of));
    let mut read = checked(&text, data.as_ref().ok()); // data that does not read: checked as without any
    if read.strategy.is_some() && request.trial {
        match data.map_err(|failure| failure.detail.into_iter().next().expect("a refusal has a detail")) {
            Err(why) if why.code == "no_store" => {
                read.issues.push(warning("trial_no_data", None)); // the layer stays skipped
            }
            Err(why) => {
                let reason = why.hint.unwrap_or(why.message);
                read.add(CodeLayer::Trial, vec![warning("trial_failed", Some(&reason))]);
            }
            Ok(_) => read.add(CodeLayer::Trial, vec![warning("trial_failed", Some(NO_SCREEN))]),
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
            .map_or_else(Vec::new, |hash| library(&home).listed().saved_as(hash)),
        strategy_hash: hash,
        issues,
        layers,
        trial: None,
    })
}

fn warning(code: &str, reason: Option<&str>) -> CodeIssue {
    let (level, layer) = (IssueLevel::Warning, CodeIssueLayer::Trial);
    match reason {
        Some(reason) => issue(level, layer, code, [("reason", reason.into())]),
        None => issue(level, layer, code, []),
    }
}
