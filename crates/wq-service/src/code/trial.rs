//! What a screen on the data's last day says of a strategy that is otherwise in order: a filter that leaves no stock or
//! turns none away, fewer stocks than wanted, a factor mostly without a value.

use wq_core::strategy::Strategy;

use super::{Written, issue, said};
use crate::jsontext::Part;
use crate::models::{CodeIssue, CodeIssueLayer, CodeTrial, FunnelKind, FunnelStep, IssueLevel, Role, ScreenResult};
use crate::ops::labels::warning_text;
use crate::types::{Loc, Param};

/// A factor without a value for more than this share of the stocks it ranks is worth a look.
const MISSING_SHARE: f64 = 0.5;

/// The screen in short, as the check's answer has it.
pub fn tried(found: &ScreenResult) -> CodeTrial {
    CodeTrial {
        data_version: found.data_version,
        date: found.date,
        funnel: found.funnel.clone(),
        scored: found.scored_count,
        chosen: with_role(found, Role::Target),
        backups: with_role(found, Role::Backup),
    }
}

fn with_role(found: &ScreenResult, role: Role) -> i64 {
    found.rows.iter().filter(|row| row.role == role).count() as i64
}

/// The issues the screen of the strategy written shows, each at the field it is about.
pub fn issues(written: &Written, strategy: &Strategy, found: &ScreenResult) -> Vec<CodeIssue> {
    let day = || Param::Str(found.date.to_string());
    let at = |loc: Vec<Loc>, issue: CodeIssue| CodeIssue {
        position: written.at(&loc, Part::Whole),
        loc,
        ..issue
    };
    let mut issues = Vec::new();
    let steps: Vec<&FunnelStep> = found.funnel.iter().filter(|step| step.chain).collect();
    for (before, step) in steps.iter().zip(&steps[1..]) {
        let given = || [("date", day()), ("step", Param::Str(step.step.clone()))];
        let loc = step_loc(strategy, step);
        if before.left > Some(0) && step.left == Some(0) {
            issues.push(at(loc, warns("trial_none_left", given())));
            break;
        }
        let filter = matches!(step.kind, FunnelKind::Condition | FunnelKind::Group);
        if filter && step.left == before.left {
            issues.push(at(loc, warns("trial_no_effect", given())));
        }
    }
    let chosen = with_role(found, Role::Target);
    let wanted = strategy.top_n.as_ref().map(|top_n| top_n.count() as i64);
    if let Some(wanted) = wanted.filter(|&wanted| 0 < chosen && chosen < wanted) {
        let given = [
            ("date", day()),
            ("chosen", Param::Int(chosen)),
            ("top_n", Param::Int(wanted)),
        ];
        issues.push(at(vec!["top_n".into()], warns("trial_short", given)));
    }
    let unscored: Vec<_> = found.rejects.iter().filter(|r| r.kind == FunnelKind::Scored).collect();
    let ranked = found.rows.len() + unscored.len();
    for (i, factor) in strategy.factors.iter().enumerate() {
        let without = |missing: &Option<String>| missing.as_deref() == Some(factor.name.as_str());
        let missing = unscored.iter().filter(|reject| without(&reject.missing)).count();
        if factor.enabled && missing as f64 > MISSING_SHARE * ranked as f64 {
            let given = [
                ("date", day()),
                ("name", Param::Str(factor.name.clone())),
                ("missing", Param::Int(missing as i64)),
                ("scored", Param::Int(ranked as i64)),
            ];
            issues.push(at(
                vec!["factors".into(), i.into()],
                warns("trial_factor_missing", given),
            ));
        }
    }
    let open = found
        .warnings
        .iter()
        .filter(|w| ["week_open", "month_open"].contains(&w.code.as_str()));
    issues.extend(open.map(|w| {
        let text = warning_text(&w.code, &w.params);
        said(
            IssueLevel::Warning,
            CodeIssueLayer::Trial,
            &w.code,
            text,
            w.params.clone(),
        )
    }));
    issues
}

fn warns<const N: usize>(code: &str, given: [(&str, Param); N]) -> CodeIssue {
    issue(IssueLevel::Warning, CodeIssueLayer::Trial, code, given)
}

/// The field a funnel step is about.
fn step_loc(strategy: &Strategy, step: &FunnelStep) -> Vec<Loc> {
    match step.kind {
        FunnelKind::Condition | FunnelKind::Group => {
            let at = strategy.filters.iter().position(|filter| filter.name() == step.step);
            vec!["filters".into(), at.expect("a filter of the strategy").into()]
        }
        FunnelKind::Universe => vec!["universe".into()],
        FunnelKind::Pool => vec!["pool".into()],
        FunnelKind::Scored => vec!["factors".into()],
        _ => vec![],
    }
}
