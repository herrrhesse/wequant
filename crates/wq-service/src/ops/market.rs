//! The market condition in the answers: what it said at one close, and over a run's days.

use serde::de::value::Error as UnknownWord;
use wq_core::formula::format_formula;
use wq_core::record::MarketDay;
use wq_core::strategy::summary::index_name;
use wq_core::strategy::{MarketCondition, NO_BUYS, SELL_ALL, Verdict};

use super::anomalies::choice;
use super::runs::opened::Opened;
use crate::library::warning;
use crate::models::{MarketReading, MarketSpan, MarketSummary, MarketUnknownDays, Warning};
use crate::runs::NotRead;
use crate::types::Date;

/// What a condition said at a close, and did.
pub fn reading(market: &MarketCondition, verdict: Verdict, action: Option<&'static str>) -> MarketReading {
    let day = MarketDay {
        row: 0,
        holds: verdict.holds(),
        reason: verdict.unknown().map(|why| why.name().into()),
        looked: true,
        action: action.map(Into::into),
    };
    told(market, &day).expect("the words of this program")
}

fn told(market: &MarketCondition, day: &MarketDay) -> Result<MarketReading, UnknownWord> {
    let (text, period) = written(market);
    Ok(MarketReading {
        index: choice(market.index)?,
        name: index_name(market.index).into(),
        text,
        period: choice(period)?,
        otherwise: choice(market.otherwise)?,
        holds: day.holds,
        reason: day.reason.as_deref().map(choice).transpose()?,
        action: day.action.as_deref().map(choice).transpose()?,
    })
}

/// The formula as it was written, else, as in a run's record, as a formula writes the tree; and the bars it is on.
fn written(market: &MarketCondition) -> (String, &'static str) {
    match &market.expr.source {
        Some(source) => (source.text.clone(), source.period),
        None => format_formula(&market.expr.expr).unwrap_or_else(|_| (market.expr.expr.key(), "day")),
    }
}

/// What a condition does of its own at a rebalance day's close, or at one of a screen without holdings, which counts as
/// one; marked: it has holdings of a simulation marked to be sold.
pub fn action(verdict: Verdict, rebalances: bool, marked: bool) -> Option<&'static str> {
    match verdict {
        Verdict::Met => None,
        _ if marked => Some(SELL_ALL),
        _ => rebalances.then_some(NO_BUYS),
    }
}

/// The warning of a close at which the condition has no value, so that nobody takes it for one that is not met.
pub fn unknown(market: &MarketCondition, verdict: Verdict, day: Date) -> Option<Warning> {
    let code = format!("market_day_{}", verdict.unknown()?.name());
    let text = format!(
        "the market condition on {} has no value on {day} ({}): nothing is bought",
        market.index,
        verdict.unknown()?.name()
    );
    let params = [
        ("index", market.index.into()),
        ("name", index_name(market.index).into()),
        ("day", day.to_string().into()),
    ];
    Some(warning(&code, text, params))
}

/// What a run's condition said at the close of one of its days; None for a run without one.
pub fn of_day(run: &Opened, row: usize) -> Result<Option<MarketReading>, NotRead> {
    let days = days(run)?;
    let day = days.iter().find(|day| day.row == row);
    let market = run.backtest.strategy.market();
    let told = market.zip(day).map(|(market, day)| told(market, day));
    told.transpose().map_err(|why| run.damaged(why.to_string()))
}

/// What it said over the run's days; None for a run without one.
pub fn of_run(run: &Opened) -> Result<Option<MarketSummary>, NotRead> {
    let Some(market) = run.backtest.strategy.market() else {
        return Ok(None);
    };
    let days = days(run)?;
    let looked: Vec<&MarketDay> = days.iter().filter(|day| day.looked).collect();
    let unknown: Vec<&&MarketDay> = looked.iter().filter(|day| day.holds.is_none()).collect();
    let date = |row: usize| run.date(run.dates[row]);
    let (text, period) = written(market);
    let last = days.last().map_or(0, |day| day.row);
    let spans = unmet(&looked, last).into_iter().map(|(start, end)| {
        Ok(MarketSpan {
            start: date(start)?,
            end: date(end)?,
        })
    });
    Ok(Some(MarketSummary {
        index: run.choice(market.index)?,
        name: index_name(market.index).into(),
        text,
        period: run.choice(period)?,
        otherwise: run.choice(market.otherwise)?,
        days: looked.len() as i64,
        not_met: looked.iter().filter(|day| day.holds == Some(false)).count() as i64,
        periods: spans.collect::<Result<_, NotRead>>()?,
        unknown: match (unknown.first(), unknown.last()) {
            (Some(first), Some(last)) => Some(MarketUnknownDays {
                days: unknown.len() as i64,
                start: date(first.row)?,
                end: date(last.row)?,
            }),
            _ => None,
        },
    }))
}

fn days(run: &Opened) -> Result<Vec<MarketDay>, NotRead> {
    let days = run.tables()?.market().map_err(|error| run.not_read(error))?;
    Ok(days.unwrap_or_default())
}

/// The spans of the days looked at that found it not met, each to the day before the next one looked at, else to the
/// last; those that touch are one.
fn unmet(looked: &[&MarketDay], last: usize) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (i, day) in looked.iter().enumerate().filter(|(_, day)| day.holds == Some(false)) {
        let end = looked.get(i + 1).map_or(last, |next| next.row - 1);
        match spans.last_mut() {
            Some(span) if span.1 + 1 == day.row => span.1 = end,
            _ => spans.push((day.row, end)),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looked at on days 0, 5, 10, 15 and 20 of 0 to 22: not met on 5, 10 and 20.
    #[test]
    fn a_span_goes_on_until_the_next_look() {
        let day = |(row, holds)| MarketDay {
            row,
            holds,
            reason: None,
            looked: true,
            action: None,
        };
        let days = [
            (0, Some(true)),
            (5, Some(false)),
            (10, Some(false)),
            (15, None),
            (20, Some(false)),
        ]
        .map(day);
        let looked: Vec<&MarketDay> = days.iter().collect();
        assert_eq!(unmet(&looked, 22), [(5, 14), (20, 22)]);
    }
}
