//! data backfill (wequant/service/build.py): the years before the data's first day (wq_data::backfill), as one
//! background job. Each piece is a version of its own; whatever stops the job leaves those that are there. Stopped for
//! an update to go first ([`crate::jobs`]), it is run again after that and answers the pieces of every run.

use wq_data::backfill::backfill;
use wq_store::Store;
use wq_store::date::days_from_civil;
use wq_store::scope;

use super::data::{day_of, epoch_days, open, reading};
use super::homes::home;
use super::own::not_with_own;
use super::scopes::latest_floor;
use super::segments::Segments;
use super::source::{Job, missing_of, source};
use super::update;
use crate::Context;
use crate::models::{BackfillFloor, BackfillRequest, BackfillResult, Complete};
use crate::operations::Answer;
use crate::types::Param;

/// The last year a day may be of.
const LAST_YEAR: i64 = 9999;
/// What a user is told whose data is their own.
const OWN: &str =
    "数据是你自己导入的，更早的历史 BaoStock 不能替你补：请把更早的行加进你的文件，再导入到一个空的文件夹";

/// Add the years before the data's first day, the newest first, back to the start of oldest or to the first member list
/// of an index the data is of.
pub fn data_backfill(request: BackfillRequest, context: &Context) -> Answer<BackfillResult> {
    let (home, _) = home(context)?;
    let store = open(&home, None)?;
    not_with_own(&store, OWN)?;
    let oldest = days_from_civil(request.oldest.min(LAST_YEAR) as i32, 1, 1);
    let floor = reading(&home, &store, first_list)?.filter(|floor| epoch_days(floor.date) >= oldest);
    drop(store);
    let since = floor.as_ref().map_or(oldest, |floor| epoch_days(floor.date));
    let mut segments = Segments::begin(context);
    let (source, _alone) = source(context)?;
    let what = format!("补到 {} 为止", day_of(since));
    let (now, job) = (update::now(context), Job::asks(&home, context, &source, Some(what)));
    backfill(&home, source, since, now, job.clone(), |piece| segments.add(piece))
        .map_err(|failure| job.failed(failure, "补历史"))?;
    if let Some(floor) = &floor {
        say(floor, context);
    }
    Ok(BackfillResult {
        segments: segments.versions(),
        status: Complete::Complete,
        floor,
        missing: missing_of(&open(&home, None)?),
    })
}

/// The first member list that the data's oldest years need, of an index of theirs.
fn first_list(store: &Store) -> wq_store::Result<Option<BackfillFloor>> {
    let layers = scope::held(store.doc()).map_err(wq_store::Error::Invalid)?;
    Ok(layers.last().and_then(|layer| latest_floor(&layer.scope)))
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
