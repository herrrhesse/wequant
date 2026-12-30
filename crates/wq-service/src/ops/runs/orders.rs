//! A run's orders and one day of it, as runs orders and runs day answer them: each order with its cause, each stock
//! with its name of today.

use std::collections::HashMap;

use indexmap::IndexMap;
use wq_core::account::{Day, Holding, Order};
use wq_core::backtest::causes::{Cause, Causes};
use wq_core::record::{Decision, Exit};
use wq_core::strategy::Pick;
use wq_core::strategy::summary::index_name;

use super::opened::Opened;
use crate::models::{DecisionRow, OrderCause, OrderRow, PositionRow, Role, SellReason};
use crate::runs::NotRead;
use crate::types::Param;

/// Each code's stock name, None where the data has none.
pub type Names = IndexMap<String, Option<String>>;

/// A cause and the params its sentence reads, by name.
type Told = (OrderCause, Vec<(&'static str, Option<Param>)>);

/// What an order's sentence and a day's decisions are read from.
pub struct Decided {
    decisions: Vec<Decision>,
    picks: Vec<Pick>,
    exits: Vec<Exit>,
}

impl Decided {
    pub(super) fn of(run: &Opened) -> Result<Decided, NotRead> {
        let tables = run.tables()?;
        let refused = |error| run.not_read(error);
        Ok(Decided {
            decisions: tables.decisions().map_err(refused)?,
            picks: tables.picks().map_err(refused)?,
            exits: tables.exits().map_err(refused)?.unwrap_or_default(),
        })
    }

    /// Why some of the run's orders were placed.
    pub fn causes<'a>(&'a self, run: &'a Opened, orders: &[&Order]) -> Causes<'a> {
        let decided = (&self.decisions[..], &self.picks[..], &self.exits[..]);
        Causes::of(&run.ledger, decided, orders)
    }

    pub fn orders<'a>(
        &'a self,
        run: &'a Opened,
        orders: &'a [&Order],
        names: &'a Names,
    ) -> impl Iterator<Item = Result<OrderRow, NotRead>> + 'a {
        let causes = self.causes(run, orders);
        let row = move |order: &&Order| order_row(run, order, causes.why(order), names);
        orders.iter().map(row)
    }

    /// The day's targets, backups and held stocks: by rank, those without one after by code.
    pub fn decisions(&self, run: &Opened, day: usize, names: &Names) -> Result<Vec<DecisionRow>, NotRead> {
        let mut decided: Vec<&Decision> = self.of_day(day).collect();
        decided.sort_by_key(|one| (one.rank.is_none(), one.rank, &run.codes[one.col]));
        let picks: Vec<&Pick> = self.picks.iter().filter(|pick| pick.row == day).collect();
        let pick = |one: &Decision| picks.iter().find(|pick| pick.col == one.col).copied();
        let row = |one: &&Decision| decision_row(run, one, pick(one), names);
        decided.iter().map(row).collect()
    }

    /// The stocks decided about on a day.
    pub fn of_day(&self, day: usize) -> impl Iterator<Item = &Decision> {
        self.decisions.iter().filter(move |one| one.row == day)
    }
}

/// A decision, with the pick where it was a target or a backup.
fn decision_row(run: &Opened, one: &Decision, pick: Option<&Pick>, names: &Names) -> Result<DecisionRow, NotRead> {
    let code = &run.codes[one.col];
    let sell = one.sell.as_ref().map(|sell| {
        Ok(SellReason {
            kind: run.choice(&sell.kind)?,
            step: sell.step.as_ref().map(ToString::to_string),
            rank: sell.rank.map(i64::from),
            limit: sell.limit.map(i64::from),
        })
    });
    Ok(DecisionRow {
        code: code.clone(),
        name: names.get(code).cloned().flatten(),
        role: pick.map_or(Ok(Role::Nothing), |pick| run.choice(pick.role))?,
        rank: one.rank.map(i64::from),
        score: pick.map(|pick| pick.score).filter(|score| !score.is_nan()),
        weight: pick.and_then(|pick| pick.weight),
        raw_weight: pick.and_then(|pick| pick.raw_weight),
        held: one.held,
        action: run.choice(&one.action)?,
        sell_reason: sell.transpose()?,
    })
}

/// The holdings at each day's close.
pub fn by_day(run: &Opened) -> HashMap<usize, Vec<&Holding>> {
    let mut days: HashMap<usize, Vec<&Holding>> = HashMap::new();
    for one in &run.ledger.positions {
        days.entry(one.row).or_default().push(one);
    }
    days
}

/// The rows of the holdings at a day's close, by value, the largest first.
pub fn positions(run: &Opened, day: &Day, mut held: Vec<&Holding>, names: &Names) -> Vec<PositionRow> {
    held.sort_by(|a, b| {
        b.value
            .total_cmp(&a.value)
            .then_with(|| run.codes[a.col].cmp(&run.codes[b.col]))
    });
    let row = |one: &Holding| PositionRow {
        code: run.codes[one.col].clone(),
        name: names.get(&run.codes[one.col]).cloned().flatten(),
        shares: one.shares,
        value: one.value,
        weight: one.value / day.equity,
    };
    held.into_iter().map(row).collect()
}

fn order_row(run: &Opened, order: &Order, why: Cause, names: &Names) -> Result<OrderRow, NotRead> {
    let code = &run.codes[order.col];
    let (cause, params) = told(run, why)?;
    Ok(OrderRow {
        date: run.date(run.dates[order.row])?,
        code: code.clone(),
        name: names.get(code).cloned().flatten(),
        side: run.choice(order.side)?,
        status: run.choice(order.status.name())?,
        requested: Some(order.requested).filter(|shares| shares.is_finite()),
        shares: order.shares,
        price: order.price,
        value: order.value,
        day_amount: order.day_amount,
        commission: order.commission,
        stamp_tax: order.stamp_tax,
        transfer_fee: order.transfer_fee,
        slippage: order.slippage,
        reason: order.reason.map(|reason| run.choice(reason.name())).transpose()?,
        cause,
        cause_params: params
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    })
}

/// A cause by its code in the labels, with the params its sentence there reads.
pub fn told(run: &Opened, why: Cause) -> Result<Told, NotRead> {
    let ranked = |rank| vec![("rank", int(rank))];
    let stepped = |step: Option<&str>| vec![("step", text(step))];
    let limited = |rank, limit| vec![("rank", int(rank)), ("limit", int(limit))];
    Ok(match why {
        Cause::Enter { rank } => (OrderCause::Enter, ranked(rank)),
        Cause::Backup { rank } => (OrderCause::Backup, ranked(rank)),
        Cause::Rebalance { weight, drift } => {
            let params = vec![("weight", weight.map(Param::Float)), ("drift", drift.map(Param::Float))];
            (OrderCause::Rebalance, params)
        }
        Cause::ExitPool { step } => (OrderCause::ExitPool, stepped(step)),
        Cause::ExitFilter { step } => (OrderCause::ExitFilter, stepped(step)),
        Cause::ExitNoScore { step } => (OrderCause::ExitNoScore, stepped(step)),
        Cause::ExitRank { rank, limit } => (OrderCause::ExitRank, limited(rank, limit)),
        Cause::ExitSlots { rank, limit } => (OrderCause::ExitSlots, limited(rank, limit)),
        Cause::Delisting => (OrderCause::Delisting, vec![]),
        Cause::Rule(exit) => by_rule(run, exit)?,
        Cause::Unrecorded => (OrderCause::Unrecorded, vec![]),
    })
}

fn by_rule(run: &Opened, exit: &Exit) -> Result<Told, NotRead> {
    let first = ("first", Some(Param::Str(run.date(exit.first)?.to_string())));
    let value = exit.value.map(Param::Float);
    let cost = ("cost", Some(Param::Float(exit.cost)));
    let close = ("close", exit.close.map(Param::Float));
    let rule: OrderCause = run.choice(&exit.rule)?;
    let params = match rule {
        OrderCause::StopLoss => vec![("drop", value), cost, close, first],
        OrderCause::TakeProfit => vec![("gain", value), cost, close, first],
        OrderCause::TrailingStop => vec![("drop", value), ("peak", Some(Param::Float(exit.peak))), close, first],
        OrderCause::MaxHold => vec![("days", int(exit.days)), ("limit", int(exit.limit)), first],
        OrderCause::SellFormula => {
            let period = exit.period.as_deref().map(period_word);
            vec![("name", text(exit.name.as_deref())), ("period", text(period)), first]
        }
        OrderCause::Market => {
            let market = run.backtest.strategy.market();
            vec![("index", text(market.map(|market| index_name(market.index)))), first]
        }
        _ => return Err(run.damaged(format!("{} is no sell rule", exit.rule))),
    };
    Ok((rule, params))
}

fn int(n: Option<u32>) -> Option<Param> {
    n.map(|n| Param::Int(n.into()))
}

fn text(text: Option<&str>) -> Option<Param> {
    text.map(|text| Param::Str(text.to_string()))
}

/// A sell formula's period as its cause's sentence says it.
fn period_word(period: &str) -> &str {
    match period {
        "day" => "日线",
        "week" => "周线",
        "month" => "月线",
        other => other,
    }
}
