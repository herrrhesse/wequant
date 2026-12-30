//! The engine every backtest runs on: decide at each decision day's close, trade the next day by the batch protocol,
//! hold between; with sell rules (S4.2), sell what one has marked at a close all the next day, tried again day by day
//! until it is sold. Nothing here evaluates an expression or reads data: the strategy's section and formulas come ready.

use std::fmt;

use wq_kernels::ndarray::Array2;

use crate::account::{Account, AccountError, Ledger, Market, Target, trade_target};
use crate::backtest::Backtest;
use crate::backtest::book::{Book, Check, Held};
use crate::record::{Exit, MarketDay};
use crate::strategy::{Choice, MarketCondition, NO_BUYS, SELL_ALL, Section, Strategy, Verdict};

/// Run days between two reports of a run's progress.
const PROGRESS_DAYS: usize = 20;

/// What a backtest runs on.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub backtest: &'a Backtest,
    /// Of the run's days alone: the base day, on which there is only the cash, then every run day.
    pub market: &'a Market<'a>,
    /// Its rows are the market's: the base day and the later decision days, the last day being none.
    pub section: &'a Section,
    /// The enabled sell and keep formulas on every day × stock: 1 true, 0 false, -1 no value.
    pub sell: Option<&'a Array2<i8>>,
    pub keep: Option<&'a Array2<i8>>,
    /// What the market condition says at each close; None for a strategy without one.
    pub verdicts: Option<&'a [Verdict]>,
}

/// How far a run is: the run days closed of all, the last one closed and the equity at its close.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub day: i32,
    pub equity: f64,
}

/// Why a run has no outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// A report was answered with false.
    Cancelled,
    Account(AccountError),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Cancelled => f.write_str("run cancelled"),
            RunError::Account(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RunError {}

impl From<AccountError> for RunError {
    fn from(error: AccountError) -> RunError {
        RunError::Account(error)
    }
}

/// A backtest played to its last day's close.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub ledger: Ledger,
    /// One for each row of the section.
    pub choices: Vec<Choice>,
    /// The marks standing at each close, by day, then column; None for a strategy that marks nothing.
    pub exits: Option<Vec<Exit>>,
    /// What the market condition said at each close; None for a strategy without one.
    pub market: Option<Vec<MarketDay>>,
    /// The holdings at the last close.
    pub book: Book,
}

impl Outcome {
    /// What the strategy would choose after the last close, given what is held then; row i of the section is that day.
    pub fn choose(&self, strategy: &Strategy, section: &Section, i: usize) -> Choice {
        let choice = self.book.choose(strategy, section, i);
        let last = self.market.as_ref().and_then(|days| days.last());
        match last.is_none_or(|day| day.holds == Some(true)) {
            true => choice,
            false => choice.without_buys(),
        }
    }

    /// The holdings at the last close, by column.
    pub fn holdings(&self) -> Vec<Held> {
        let last = self.ledger.daily.last().map(|day| day.row);
        let positions = self.ledger.positions.iter().filter(|held| Some(held.row) == last);
        positions
            .filter_map(|held| self.book.held(held.col, held.shares, held.value))
            .collect()
    }

    /// Each set sell rule's state on the holding of col at the last close; none for a stock not held.
    pub fn checks(&self, strategy: &Strategy, col: usize) -> Vec<Check> {
        self.book.checks(strategy, col)
    }
}

/// Play the backtest. report hears how far it is at the start, every PROGRESS_DAYS run days and at the end; false stops
/// the run.
pub fn run(inputs: &Inputs<'_>, report: &mut dyn FnMut(Progress) -> bool) -> Result<Outcome, RunError> {
    let &Inputs {
        backtest,
        market,
        section,
        sell,
        keep,
        verdicts,
    } = inputs;
    let (strategy, total) = (&backtest.strategy, market.dates.len() - 1);
    let mut account = Account::new(market, backtest.cash, 0, &backtest.execution)?;
    let mut book = Book::new(market.stocks());
    let (mut choices, mut exits) = (Vec::with_capacity(section.rows.len()), Vec::new());
    let mut told = |done: usize, equity: f64| {
        let progress = Progress {
            done,
            total,
            day: market.dates[done],
            equity,
        };
        if report(progress) {
            Ok(())
        } else {
            Err(RunError::Cancelled)
        }
    };
    let says = |t: usize| verdicts.map(|verdicts| verdicts[t]);
    let sells_all = strategy.market().is_some_and(MarketCondition::sells);
    let mut days = Vec::new();
    days.extend(says(0).map(|verdict| market_day(0, verdict, section.rows.first() == Some(&0), sells_all, &book)));
    told(0, account.equity())?;
    for t in 1..=total {
        // decided at the close before, so of what is held then, though the open may clear some of it
        let mut target = None;
        if section.rows.get(choices.len()) == Some(&(t - 1)) {
            let i = choices.len();
            let mut choice = book.choose(strategy, section, i);
            if says(t - 1).is_some_and(|verdict| verdict != Verdict::Met) {
                choice = choice.without_buys();
            }
            target = Some(of_choice(section, i, &choice));
            choices.push(choice);
        }
        account.begin(t)?;
        let cleared = book.opened(t, account.sellable());
        if let Some(target) = &mut target {
            cleared.iter().for_each(|&col| target.weights[col] = f64::NAN);
        }
        for col in book.marked() {
            target.get_or_insert_with(|| nothing(market.stocks())).weights[col] = 0.0;
        }
        if let Some(target) = target {
            let at_open = account.sellable().to_vec();
            let calls = trade_target(&mut account, &target, strategy.band)?;
            book.traded(t, &at_open, &calls.concat(), market);
        }
        let equity = account.end()?;
        let formulas = [sell, keep].map(|grid| grid.map(|grid| grid.row(t)));
        let leave = sells_all && says(t) == Some(Verdict::NotMet);
        exits.extend(book.closed(t, market, &strategy.sell, formulas, leave));
        let decides = section.rows.get(choices.len()) == Some(&t);
        days.extend(says(t).map(|verdict| market_day(t, verdict, decides, sells_all, &book)));
        if t % PROGRESS_DAYS == 0 || t == total {
            told(t, equity)?;
        }
    }
    Ok(Outcome {
        ledger: account.into_ledger()?,
        choices,
        exits: strategy.marks().then_some(exits),
        market: verdicts.map(|_| days),
        book,
    })
}

/// A decision's choice as the next day's target: its weights, 0 for every other held stock with a bar, the backups by
/// rank. A held stock without a bar on the decision day waits for a later decision.
fn of_choice(section: &Section, i: usize, choice: &Choice) -> Target {
    let mut weights = choice.weight.iter();
    let traded = section.traded.row(i);
    let weight = |col: usize| match (choice.target[col], choice.held[col] && traded[col]) {
        (true, _) => *weights.next().expect("a weight for each target"),
        (false, true) => 0.0,
        (false, false) => f64::NAN,
    };
    Target {
        weights: (0..choice.target.len()).map(weight).collect(),
        priority: section.score.row(i).to_vec(),
        backups: section
            .ranked(i)
            .into_iter()
            .filter(|&col| choice.backup[col])
            .collect(),
        sells_only: choice.sells_only,
    }
}

/// What the market condition said at the close of row, whose marks the book has: what came of it is what was done, so
/// a strategy that sells all does nothing with nothing to sell.
fn market_day(row: usize, verdict: Verdict, decides: bool, sells_all: bool, book: &Book) -> MarketDay {
    let action = match verdict {
        Verdict::Met => None,
        Verdict::NotMet if sells_all && book.leaves() => Some(SELL_ALL),
        _ => decides.then_some(NO_BUYS),
    };
    MarketDay {
        row,
        holds: verdict.holds(),
        reason: verdict.unknown().map(|why| why.name().into()),
        looked: sells_all || decides,
        action: action.map(Into::into),
    }
}

/// The target that leaves every stock alone.
fn nothing(stocks: usize) -> Target {
    Target {
        weights: vec![f64::NAN; stocks],
        priority: vec![f64::NAN; stocks],
        backups: Vec::new(),
        sells_only: false,
    }
}
