//! runs trades: what each stock a run bought and sold made or lost, computed from the record when it is asked for.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use wq_core::account::Order;
use wq_core::backtest::causes::Causes;
use wq_core::backtest::trades::{Tally, Trade, trades};

use super::opened::Opened;
use super::orders::{Decided, Names, told};
use super::{located, names, opened, page};
use crate::Context;
use crate::models::{HeldTrades, TradeExit, TradeRow, TradeSort, TradeStats, TradesOfExit, TradesPage, TradesRequest};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::runs::NotRead;

/// A run's trades, those that have ended first, each with what ended it.
pub struct Traded(Vec<(Trade, Option<TradeExit>)>);

impl Traded {
    pub fn of(run: &Opened) -> Result<Traded, NotRead> {
        let found = trades(&run.ledger).map_err(|why| run.damaged(why))?;
        let sales: Vec<&Order> = found.iter().filter_map(|trade| sale(run, trade)).collect();
        let decided = Decided::before(run, &sales, None)?;
        let causes = decided.causes(run, &sales);
        let exits = found.iter().map(|trade| exit(run, trade, &causes));
        let exits = exits.collect::<Result<Vec<_>, _>>()?;
        Ok(Traded(found.into_iter().zip(exits).collect()))
    }

    pub fn all(&self) -> impl Iterator<Item = &Trade> {
        self.0.iter().map(|(trade, _)| trade)
    }

    /// Those asked for, sorted.
    fn asked(&self, run: &Opened, request: &TradesRequest) -> Vec<&Trade> {
        let code = request.code.as_deref().filter(|code| !code.is_empty());
        let asked = self.0.iter().filter(|(trade, exit)| {
            trade.sale.is_none() == request.held
                && code.is_none_or(|code| run.codes[trade.col] == code)
                && (request.held || request.exit.is_none() || *exit == request.exit)
        });
        let mut asked: Vec<&Trade> = asked.map(|(trade, _)| trade).collect();
        asked.sort_by(|a, b| match request.descending {
            true => compare(request.sort, b, a),
            false => compare(request.sort, a, b),
        });
        asked
    }

    fn closed(&self) -> TradeStats {
        let closed: Vec<&Trade> = self.all().filter(|trade| trade.sale.is_some()).collect();
        stats(&Tally::of(&closed))
    }

    fn by_exit(&self) -> Vec<TradesOfExit> {
        let mut exits: BTreeMap<TradeExit, Vec<&Trade>> = BTreeMap::new();
        for (trade, exit) in &self.0 {
            if let Some(exit) = exit {
                exits.entry(*exit).or_default().push(trade);
            }
        }
        let of = |(exit, trades): (TradeExit, Vec<&Trade>)| TradesOfExit {
            exit,
            stats: stats(&Tally::of(&trades)),
        };
        exits.into_iter().map(of).collect()
    }

    fn held(&self) -> HeldTrades {
        let held: Vec<&Trade> = self.all().filter(|trade| trade.sale.is_none()).collect();
        HeldTrades {
            count: held.len() as i64,
            profit: held.iter().map(|trade| trade.profit).sum(),
        }
    }
}

/// A run's trades, filtered, sorted and paged, and what all of them came to.
pub fn runs_trades(request: TradesRequest, context: &Context) -> Answer<TradesPage> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let run = opened(&home, &request.id)?;
    let traded = run.traded().map_err(refused)?;
    let asked = traded.asked(&run, &request);
    let window = page(&asked, request.offset, request.limit);
    let names = names(&home, window.iter().map(|trade| &run.codes[trade.col]));
    Ok(TradesPage {
        total: asked.len() as i64,
        offset: request.offset,
        limit: request.limit,
        rows: rows(&run, window, &names).map_err(refused)?,
        closed: traded.closed(),
        by_exit: traded.by_exit(),
        held: traded.held(),
    })
}

/// The rows of some trades, as the page and the CSV file have them.
pub fn rows(run: &Opened, trades: &[&Trade], names: &Names) -> Result<Vec<TradeRow>, NotRead> {
    let sales: Vec<&Order> = trades.iter().filter_map(|trade| sale(run, trade)).collect();
    let decided = Decided::before(run, &sales, None)?;
    let causes = decided.causes(run, &sales);
    trades.iter().map(|trade| row(run, trade, &causes, names)).collect()
}

fn row(run: &Opened, trade: &Trade, causes: &Causes<'_>, names: &Names) -> Result<TradeRow, NotRead> {
    let code = &run.codes[trade.col];
    let sale = sale(run, trade);
    let (cause, params) = match sale {
        Some(sale) => told(run, causes.why(sale)).map(|(cause, params)| (Some(cause), params))?,
        None => (None, Vec::new()),
    };
    let params = params.into_iter().map(|(name, value)| (name.to_string(), value));
    Ok(TradeRow {
        code: code.clone(),
        name: names.get(code).cloned().flatten(),
        bought: run.date(run.dates[trade.bought])?,
        sold: sale.map(|sale| run.date(run.dates[sale.row])).transpose()?,
        days: trade.days as i64,
        invested: trade.invested,
        returned: trade.returned,
        value: trade.value,
        profit: trade.profit,
        profit_rate: trade.rate(),
        exit: cause.map(TradeExit::of),
        cause,
        cause_params: params.collect(),
    })
}

/// The order that ended a trade.
fn sale<'r>(run: &'r Opened, trade: &Trade) -> Option<&'r Order> {
    trade.sale.map(|sale| &run.ledger.orders[sale])
}

fn exit(run: &Opened, trade: &Trade, causes: &Causes<'_>) -> Result<Option<TradeExit>, NotRead> {
    let exit = |sale: &Order| told(run, causes.why(sale)).map(|(cause, _)| TradeExit::of(cause));
    sale(run, trade).map(exit).transpose()
}

fn compare(sort: TradeSort, a: &Trade, b: &Trade) -> Ordering {
    match sort {
        TradeSort::Bought => a.bought.cmp(&b.bought),
        TradeSort::Sold => a.sale.cmp(&b.sale),
        TradeSort::Days => a.days.cmp(&b.days),
        TradeSort::Invested => a.invested.total_cmp(&b.invested),
        TradeSort::Profit => a.profit.total_cmp(&b.profit),
        TradeSort::ProfitRate => a.rate().total_cmp(&b.rate()),
    }
}

pub fn stats(tally: &Tally) -> TradeStats {
    TradeStats {
        trades: tally.trades as i64,
        wins: tally.wins as i64,
        losses: tally.losses as i64,
        win_rate: tally.win_rate,
        mean_gain: tally.mean_gain,
        mean_gain_rate: tally.mean_gain_rate,
        mean_loss: tally.mean_loss,
        mean_loss_rate: tally.mean_loss_rate,
        mean_days: tally.mean_days,
        profit: tally.profit,
    }
}
