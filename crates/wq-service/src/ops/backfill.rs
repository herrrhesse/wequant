//! data backfill (wequant/service/build.py): the years before the data's first day (wq_data::backfill), as one
//! background job. Each piece is a version of its own; whatever stops the job leaves those that are there. Stopped for
//! an update to go first ([`crate::jobs`]), it is run again after that and answers the pieces of every run.

use std::time::Instant;

use wq_data::backfill::{Added, backfill};
use wq_store::Store;
use wq_store::date::days_from_civil;
use wq_store::scope;

use super::build::{nothing, tenths};
use super::data::{day_of, epoch_days, open, reading};
use super::homes::home;
use super::scopes::latest_floor;
use super::update::{self, Job, failed};
use crate::Context;
use crate::models::{BackfillFloor, BackfillRequest, BackfillResult, BuildResult, BuildStatus, Complete};
use crate::operations::Answer;
use crate::types::Param;

/// The last year a day may be of.
const LAST_YEAR: i64 = 9999;

/// Add the years before the data's first day, the newest first, back to the start of oldest or to the first member list
/// of an index the data is of.
pub fn data_backfill(request: BackfillRequest, context: &Context) -> Answer<BackfillResult> {
    let (home, _) = home(context)?;
    let store = open(&home, None)?;
    let oldest = days_from_civil(request.oldest.min(LAST_YEAR) as i32, 1, 1);
    let floor = reading(&home, &store, first_list)?.filter(|floor| epoch_days(floor.date) >= oldest);
    drop(store);
    let since = floor.as_ref().map_or(oldest, |floor| epoch_days(floor.date));
    let mut started = Instant::now();
    let mut segments = context.progress.added();
    let added = |piece| {
        let began = std::mem::replace(&mut started, Instant::now());
        let segment = BuildResult {
            seconds: tenths(began.elapsed()),
            ..segment(piece)
        };
        context.progress.add(segment.clone());
        segments.push(segment);
    };
    let (source, now, job) = (update::source(context), update::now(context), Job::of(context));
    backfill(&home, source, since, now, job, added).map_err(|failure| failed(&home, failure, "补历史"))?;
    if let Some(floor) = &floor {
        say(floor, context);
    }
    Ok(BackfillResult {
        segments,
        status: Complete::Complete,
        floor,
    })
}

/// The first member list that the data's oldest years need, of an index of theirs.
fn first_list(store: &Store) -> wq_store::Result<Option<BackfillFloor>> {
    let layers = scope::held(store.doc()).map_err(wq_store::Error::Invalid)?;
    Ok(layers.last().and_then(|layer| latest_floor(&layer.scope)))
}

fn segment(piece: Added) -> BuildResult {
    BuildResult {
        version: Some(piece.version as i64),
        version_name: Some(piece.name),
        first: Some(day_of(piece.first)),
        last: Some(day_of(piece.last)),
        days: piece.days as i64,
        requests: piece.requests as i64,
        stocks: piece.stocks as i64,
        ..nothing(BuildStatus::Built)
    }
}

/// The job's last step: why there is no earlier history.
fn say(floor: &BackfillFloor, context: &Context) {
    let params = [
        ("index", floor.index.clone()),
        ("name", floor.name.clone()),
        ("date", floor.date.to_string()),
    ];
    let params = params.map(|(name, value)| (name.to_string(), Some(Param::Str(value))));
    context.progress.report("backfill_floor", 1.0, params.into());
}
