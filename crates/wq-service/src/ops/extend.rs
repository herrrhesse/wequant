//! data extend-estimate | extend (wequant/service/build.py): more stocks for the data, back to its first day
//! (wq_data::extend), as one background job. Each piece is a version of its own; whatever stops the job leaves those
//! that are there, and the same request again goes on with it.

use wq_data::extend::{Work, ahead, extend};
use wq_store::scope::{Scope, held};
use wq_store::{Error, Store};

use super::build::{
    BYTES_PER_REPLY_ROW, BYTES_PER_STOCK, bytes_per_cell, listed_by, listed_since, missing, not_only_without_data,
    saved_pool, scope_of,
};
use super::data::{day_of, open, reading};
use super::homes::home;
use super::own::not_with_own;
use super::scopes::{Data, scope_label, scope_out};
use super::segments::Segments;
use super::source::{Job, calendar_days, missing_of, source};
use super::status::layer_out;
use super::update;
use crate::Context;
use crate::models::{ExtendEstimate, ExtendEstimateRequest, ExtendRequest, ExtendResult, ExtendStatus};
use crate::operations::Answer;

/// What the pool of the stocks added is called unless the request says.
const POOL_NAME: &str = "扩大范围名单";
/// What a user whose list has only stocks of the Beijing exchange is told.
const NO_DATA: &str = "名单里都是北京的股票，BaoStock 没有它们的数据，补不进来：请换成沪深的股票，或者选一个指数";
/// What a user is told who adds an index to their own data.
const OWN: &str = "数据是你自己导入的，里面没有指数以前的成分，不能按指数扩大范围：请选“沪深全部”，或者填自己的名单";
/// What is said of versions that only made the scope wider.
const NOTHING_NEW: &str = "现在没有要补的行情，数据范围已经记下；这个范围里以后新上市的股票，更新时会收进来";

/// How many stocks adding a scope brings in, how long that takes and how much of the disk; sends no request.
pub fn data_extend_estimate(request: ExtendEstimateRequest, context: &Context) -> Answer<ExtendEstimate> {
    let (home, _) = home(context)?;
    let store = open(&home, None)?;
    let added = scope_of(&request.scope);
    can_add(&store, &added)?;
    let (work, layers) = reading(&home, &store, |store| {
        let (first, last) = (store.calendar()[0], store.calendar()[store.calendar().len() - 1]);
        let listed = |day| listed_by(day).min(listed_since(first, last)) as usize;
        Ok((
            ahead(store, &added, listed)?,
            held(store.doc()).map_err(Error::Invalid)?,
        ))
    })?;
    let of = |count: fn(&Work) -> usize| work.as_ref().map_or(0, |work| count(work) as i64);
    let requests = of(|work| work.histories + work.new + 2); // the login and the list of stocks too
    Ok(ExtendEstimate {
        scope: scope_out(&layers[0].scope.union(&added)),
        covered: work.is_none(),
        stocks: of(|work| work.stocks),
        requests,
        seconds: of(|work| work.seconds.round_ties_even() as usize),
        calendar_days: calendar_days(requests, context),
        since: day_of(store.calendar()[0]),
        bytes: Some(work.as_ref().map_or(0, |work| bytes(work, store.calendar().len()))),
    })
}

/// Add a scope's stocks, the newest years first, until the data has them from its first day on.
pub fn data_extend(request: ExtendRequest, context: &Context) -> Answer<ExtendResult> {
    let (home, _) = home(context)?;
    let added = scope_of(&request.scope);
    can_add(&open(&home, None)?, &added)?;
    let mut segments = Segments::begin(context);
    let (source, _alone) = source(context)?;
    let name = scope_label(&added);
    let job = Job::asks(&home, context, &source, Some(format!("加上 {name}")));
    let now = update::now(context);
    extend(&home, source, (&added, &name), now, job.clone(), |piece| {
        segments.add(piece)
    })
    .map_err(|failure| job.failed(failure, "扩大范围"))?;

    let store = open(&home, None)?;
    let (data, layers) = reading(&home, &store, |store| {
        let layers = held(store.doc()).map_err(Error::Invalid)?;
        Ok((Data::of(store)?, layers.iter().map(layer_out).collect()))
    })?;
    let (new, made) = (segments.brought(), segments.versions());
    let pool = match made.is_empty() {
        true => Ok(None),
        false => saved_pool(
            &home,
            &added,
            request.pool_name.as_deref().unwrap_or(POOL_NAME),
            context,
        ),
    };
    let without_rows = !made.is_empty() && made.iter().all(|version| version.days == 0);
    let text = [
        without_rows.then(|| NOTHING_NEW.to_string()),
        missing(&added, &data),
        pool.as_ref().err().cloned(),
    ];
    Ok(ExtendResult {
        status: match made.is_empty() {
            true => ExtendStatus::Covered,
            false => ExtendStatus::Built,
        },
        segments: made,
        layers,
        added: new,
        pool_id: pool.ok().flatten(),
        text: text.into_iter().flatten().collect::<Vec<_>>().join("。"),
        missing: missing_of(&store),
    })
}

/// Refuses stocks BaoStock has none of, and an index for the user's own data, whose days have no member lists.
fn can_add(store: &Store, added: &Scope) -> Answer<()> {
    if !added.all && !added.indexes.is_empty() {
        not_with_own(store, OWN)?;
    }
    not_only_without_data(added, NO_DATA)
}

/// How much more of the disk an extension takes, by what a build does: the grids hold every stock on each of the
/// version's days, and the downloads stay, a file for each history and factor table.
fn bytes(work: &Work, days: usize) -> i64 {
    let of = |count: usize| count as i64;
    of(work.new * days) * bytes_per_cell()
        + of(work.rows) * BYTES_PER_REPLY_ROW
        + of(work.histories + work.new) * (BYTES_PER_STOCK / 2)
}
