//! A strategy written as JSON text, checked layer by layer, each issue placed in the text (service/code_read.py,
//! code.py; S4.9): syntax, structure, formulas and rules, then on a valid strategy sanity.
//!
//! The text is read as strict JSON (jsontext), then as StrategySpec, its formulas compiled each on its own, then by the
//! core as a form is. Formulas are compiled even when the structure has errors; any other error leaves the layers after
//! it unchecked.

mod formulas;
mod rules;
mod sanity;
mod structure;
mod syntax;
pub mod texts;
pub mod trial;

use wq_core::strategy::Strategy;

use crate::jsontext::{Lines, Part, Place, Span};
use crate::models::{CodeIssue, CodeIssueLayer, CodeLayer, IssueLevel, LayerOutcome, LayerState, TextPosition};
use crate::ops::labels::{ERROR_CODES, code_issue_text};
use crate::ops::scopes::Data;
use crate::pyjson::PyValue;
use crate::types::{Loc, Param, Params};

/// How close a word must be to the one it is taken for (difflib.get_close_matches' cutoff).
pub const CLOSE: f64 = 0.6;
/// The most characters a strategy's text may have.
const MAX_CODE: usize = 200_000;

/// A text that reads as JSON: its value, and where each part of it is written.
#[derive(Debug)]
pub struct Written<'t> {
    pub text: &'t [char],
    pub lines: Lines<'t>,
    pub value: PyValue,
    pub place: Place,
}

impl<'t> Written<'t> {
    /// text, of max characters at most, through the syntax layer alone; else its slips as issues.
    pub fn read(text: &'t [char], max: usize) -> Result<Written<'t>, Vec<CodeIssue>> {
        syntax::read(text, max)
    }

    pub fn position(&self, span: Span) -> Option<TextPosition> {
        Some(self.lines.position(span))
    }

    /// Where part of loc is written, or what is written nearest to it (Place::at).
    pub fn at(&self, loc: &[Loc], part: Part) -> Option<TextPosition> {
        self.position(self.place.at(loc, part))
    }
}

/// A text read through the layers: its issues, how each layer went and its strategy once no layer has an error.
#[derive(Debug, Default)]
pub struct Reading {
    pub issues: Vec<CodeIssue>,
    pub strategy: Option<Strategy>,
    states: Vec<(CodeLayer, LayerOutcome)>,
}

impl Reading {
    /// The issues of a layer checked.
    pub fn add(&mut self, layer: CodeLayer, issues: Vec<CodeIssue>) {
        let state = if issues.iter().any(is_error) {
            LayerOutcome::Errors
        } else if issues.is_empty() {
            LayerOutcome::Ok
        } else {
            LayerOutcome::Warnings
        };
        self.issues.extend(issues);
        self.states.push((layer, state));
    }

    /// Every layer in the page's order, those not checked skipped.
    pub fn layers(&self) -> Vec<LayerState> {
        let layers = [
            CodeLayer::Syntax,
            CodeLayer::Structure,
            CodeLayer::Rules,
            CodeLayer::Formulas,
            CodeLayer::Sanity,
            CodeLayer::Trial,
        ];
        let state = |layer| {
            let found = self.states.iter().find(|(checked, _)| *checked == layer);
            found.map_or(LayerOutcome::Skipped, |(_, state)| *state)
        };
        layers
            .map(|layer| LayerState {
                layer,
                state: state(layer),
            })
            .into()
    }
}

/// text through the static layers, syntax to rules, and on a valid strategy sanity, on the data given.
pub fn checked(text: &[char], data: Option<&Data>) -> Reading {
    let mut reading = Reading::default();
    if let Some((written, strategy)) = read_into(&mut reading, text) {
        reading.add(CodeLayer::Sanity, sanity::sanity(&written, &strategy, data));
        reading.strategy = Some(strategy);
    }
    reading
}

/// The strategy text is written as, else its issues.
pub fn strategy_of(text: &[char]) -> Result<Strategy, Vec<CodeIssue>> {
    let mut reading = Reading::default();
    let found = read_into(&mut reading, text).map(|(_, strategy)| strategy);
    found.ok_or(reading.issues)
}

/// text through the static layers syntax, structure, formulas and rules into reading; its strategy when none has an
/// error.
fn read_into<'t>(reading: &mut Reading, text: &'t [char]) -> Option<(Written<'t>, Strategy)> {
    let written = match Written::read(text, MAX_CODE) {
        Ok(written) => written,
        Err(issues) => {
            reading.add(CodeLayer::Syntax, issues);
            return None;
        }
    };
    reading.add(CodeLayer::Syntax, Vec::new());
    let issues = structure::structure(&written);
    let is_strategy = issues.is_empty();
    reading.add(CodeLayer::Structure, issues);
    let formulas = formulas::formulas(&written);
    let refused: Vec<Vec<Loc>> = formulas.iter().filter(|i| is_error(i)).map(|i| i.loc.clone()).collect();
    reading.add(CodeLayer::Formulas, formulas);
    if !is_strategy {
        return None;
    }
    match rules::rules(&written, &refused) {
        Ok(strategy) => {
            reading.add(CodeLayer::Rules, Vec::new());
            refused.is_empty().then_some((written, strategy))
        }
        Err((issues, complete)) => {
            // no rule across the fields ran, and no field but the formulas' failed: nothing is known of the rules
            if complete || !issues.is_empty() {
                reading.add(CodeLayer::Rules, issues);
            }
            None
        }
    }
}

pub fn is_error(issue: &CodeIssue) -> bool {
    issue.level == IssueLevel::Error
}

/// Errors first, then warnings; each in the text's order, those without a position last.
pub fn sort(issues: &mut [CodeIssue]) {
    issues.sort_by_key(|issue| {
        let at = issue.position.as_ref();
        (!is_error(issue), at.is_none(), at.map(|p| (p.line, p.col)))
    });
}

/// An issue in the code's own sentence over params; where it is and how to fix it are for the caller to add.
pub fn issue<const N: usize>(
    level: IssueLevel,
    layer: CodeIssueLayer,
    code: &str,
    given: [(&str, Param); N],
) -> CodeIssue {
    let params = params(given);
    said(level, layer, code, code_issue_text(code, &params), params)
}

/// An issue in a sentence of its own.
fn said(level: IssueLevel, layer: CodeIssueLayer, code: &str, text: String, params: Params) -> CodeIssue {
    CodeIssue {
        level,
        layer,
        code: code.to_string(),
        text,
        fix: None,
        replacement: None,
        loc: Vec::new(),
        path: Vec::new(),
        position: None,
        formula_position: None,
        params,
    }
}

fn params<const N: usize>(given: [(&str, Param); N]) -> Params {
    given
        .into_iter()
        .map(|(name, value)| (name.to_string(), Some(value)))
        .collect()
}

/// The general sentence of an error code (labels.error_codes), else its English message.
fn general_text(code: &str, message: &str) -> String {
    let found = ERROR_CODES.iter().find(|(known, ..)| *known == code);
    found.map_or(message, |(_, _, text)| *text).to_string()
}
