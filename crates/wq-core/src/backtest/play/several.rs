//! Several backtests that differ only in numbers of their strategies and costs, on one reading of the data: what they
//! have in common is computed once, and each comes to what it does alone.

use std::collections::HashMap;
use std::sync::Arc;

use rayon::prelude::*;

use super::{Asked, Formulas, Ground, NotPlayed, Playable};
use crate::account::Market;
use crate::analytics::{Metrics, PeriodView, Records, Span, compute_metrics, period_view};
use crate::backtest::Backtest;
use crate::backtest::engine::{self, Progress};
use crate::backtest::trades::{Tally, Trade, trades};
use crate::expr::{Ask, Cells, evaluate_market};
use crate::strategy::{Int, Section, SelectError, Sell, Strategy, Way};
use crate::warning::Warning;

/// Bytes for each stock on each decision day: of a Section, and of a run that is played by it (measured).
const SECTION: usize = 28;
const RUN: usize = 8;
/// Bytes that all of these at a time and the values they share may take together: 4 GB with what else is in memory.
const TOGETHER: usize = 9 << 28;

/// What a backtest came to, without what its record keeps.
#[derive(Clone, Debug)]
pub struct Brief {
    pub metrics: Metrics,
    /// Of the trades that have ended.
    pub trades: Tally,
    pub years: Vec<PeriodView>,
    pub warnings: Vec<Warning>,
}

/// Hears of the backtest at a place how far it is, from several threads; false stops them all.
pub type Report<'a> = &'a (dyn Fn(usize, Progress) -> bool + Sync);

/// Some backtests by their places, each with what it came to, or why it has no result.
type Played = Vec<(usize, Result<Brief, NotPlayed>)>;

/// Plays backtests on the ground of one that has its days, benchmark, anchor and data options in common with each: what
/// each came to, in their order, or why it has no result. Err for what keeps every one of them from having one.
pub fn several(
    ground: &Ground,
    backtests: &[Backtest],
    way: Way,
    report: Report,
) -> Result<Vec<Result<Brief, NotPlayed>>, NotPlayed> {
    let days = ground.rows();
    let asked = backtests.iter().map(|one| Asked::of(&one.strategy, ground));
    let asked = asked.collect::<Result<Vec<Asked>, _>>()?;
    let asks: Vec<Vec<Ask>> = asked.iter().map(|asked| asked.asks(&days)).collect();
    let mut found = evaluate_market(&asks.concat(), &ground.panel, way.cache, way.go_on)?.into_iter();
    let found: Vec<Vec<Arc<Cells>>> = (asks.iter())
        .map(|asks| found.by_ref().take(asks.len()).collect())
        .collect();
    let market = Market::of(&ground.days)?;
    let sets = Sets {
        backtests,
        ground,
        market: &market,
        asked: &asked,
        found: &found,
        room: TOGETHER.saturating_sub(shared(&found)),
        report,
    };
    let mut played = Played::new();
    for some in sets.together(alike(backtests)) {
        let some = some.par_iter().map(|alike| sets.play(alike));
        played.extend(some.collect::<Result<Vec<Played>, _>>()?.into_iter().flatten());
    }
    played.sort_by_key(|(at, _)| *at);
    Ok(played.into_iter().map(|(_, brief)| brief).collect())
}

/// The places of the backtests, those together whose strategies rank the stocks alike.
fn alike(backtests: &[Backtest]) -> Vec<Vec<usize>> {
    let mut alike: Vec<(Strategy, Vec<usize>)> = Vec::new();
    for (at, one) in backtests.iter().enumerate() {
        let ranking = ranking_alone(&one.strategy);
        match alike.iter_mut().find(|(known, _)| *known == ranking) {
            Some((_, places)) => places.push(at),
            None => alike.push((ranking, vec![at])),
        }
    }
    alike.into_iter().map(|(_, places)| places).collect()
}

/// strategy without what only says how many of the ranked stocks are held, how they are sized and when they are sold:
/// those that are equal have one Section.
fn ranking_alone(strategy: &Strategy) -> Strategy {
    Strategy {
        top_n: None,
        backups: Int::Small(0),
        band: None,
        hold_rank: None,
        max_weight: None,
        sell: Sell::default(),
        market: None,
        ..strategy.clone()
    }
}

/// Bytes of the values, each counted once.
fn shared(found: &[Vec<Arc<Cells>>]) -> usize {
    let cells: HashMap<_, _> = (found.iter().flatten())
        .map(|cells| (Arc::as_ptr(cells), cells.nbytes()))
        .collect();
    cells.values().sum()
}

/// The backtests with what was evaluated for each.
struct Sets<'r> {
    backtests: &'r [Backtest],
    ground: &'r Ground<'r>,
    market: &'r Market<'r>,
    asked: &'r [Asked<'r>],
    found: &'r [Vec<Arc<Cells>>],
    /// Bytes for the Sections and runs at a time.
    room: usize,
    report: Report<'r>,
}

impl Sets<'_> {
    /// How many of those at some places are played at a time.
    fn runs(&self, places: &[usize]) -> usize {
        let cells = self.cells(places);
        (self.room.saturating_sub(SECTION * cells) / (RUN * cells).max(1)).max(1)
    }

    /// The decisions about a stock of those at some places, whose decision days are the same.
    fn cells(&self, places: &[usize]) -> usize {
        self.asked[places[0]].decisions.len() * self.market.stocks()
    }

    /// alike, in as many parts as leave each part's Sections and runs room in memory at the same time.
    fn together(&self, alike: Vec<Vec<usize>>) -> Vec<Vec<Vec<usize>>> {
        let mut parts: Vec<Vec<Vec<usize>>> = Vec::new();
        let mut left = 0;
        for places in alike {
            let takes = self.cells(&places) * (SECTION + RUN * places.len());
            if parts.is_empty() || takes > left {
                parts.push(Vec::new());
                left = self.room;
            }
            left = left.saturating_sub(takes);
            parts.last_mut().expect("just made").push(places);
        }
        parts
    }

    /// Plays those at some places, which have one Section.
    fn play(&self, places: &[usize]) -> Result<Played, NotPlayed> {
        let first = places[0];
        let mut found = self.found[first].iter().cloned();
        let (asked, ground) = (&self.asked[first], self.ground);
        let section = match asked.plan.ranked(&ground.panel, &asked.decisions, &mut found) {
            Ok((section, _)) => section.from_row(ground.base),
            Err(SelectError::Spec(error)) => {
                let refused = |&at: &usize| (at, Err(SelectError::Spec(error.clone()).into()));
                return Ok(places.iter().map(refused).collect());
            }
            Err(error) => return Err(error.into()),
        };
        let play = |&at: &usize| match self.brief(at, &section) {
            Err(NotPlayed::Cancelled) => Err(NotPlayed::Cancelled),
            brief => Ok((at, brief)),
        };
        let mut played = Played::new();
        for some in places.chunks(self.runs(places)) {
            played.extend(some.par_iter().map(play).collect::<Result<Played, _>>()?);
        }
        Ok(played)
    }

    fn brief(&self, at: usize, section: &Section) -> Result<Brief, NotPlayed> {
        let (backtest, market) = (&self.backtests[at], self.market);
        let playable = Playable {
            backtest,
            ground: self.ground,
            market,
            section,
            formulas: &self.formulas(at),
            verdicts: &self.asked[at].verdicts,
        };
        let outcome = engine::run(&playable.inputs(), &mut |progress| (self.report)(at, progress))?;
        let records = Records {
            dates: market.dates,
            ledger: &outcome.ledger,
            benchmark: self.ground.benchmark.as_deref(),
        };
        let trades = trades(&outcome.ledger).expect("the engine sells only what is held");
        let ended: Vec<&Trade> = trades.iter().filter(|trade| trade.sale.is_some()).collect();
        Ok(Brief {
            metrics: compute_metrics(&records, &backtest.metrics)?,
            trades: Tally::of(&ended),
            years: period_view(&records, Span::Year)?,
            warnings: playable.warnings(&outcome, &playable.uses(&outcome)?)?,
        })
    }

    /// The values of its formulas, the last of its asks.
    fn formulas(&self, at: usize) -> Formulas {
        let (asked, found) = (&self.asked[at], &self.found[at]);
        let set = asked.formulas.iter().flatten().count();
        asked.formulas(&mut found[found.len() - set..].iter().cloned())
    }
}
