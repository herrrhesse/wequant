//! data calendar (wequant/service/calendar.py): the trading days of one data version, for date pickers.

use super::data::{day_of, open, within};
use super::homes::home;
use crate::Context;
use crate::models::{Calendar, CalendarRequest};
use crate::operations::Answer;
use crate::types::Date;

/// The version's first and last trading day and its trading days within the range, both ends included.
pub fn data_calendar(request: CalendarRequest, context: &Context) -> Answer<Calendar> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let days: Vec<Date> = store.calendar().iter().map(|&day| day_of(day)).collect();
    Ok(Calendar {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        first: days.first().copied(),
        last: days.last().copied(),
        dates: days
            .into_iter()
            .filter(|&day| within(day, request.start, request.end))
            .collect(),
    })
}
