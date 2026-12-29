//! strategy schedule (wequant/service/schedule.py): a strategy's next rebalance days, so that the frontend never
//! computes dates itself.

use wq_core::strategy::{Int, Strategy, upcoming};

use super::data::{day_of, open, reading, trading_range};
use super::homes::home;
use super::known_days::{self, published};
use super::strategies::{library, resolve};
use crate::Context;
use crate::models::{DaySource, Schedule, ScheduleRequest, ScheduledDay, StrategyRequest};
use crate::operations::Answer;

/// The first count rebalance days on or after a day, counted from the first of days, which come with their sources.
pub(super) fn next(
    strategy: &Strategy,
    (days, sources): (Vec<i32>, Vec<DaySource>),
    day: i32,
    count: usize,
) -> Vec<ScheduledDay> {
    let first = days.partition_point(|&before| before < day);
    let rows = upcoming(&days, strategy.period, &strategy.every, first, count).into_iter();
    let scheduled = |row: usize| ScheduledDay {
        date: day_of(days[row]),
        source: sources[row],
    };
    rows.map(scheduled).collect()
}

/// The strategy's next rebalance days: counted as a backtest from its anchor (else the data's first day) counts them,
/// the data's last trading day included; none where the days known here hold none.
pub fn strategy_schedule(request: ScheduleRequest, context: &Context) -> Answer<Schedule> {
    let (home, _) = home(context)?;
    let ScheduleRequest { strategy, saved, .. } = request;
    let (strategy, _) = resolve(&StrategyRequest { strategy, saved }, &library(&home))?;
    let store = open(&home, request.data_version)?;
    let (_, last) = reading(&home, &store, trading_range)?;
    let published = published(&home)?;
    let from = strategy.anchor.map_or(i32::MIN, |anchor| anchor.0);
    let days = next(
        &strategy,
        known_days::from(from, &store, published.as_ref()),
        last,
        request.count as usize,
    );
    let Int::Small(every) = strategy.every else {
        unreachable!("a request's integers, and a version file's once checked, fit 64 bits")
    };
    Ok(Schedule {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        period: strategy.period.to_string(),
        every,
        days,
        calendar_until: published.map(|calendar| day_of(calendar.until)),
    })
}
