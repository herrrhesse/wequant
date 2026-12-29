//! explain (wequant/service/explain.py): why a stock was picked or not on a day, read from the screen's own decision.

use wq_core::panel::PanelError;
use wq_core::strategy::compile::{comparison, pool_items};
use wq_core::strategy::{SelectError, Step, rejects};

use super::anomalies::anomaly_use;
use super::data::{day_of, names_of, not_found, open};
use super::decision::{Asked, Decision, on_day, stock_period_values};
use super::homes::home;
use super::panel::finite;
use super::screen::{Factors, members, passed, role, scored};
use super::strategies::library;
use crate::Context;
use crate::error::usage;
use crate::models::{
    ErrorDetail, Explain, ExplainRequest, FactorScore, FormulaValue, PoolCheck, ScoreCheck, StepCheck, StepKind,
    StrategyRequest,
};
use crate::operations::Answer;
use crate::ops::anomalies::choice;
use crate::types::PoolCheckValue;

const NO_RUN: &str = "现在还不能按一次回测来解释；可以用这个策略和这一天直接解释为什么入选或没入选";

/// The stock's pool items, conditions and score on the day, and what the strategy made of it.
// TODO: with run, once the backtest engine is in: what the run decided and filled, and each sell rule's state.
pub fn explain(request: ExplainRequest, context: &Context) -> Answer<Explain> {
    if request.run.is_some() {
        let mut detail = ErrorDetail::new("not_ported", "a run is not explained yet", vec!["run".into()]);
        detail.hint = Some(NO_RUN.into());
        return Err(usage(vec![detail], true));
    }
    let (home, _) = home(context)?;
    let library = library(&home);
    let ExplainRequest { strategy, saved, .. } = request;
    let asked = Asked::of(
        &StrategyRequest { strategy, saved },
        &request.data.unwrap_or_default(),
        &library,
    )?;
    let store = open(&home, request.data_version)?;
    let code = request.code.0;
    let name = names_of(&home, &store, std::slice::from_ref(&code))?
        .swap_remove(&code)
        .flatten();
    let found = on_day(&home, &store, &asked, Some(request.date), |decision| {
        let Ok(col) = decision.panel.codes().binary_search(&code) else {
            return Ok(None);
        };
        let section = &decision.section;
        let pick = decision.picks().into_iter().find(|pick| pick.col == col);
        let turned = rejects(decision.strategy, section, 0);
        let missing = turned
            .iter()
            .find(|reject| reject.col == col)
            .and_then(|reject| reject.missing);
        let own = decision.uses.iter().filter(|used| used.col == col);
        let own = own.map(|used| anomaly_use(used, decision.axes()).expect("a use of this program's"));
        Ok(Some(Explain {
            data_version: store.id() as i64,
            data_version_name: store.doc().name.clone(),
            date: day_of(decision.day),
            next_day: decision.next_day(),
            code: code.clone(),
            name: name.clone(),
            strategy_hash: decision.strategy.hash(),
            run_id: None,
            pool: pool(decision, col)?,
            steps: steps(decision, col)?,
            score: section.scored[(0, col)].then(|| score(decision, col)),
            missing: missing.map(str::to_string),
            role: role(pick.as_ref()),
            weight: pick.as_ref().and_then(|pick| pick.weight),
            raw_weight: pick.as_ref().and_then(|pick| pick.raw_weight),
            held: None,
            action: None,
            sell_reason: None,
            execution: None,
            anomalies: own.collect(),
            warnings: decision.warnings(&asked)?,
            rules: None,
        }))
    })?;
    found.ok_or_else(|| {
        let message = format!("store version {} has no code {code}", store.id());
        not_found("unknown_code", message, vec!["code".into()])
    })
}

/// bar, universe, then each pool item: its verdict and the value it read.
fn pool(decision: &Decision, col: usize) -> Result<Vec<PoolCheck>, SelectError> {
    let (section, today) = (&decision.section, &decision.today);
    let mut checks = vec![
        PoolCheck {
            name: "bar".into(),
            passed: Some(section.traded[(0, col)]),
            value: finite(today.raw("close")?.get(0, col)).map(PoolCheckValue::Float),
            note: None,
        },
        PoolCheck {
            name: "universe".into(),
            passed: passed(section, "universe", col),
            value: None,
            note: None,
        },
    ];
    for (item, _) in pool_items(decision.strategy)? {
        let passed = passed(section, item, col);
        checks.push(PoolCheck {
            name: item.into(),
            passed,
            value: match item {
                "index" => passed.map(PoolCheckValue::Bool),
                "boards" => Some(PoolCheckValue::Str(today.boards()[col].into())),
                "exclude_st" => {
                    let known = today.st_known()?.get(0, col);
                    known.then_some(PoolCheckValue::Bool(today.st()?.get(0, col)))
                }
                "exclude_delisting" => decision.delisting_day(col)?.map(PoolCheckValue::Str),
                _ => Some(PoolCheckValue::Float(f64::from(today.list_days()?.get(0, col)))),
            },
            note: decision.pool_note(item, col)?,
        });
    }
    Ok(checks)
}

/// Each condition and group in the funnel's order: its verdict and what it read.
fn steps(decision: &Decision, col: usize) -> Result<Vec<StepCheck>, PanelError> {
    let stock = decision.panel.stocks(&[col])?;
    let section = &decision.section;
    let check = |step: Step| {
        let compared = step.expr.and_then(comparison);
        let value = section.values.iter().find(|(name, _)| name == step.name);
        let lines = decision.lines.get(step.name).filter(|_| step.expr.is_some());
        let formula_values = lines.into_iter().flatten().map(|line| FormulaValue {
            name: line.name.clone(),
            kind: line.kind,
            direct: line.direct,
            value: line.value(col),
        });
        Ok(StepCheck {
            name: step.name.into(),
            kind: if step.expr.is_some() {
                StepKind::Condition
            } else {
                StepKind::Group
            },
            chain: step.chain,
            passed: passed(section, step.name, col),
            value: value.and_then(|(_, values)| finite(values[(0, col)])),
            op: compared.as_ref().map(|found| choice(found.op).expect("a comparison")),
            threshold: compared.as_ref().map(|found| found.threshold),
            threshold_hi: compared.and_then(|found| found.threshold_hi),
            text: match step.expr {
                Some(expr) => expr.key(),
                None => format!("{} of {}", step.mode, step.members.join(", ")),
            },
            mode: step.expr.is_none().then(|| choice(step.mode).expect("all or any")),
            members: members(section, &step, col),
            periods: step
                .expr
                .map_or(Ok(Vec::new()), |expr| stock_period_values(expr, &stock))?,
            formula_values: formula_values.collect(),
        })
    };
    decision.strategy.steps().into_iter().map(check).collect()
}

/// A scored stock's score and rank, and each factor's part of it.
fn score(decision: &Decision, col: usize) -> ScoreCheck {
    let factors = Factors::of(decision).cells(col);
    let ranking = decision.strategy.ranking();
    ScoreCheck {
        scored_count: scored(&decision.section),
        score: decision.section.score[(0, col)],
        rank: i64::from(decision.section.rank[(0, col)]),
        factors: factors
            .into_iter()
            .zip(ranking)
            .map(|(cell, factor)| FactorScore {
                name: cell.name,
                value: cell.value,
                pct: cell.pct,
                adjusted_pct: cell.adjusted_pct,
                weight_share: cell.weight_share,
                contribution: cell.contribution,
                prefer: choice(factor.prefer).expect("high or low"),
                weight: factor.weight,
            })
            .collect(),
    }
}
