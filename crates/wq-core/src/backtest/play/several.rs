//! Several backtests that differ only in numbers of their strategies and costs, on one reading of the data: what they
//! have in common is computed once, and each comes to what it does alone.

use std::collections::HashMap;
use std::sync::Arc;

use rayon::prelude::*;

use super::{Asked, Ground, NotPlayed, Playable};
use crate::account::Market;
use crate::analytics::{Metrics, PeriodView, Records, Span, compute_metrics, period_view};
use crate::backtest::Backtest;
use crate::backtest::engine::{self, Progress};
use crate::backtest::trades::{Tally, Trade, trades};
use crate::expr::{Ask, Cells, evaluate_market, needs};
use crate::panel::Panel;
use crate::strategy::{Int, Section, SelectError, Sell, Strategy, Way};
use crate::warning::Warning;

/// Bytes for each stock on each decision day: of a Section, and of a run that is played by it (measured).
const SECTION: usize = 28;
const RUN: usize = 8;
/// Bytes that all of these at a time and the values they share may take together: about 2 GB with what else is in memory,
/// as many computers have 8 GB for everything.
const TOGETHER: usize = 5 << 28;
/// The most of them for what is evaluated at a time, so that several can be played by it at once.
const VALUES: usize = TOGETHER / 4 * 3;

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
/// What was evaluated for some backtests, by their places.
type Values = HashMap<usize, Vec<Arc<Cells>>>;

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
    let market = Market::of(&ground.days)?;
    let mut played = Played::new();
    for alike in evaluated_together(alike(backtests), &asks, &ground.panel) {
        let places: Vec<usize> = alike.iter().flatten().copied().collect();
        let part = |done: f64| (played.len() as f64 + done * places.len() as f64) / backtests.len() as f64;
        let go_on = |done: f64| (way.go_on)(part(done));
        let these: Vec<Ask> = places.iter().flat_map(|&at| asks[at].iter().copied()).collect();
        let mut values = evaluate_market(&these, &ground.panel, way.cache, &go_on)?.into_iter();
        let of = |&at: &usize| (at, values.by_ref().take(asks[at].len()).collect());
        let mut found: Values = places.iter().map(of).collect();
        let sets = Sets {
            backtests,
            ground,
            market: &market,
            asked: &asked,
            is_alone: alike.len() == 1,
            room: TOGETHER.saturating_sub(shared(&found)),
            report,
        };
        for some in sets.together(alike) {
            let mut of = |&at: &usize| found.remove_entry(&at).expect("evaluated");
            let some: Vec<(Vec<usize>, Values)> = (some.into_iter())
                .map(|alike| (alike.clone(), alike.iter().map(&mut of).collect()))
                .collect();
            let some = some.into_par_iter().map(|(alike, found)| sets.play(&alike, found));
            played.extend(some.collect::<Result<Vec<Played>, _>>()?.into_iter().flatten());
        }
    }
    played.sort_by_key(|(at, _)| *at);
    Ok(played.into_iter().map(|(_, brief)| brief).collect())
}

/// Groups of backtests in parts, evaluated and played one after another: what each takes leaves room in memory. What
/// several backtests of a part ask for counts once.
fn evaluated_together(alike: Vec<Vec<usize>>, asks: &[Vec<Ask>], panel: &Panel) -> Vec<Vec<Vec<usize>>> {
    let (days, stocks) = (panel.dates().len(), panel.codes().len());
    let mut parts: Vec<Vec<Vec<usize>>> = Vec::new();
    let mut held = HashMap::new();
    for places in alike {
        let own = places.iter().flat_map(|&at| &asks[at]);
        let own: HashMap<_, _> = own.flat_map(|ask| needs(ask, days, stocks)).collect();
        held.extend(own.clone());
        if parts.is_empty() || held.values().sum::<usize>() > VALUES {
            parts.push(Vec::new());
            held = own;
        }
        parts.last_mut().expect("just made").push(places);
    }
    parts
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
fn shared(found: &Values) -> usize {
    let cells: HashMap<_, _> = (found.values().flatten())
        .map(|cells| (Arc::as_ptr(cells), cells.nbytes()))
        .collect();
    cells.values().sum()
}

/// The backtests that are evaluated together.
struct Sets<'r> {
    backtests: &'r [Backtest],
    ground: &'r Ground<'r>,
    market: &'r Market<'r>,
    asked: &'r [Asked<'r>],
    /// All of them have one Section.
    is_alone: bool,
    /// Bytes for the Sections and runs at a time, beside what was evaluated.
    room: usize,
    report: Report<'r>,
}

impl Sets<'_> {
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

    /// Plays those at some places, which have one Section, by what was evaluated for them.
    fn play(&self, places: &[usize], mut found: Values) -> Result<Played, NotPlayed> {
        let first = places[0];
        let mut signals = found[&first].iter().cloned();
        let (asked, ground) = (&self.asked[first], self.ground);
        let section = match asked.plan.ranked(&ground.panel, &asked.decisions, &mut signals) {
            Ok((section, _)) => section.from_row(ground.base),
            Err(SelectError::Spec(error)) => {
                let refused = |&at: &usize| (at, Err(SelectError::Spec(error.clone()).into()));
                return Ok(places.iter().map(refused).collect());
            }
            Err(error) => return Err(error.into()),
        };
        drop(signals);
        let before = shared(&found);
        for (&at, values) in &mut found {
            let formulas = self.asked[at].formulas.iter().flatten().count();
            values.drain(..values.len() - formulas); // the Section has what is read of the others
        }
        let freed = if self.is_alone { before - shared(&found) } else { 0 };
        let cells = self.cells(places);
        let runs = (self.room + freed).saturating_sub(SECTION * cells) / (RUN * cells).max(1);
        let play = |&at: &usize| match self.brief(at, &section, &found[&at]) {
            Err(NotPlayed::Cancelled) => Err(NotPlayed::Cancelled),
            brief => Ok((at, brief)),
        };
        let mut played = Played::new();
        for some in places.chunks(runs.max(1)) {
            played.extend(some.par_iter().map(play).collect::<Result<Played, _>>()?);
        }
        Ok(played)
    }

    /// formulas: the values of its own.
    fn brief(&self, at: usize, section: &Section, formulas: &[Arc<Cells>]) -> Result<Brief, NotPlayed> {
        let (backtest, market) = (&self.backtests[at], self.market);
        let playable = Playable {
            backtest,
            ground: self.ground,
            market,
            section,
            formulas: &self.asked[at].formulas(&mut formulas.iter().cloned()),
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
}
