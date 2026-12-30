//! screen (wequant/service/screen.py): who a strategy picks on one day, how many stocks each step leaves, and which
//! step turned each other stock away.

use std::collections::HashMap;

use indexmap::IndexMap;
use wq_core::panel::PanelError;
use wq_core::strategy::compile::{comparison, pool_items};
use wq_core::strategy::{
    FunnelRow, Percentiles, Pick, Reject as TurnedAway, Section, SelectError, Step, Strategy, funnel, percentiles,
    rejects, weight_shares,
};

use super::anomalies::{choice, data_anomaly};
use super::data::{day_of, names_of, open};
use super::decision::{Asked, Decision, Line, on_day, period_values, verdict, way, without_holdings};
use super::homes::home;
use super::panel::finite;
use super::strategies::library;
use crate::Context;
use crate::models::{
    FactorCell, FormulaLine, FunnelKind, FunnelStep, MemberResult, PeriodValue, Reject, Role, ScreenRequest,
    ScreenResult, ScreenRow, StrategyRequest,
};
use crate::operations::Answer;
use crate::types::FalseOnly;

/// Each code's stock name of today.
pub type Names = IndexMap<String, Option<String>>;

/// One day's funnel, scored stocks and rejects: every listed stock appears once. With simulate the strategy chooses
/// with the holdings of its backtest played to the day, else with none.
pub fn screen(request: ScreenRequest, context: &Context) -> Answer<ScreenResult> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let ScreenRequest { strategy, saved, .. } = request;
    let mut asked = Asked::of(&StrategyRequest { strategy, saved }, &request.data, &library)?;
    asked.simulate = request.simulate;
    let store = open(&home, request.data_version)?;
    let names = names_of(&home, &store, store.codes())?;
    let hash = asked.strategy.hash();
    let saved_as = library.saved_as(&hash);
    let go_on = |_: f64| context.is_wanted();
    on_day(&home, &store, &asked, request.date, way(&go_on), |decision| {
        let (strategy, section) = (&asked.strategy, &decision.section);
        let turned = rejects(strategy, section, 0);
        let mut warnings = decision.warnings(&asked)?;
        warnings.extend(without_holdings(strategy).filter(|_| decision.held.is_none()));
        let choices = std::slice::from_ref(&decision.choice);
        let anomalies = data_anomaly(&decision.uses, asked.data.excluded(), decision.axes(), usize::MAX);
        Ok(ScreenResult {
            data_version: store.id() as i64,
            data_version_name: store.doc().name.clone(),
            date: day_of(decision.day),
            next_day: decision.next_day(),
            strategy_hash: hash.clone(),
            saved_as: saved_as.clone(),
            scored_count: scored(section),
            cap_cash: decision.choice.cash,
            funnel: funnel_steps(strategy, &funnel(strategy, section, choices))?,
            rows: rows(decision, &names),
            formula_lines: lines_of(decision, &turned),
            rejects: reject_rows(decision, turned, &names)?,
            anomalies: anomalies.expect("the uses of a screen are this program's"),
            warnings,
            holdings: decision.held.map(|held| held.told(strategy, &names, &decision.choice)),
            periods: periods_of(decision),
            market: decision.market(),
        })
    })
}

pub fn scored(section: &Section) -> i64 {
    section.scored.iter().filter(|&&scored| scored).count() as i64
}

/// The funnel's steps with their kinds, and a group's conditions.
fn funnel_steps(strategy: &Strategy, funnel: &[FunnelRow]) -> Result<Vec<FunnelStep>, SelectError> {
    let steps: HashMap<&str, Step> = strategy.steps().into_iter().map(|step| (step.name, step)).collect();
    let items: Vec<&str> = pool_items(strategy)?.into_iter().map(|(name, _)| name).collect();
    let step = |row: &FunnelRow| {
        let own = steps.get(row.step);
        let group = own.filter(|step| step.expr.is_none());
        FunnelStep {
            step: row.step.into(),
            kind: match own {
                _ if items.contains(&row.step) => FunnelKind::Pool,
                None => choice(row.step).expect("a level of the funnel"),
                Some(step) if step.expr.is_some() => FunnelKind::Condition,
                Some(_) => FunnelKind::Group,
            },
            chain: own.map_or(!["targets", "backups"].contains(&row.step), |step| step.chain),
            passed: row.passed as i64,
            left: row.left.map(|left| left as i64),
            mode: group.map(|group| choice(group.mode).expect("all or any")),
            members: group.map(|group| group.members.iter().map(ToString::to_string).collect()),
        }
    };
    Ok(funnel.iter().map(step).collect())
}

/// The scored stocks by rank.
fn rows(decision: &Decision, names: &Names) -> Vec<ScreenRow> {
    let (section, codes) = (&decision.section, decision.panel.codes());
    let picks: HashMap<usize, Pick> = decision.picks().into_iter().map(|pick| (pick.col, pick)).collect();
    let factors = Factors::of(decision);
    let row = |col: usize| {
        let pick = picks.get(&col);
        ScreenRow {
            code: codes[col].clone(),
            name: names.get(&codes[col]).cloned().flatten(),
            rank: i64::from(section.rank[(0, col)]),
            score: section.score[(0, col)],
            role: role(pick),
            weight: pick.and_then(|pick| pick.weight),
            raw_weight: pick.and_then(|pick| pick.raw_weight),
            capped: decision.choice.capped[col],
            factors: factors.cells(col),
            formula: section.formula.as_ref().map(|formula| formula[(0, col)]),
            values: section
                .values
                .iter()
                .map(|(name, values)| (name.clone(), finite(values[(0, col)])))
                .collect(),
        }
    };
    section.ranked(0).into_iter().map(row).collect()
}

pub fn role(pick: Option<&Pick>) -> Role {
    pick.map_or(Role::Nothing, |pick| choice(pick.role).expect("target or backup"))
}

/// The ranking factors on the day, with each one's part of the score.
pub struct Factors<'d> {
    section: &'d Section,
    shares: Vec<(String, f64)>,
    percentiles: Vec<Percentiles>,
}

impl<'d> Factors<'d> {
    pub fn of(decision: &'d Decision) -> Factors<'d> {
        Factors {
            section: &decision.section,
            shares: weight_shares(decision.strategy),
            percentiles: percentiles(decision.strategy, &decision.section),
        }
    }

    /// A scored stock's.
    pub fn cells(&self, col: usize) -> Vec<FactorCell> {
        let values = self.section.factors.iter().map(|(_, values)| values[(0, col)]);
        let each = self.shares.iter().zip(&self.percentiles).zip(values);
        let cell = |(((name, share), pct), value): ((&(String, f64), &Percentiles), f64)| {
            let adjusted_pct = pct.ranked[(0, col)];
            FactorCell {
                name: name.clone(),
                value,
                pct: pct.value[(0, col)],
                adjusted_pct,
                weight_share: *share,
                contribution: share * adjusted_pct,
            }
        };
        each.map(cell).collect()
    }
}

/// The lines each reject of a formula condition is given values of, by condition.
fn lines_of(decision: &Decision, turned: &[TurnedAway]) -> IndexMap<String, Vec<FormulaLine>> {
    let header = |line: &Line| FormulaLine {
        name: line.name.clone(),
        kind: line.kind,
        direct: line.direct,
    };
    let steps = decision.strategy.steps();
    let group = |name: &String| steps.iter().find(|step| step.members.contains(&name.as_str()));
    let turned_away = |name: &String| {
        let by = group(name).map_or(name.as_str(), |group| group.name);
        turned.iter().any(|reject| reject.step == by)
    };
    let lines = decision.lines.iter().filter(|(name, _)| turned_away(name));
    lines
        .map(|(name, lines)| (name.clone(), lines.iter().map(header).collect()))
        .collect()
}

fn reject_rows(decision: &Decision, turned: Vec<TurnedAway>, names: &Names) -> Result<Vec<Reject>, PanelError> {
    let steps = by_name(decision.strategy);
    let row = |reject: TurnedAway| {
        let step = steps.get(reject.step).filter(|_| reject.kind != "pool");
        let compared = step.and_then(|step| comparison(step.expr?));
        let code = &decision.panel.codes()[reject.col];
        let lines = decision.lines.get(reject.step).filter(|_| reject.kind == "condition");
        Ok(Reject {
            code: code.clone(),
            name: names.get(code).cloned().flatten(),
            step: reject.step.into(),
            kind: choice(reject.kind).expect("a level of the funnel"),
            passed: reject.passed.map(|_| FalseOnly),
            value: reject.value,
            op: compared.as_ref().map(|found| choice(found.op).expect("a comparison")),
            threshold: compared.as_ref().map(|found| found.threshold),
            threshold_hi: compared.and_then(|found| found.threshold_hi),
            members: step.and_then(|step| {
                let mut found = members(&decision.section, step, &steps, reject.col)?;
                for member in &mut found {
                    let lines = decision.lines.get(&member.name).into_iter().flatten();
                    member.formula_values = lines.map(|line| line.value(reject.col)).collect();
                }
                Some(found)
            }),
            note: decision.pool_note(reject.step, reject.col)?,
            formula_values: lines.into_iter().flatten().map(|line| line.value(reject.col)).collect(),
            missing: reject.missing.map(str::to_string),
        })
    };
    turned.into_iter().map(row).collect()
}

/// The enabled filter steps, by name.
pub fn by_name(strategy: &Strategy) -> HashMap<&str, Step<'_>> {
    strategy.steps().into_iter().map(|step| (step.name, step)).collect()
}

/// How a stock did at each condition of a group, one of steps, and what it read there; None for a condition.
pub fn members(
    section: &Section,
    step: &Step<'_>,
    steps: &HashMap<&str, Step<'_>>,
    col: usize,
) -> Option<Vec<MemberResult>> {
    let member = |name: &&str| {
        let compared = steps[name].expr.and_then(comparison);
        MemberResult {
            name: name.to_string(),
            passed: passed(section, name, col),
            value: value(section, name, col),
            op: compared.as_ref().map(|found| choice(found.op).expect("a comparison")),
            threshold: compared.as_ref().map(|found| found.threshold),
            threshold_hi: compared.and_then(|found| found.threshold_hi),
            formula_values: Vec::new(),
        }
    };
    step.expr.is_none().then(|| step.members.iter().map(member).collect())
}

/// The expression side of a simple comparison for a stock; None for another condition or without a value.
pub fn value(section: &Section, step: &str, col: usize) -> Option<f64> {
    let (_, values) = section.values.iter().find(|(name, _)| name == step)?;
    finite(values[(0, col)])
}

/// A stock's verdict at a step; None without a value.
pub fn passed(section: &Section, step: &str, col: usize) -> Option<bool> {
    let found = section.steps.iter().find(|(name, _)| name == step);
    verdict(found.expect("a step of the strategy").1[(0, col)])
}

/// The week or month each condition, factor and formula read, those that read any.
fn periods_of(decision: &Decision) -> IndexMap<String, Vec<PeriodValue>> {
    let strategy = decision.strategy;
    let conditions = strategy
        .steps()
        .into_iter()
        .filter_map(|step| Some((step.name, step.expr?)));
    let factors = strategy
        .ranking()
        .into_iter()
        .map(|factor| (factor.name.as_str(), &factor.expr.expr));
    let formula = strategy.formula.iter().map(|formula| ("formula", &formula.expr));
    let read = conditions.chain(factors).chain(formula);
    let read = read.map(|(name, expr)| (name.to_string(), period_values(expr, &decision.panel)));
    read.filter(|(_, periods)| !periods.is_empty()).collect()
}
