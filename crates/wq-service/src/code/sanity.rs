//! The sanity layer (code.py _sanity): what is valid but hardly meant, and what the data cannot give it.

use wq_core::strategy::Strategy;
use wq_core::strategy::sanity::{Hint, hints, reach};
use wq_core::strategy::summary::Number;

use super::{Written, issue, said};
use crate::jsontext::Part;
use crate::models::{CodeIssue, CodeIssueLayer, IssueLevel};
use crate::ops::labels::{Entry, PERIOD_TEXT, REBALANCE_PERIODS, SELL_RULES, code_issue_text, warning_text};
use crate::ops::scopes::{Data, scope_warnings_on};
use crate::pyfmt::repr_float;
use crate::types::{Loc, Param, Params};

/// The hints on a valid strategy; with data, also the expressions longer than it and the scope's warnings.
pub fn sanity(written: &Written, strategy: &Strategy, data: Option<&Data>) -> Vec<CodeIssue> {
    let mut found: Vec<CodeIssue> = hints(strategy)
        .into_iter()
        .map(|hint| hint_issue(written, hint))
        .collect();
    let Some(data) = data else {
        return found;
    };
    let at = |loc: Vec<Loc>, issue: CodeIssue| CodeIssue {
        position: written.at(&loc, Part::Whole),
        loc,
        ..issue
    };
    for (name, needed, loc) in reach(strategy)
        .into_iter()
        .filter(|(_, needed, _)| *needed > data.days as u128)
    {
        let needed = i64::try_from(needed).map_or_else(|_| Param::Big(needed.to_string()), Param::Int);
        let given = [("name", name.into()), ("needed", needed), ("have", data.days.into())];
        let long = issue(IssueLevel::Warning, CodeIssueLayer::Sanity, "bars_beyond_data", given);
        found.push(at(loc.iter().map(Loc::from).collect(), long));
    }
    for warning in scope_warnings_on(strategy, Some(data)) {
        let loc: &[&str] = match warning.code.as_str() {
            "stocks_not_in_data" => &["pool", "stocks", "codes"],
            _ => &["pool"],
        };
        let text = warning_text(&warning.code, &warning.params);
        let scope = said(
            IssueLevel::Warning,
            CodeIssueLayer::Sanity,
            &warning.code,
            text,
            warning.params,
        );
        found.push(at(loc.iter().map(|&key| key.into()).collect(), scope));
    }
    found
}

fn hint_issue(written: &Written, hint: Hint) -> CodeIssue {
    let loc: Vec<Loc> = hint.loc.iter().map(Loc::from).collect();
    // a number written as a percent: the fraction in its place
    let fixed = hint.params.iter().find_map(|(name, value)| match value {
        Number::Float(fixed) if *name == "fixed" => Some(repr_float(*fixed)),
        _ => None,
    });
    let mut params: Params = Params::new();
    for (name, value) in hint.params {
        params.insert(name.to_string(), Some(value.into()));
    }
    let words = more_words(hint.code, &params);
    params.extend(
        words
            .into_iter()
            .map(|(name, word)| (name.to_string(), Some(word.into()))),
    );
    let written_value = params.get("value").cloned().flatten();
    CodeIssue {
        position: written.at(&loc, if fixed.is_some() { Part::Value } else { Part::Whole }),
        fix: fixed
            .as_ref()
            .zip(written_value)
            .map(|(fixed, value)| format!("把 {value} 改成 {fixed}")),
        replacement: fixed,
        loc,
        ..said(
            IssueLevel::Warning,
            CodeIssueLayer::Sanity,
            hint.code,
            code_issue_text(hint.code, &params),
            params,
        )
    }
}

/// The words a hint's sentence needs beyond its numbers.
fn more_words(code: &str, params: &Params) -> Vec<(&'static str, &'static str)> {
    let name = |table: &[Entry], param: &str| {
        let code = params[param].as_ref().map(Param::to_string);
        table
            .iter()
            .find(|(known, ..)| Some(*known) == code.as_deref())
            .expect("a code of the table")
            .1
    };
    match code {
        "stop_tight" | "stop_loose" => vec![("rule_name", name(SELL_RULES, "rule"))],
        "period_slower_than_rebalance" => {
            let monthly = params["period"] == Some("month".into());
            vec![
                ("period_name", name(PERIOD_TEXT, "period")),
                ("rebalance_name", name(REBALANCE_PERIODS, "rebalance")),
                ("period_end", if monthly { "月末" } else { "周末" }),
            ]
        }
        _ => Vec::new(),
    }
}
