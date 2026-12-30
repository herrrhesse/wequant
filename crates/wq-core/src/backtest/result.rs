//! A played backtest as what its record keeps: the tables and the metrics.

use std::collections::HashMap;

use crate::analytics::{BadRecords, Metrics, Records, compute_metrics};
use crate::backtest::engine::{Inputs, Outcome};
use crate::record::{Decision, Frames, Judged, Name, Sell, Step};
use crate::strategy::form::Int;
use crate::strategy::{Choice, Section, Strategy, decided, funnel, picks};

/// A finished backtest. The uses of anomalous data are not among its frames: they take the panel's whole history.
#[derive(Clone, Debug)]
pub struct Finished {
    pub frames: Frames,
    pub metrics: Metrics,
}

/// The tables and metrics of a backtest that was played; codes are the market's stocks, choices what the outcome had of
/// them, benchmark its close on each day of the market, NaN where it has none.
pub fn finish(
    inputs: &Inputs<'_>,
    codes: &[String],
    choices: &[Choice],
    outcome: Outcome,
    benchmark: Option<Vec<f64>>,
) -> Result<Finished, BadRecords> {
    let (strategy, section) = (&inputs.backtest.strategy, inputs.section);
    let mut names = Names::default();
    let (verdicts, decisions) = decisions(strategy, section, choices, &mut names);
    let frames = Frames {
        dates: inputs.market.dates.to_vec(),
        codes: codes.to_vec(),
        picks: picks(section, choices),
        funnel: steps(strategy, section, choices, &mut names),
        verdicts,
        decisions,
        ledger: outcome.ledger,
        benchmark,
        anomalies: Vec::new(),
        exits: outcome.exits,
        market: outcome.market,
    };
    let records = Records {
        dates: &frames.dates,
        ledger: &frames.ledger,
        benchmark: frames.benchmark.as_deref(),
    };
    let metrics = compute_metrics(&records, &inputs.backtest.metrics)?;
    Ok(Finished { frames, metrics })
}

fn steps(strategy: &Strategy, section: &Section, choices: &[Choice], names: &mut Names) -> Vec<Step> {
    let rows = funnel(strategy, section, choices).into_iter();
    let steps = rows.map(|row| Step {
        row: row.row,
        step: names.of(row.step),
        passed: count(row.passed),
        left: row.left.map(count),
    });
    steps.collect()
}

/// What each decision day made of the stocks held, chosen or standing by, and what each was judged by.
fn decisions(
    strategy: &Strategy,
    section: &Section,
    choices: &[Choice],
    names: &mut Names,
) -> (Vec<Judged>, Vec<Decision>) {
    let found = decided(strategy, section, choices);
    let limit = |limit: &Int| count(limit.count());
    let rows = found.cells.iter().enumerate();
    let decisions = rows.map(|(k, &(row, col))| Decision {
        row,
        col,
        scored: found.scored[k],
        rank: found.rank[k],
        held: found.held[k],
        action: names.of(found.action[k]),
        sell: found.sell[k].as_ref().map(|sell| Sell {
            kind: names.of(sell.kind),
            step: sell.step.map(|step| names.of(step)),
            rank: sell.rank,
            limit: sell.limit.map(limit),
        }),
    });
    let decisions = decisions.collect();
    let judged = found.verdicts.into_iter().map(|(name, verdicts)| Judged {
        name: names.of(name),
        verdicts,
    });
    (judged.collect(), decisions)
}

/// As a record counts; what is beyond is as good as no limit.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(i32::MAX as u32).min(i32::MAX as u32)
}

/// Each name once, however many rows share it.
#[derive(Default)]
struct Names(HashMap<String, Name>);

impl Names {
    fn of(&mut self, name: &str) -> Name {
        if let Some(found) = self.0.get(name) {
            return found.clone();
        }
        let made: Name = name.into();
        self.0.insert(name.into(), made.clone());
        made
    }
}
