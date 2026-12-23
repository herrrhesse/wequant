//! strategy schedule (wequant/service/schedule.py): a strategy's next rebalance days, so that the frontend never
//! computes dates itself.

use wq_core::strategy::{Int, upcoming};

use super::data::{day_of, open, reading, trading_range};
use super::homes::home;
use super::known_days::{later, published};
use super::strategies::{library, resolve};
use crate::Context;
use crate::models::{DaySource, Schedule, ScheduleRequest, ScheduledDay, StrategyRequest};
use crate::operations::Answer;

/// The strategy's next rebalance days: counted as a backtest from its anchor (else the data's first day) counts them,
/// the data's last trading day included; none where the days known here hold none.
pub fn strategy_schedule(request: ScheduleRequest, context: &Context) -> Answer<Schedule> {
    let (home, _) = home(context)?;
    let ScheduleRequest { strategy, saved, .. } = request;
    let (strategy, _) = resolve(&StrategyRequest { strategy, saved }, &library(&home))?;
    let store = open(&home, request.data_version)?;
    let (_, last) = reading(&home, &store, trading_range)?;
    let published = published(&home)?;
    let stored = store.calendar().iter().map(|&day| (day, DaySource::Stored));
    let (days, sources): (Vec<i32>, Vec<DaySource>) = stored
        .chain(later(last, published.as_ref()))
        .filter(|(day, _)| strategy.anchor.is_none_or(|anchor| anchor.0 <= *day))
        .unzip();
    let first = days.partition_point(|&day| day < last);
    let rows = upcoming(&days, strategy.period, &strategy.every, first, request.count as usize);
    let scheduled = |row: usize| ScheduledDay {
        date: day_of(days[row]),
        source: sources[row],
    };
    let Int::Small(every) = strategy.every else {
        unreachable!("a request's integers, and a version file's once checked, fit 64 bits")
    };
    Ok(Schedule {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        period: strategy.period.to_string(),
        every,
        days: rows.into_iter().map(scheduled).collect(),
        calendar_until: published.map(|calendar| day_of(calendar.until)),
    })
}
