//! What a build and a backfill do alike: ask for each stock's days and factors, the indexes' bars and member lists, go
//! on once BaoStock can be reached again, and say how far they are.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wq_source::{Config, Query, Table};
use wq_store::date::iso;

use crate::merge::{self, HistoryInput, INDEX_FIELDS, MergeError, Stop};
use crate::update::pace::Pace;
use crate::update::source::{self, INDEXES, Source};
use crate::update::{self, Failure, Result, Watch, part};

/// One stock's factor table (measured 2026-11-14).
pub const FACTOR_SECONDS: f64 = 0.51;
/// The indexes' bars and monthly member lists.
pub const INDEX_SECONDS: f64 = 180.0;
/// Merging and writing a stock's day.
pub(crate) const MERGE_SECONDS: f64 = 5e-6;
/// How often in a row, and after how long a wait, BaoStock is asked again while it cannot be reached.
const RECONNECTS: u32 = 5;
const RECONNECT_AFTER: Duration = Duration::from_secs(60);

/// One stock's history over some years, in seconds (measured 2026-11-14 for 3 years).
pub fn history_seconds(years: u32) -> f64 {
    match years {
        0..=1 => 2.0,
        2..=3 => 3.9,
        _ => 5.8,
    }
}

pub(crate) struct Downloads {
    pub source: Source,
    pub pace: Pace,
    pub watch: Arc<dyn Watch>,
    /// The days asked about were all published long ago: an answer without rows is kept too.
    pub settled: bool,
}

impl Downloads {
    /// Logs in, for the data directory root.
    pub fn open(root: &Path, config: Config, mut pace: Pace, watch: &Arc<dyn Watch>) -> Result<Downloads> {
        let config = update::told(config, watch);
        let source = asking(&mut pace, &**watch, || Source::open(root, config.clone()))?;
        Ok(Downloads {
            source,
            pace,
            watch: Arc::clone(watch),
            settled: false,
        })
    }

    /// What BaoStock answers, asked again while it cannot be reached.
    pub fn ask(&mut self, mut ask: impl FnMut(&mut Source) -> Result<Table>) -> Result<Table> {
        let source = &mut self.source;
        asking(&mut self.pace, &*self.watch, || ask(source))
    }

    pub fn get(&mut self, query: Query) -> Result<Table> {
        let settled = self.settled;
        self.ask(|source| match settled {
            true => source.settled(query.clone()),
            false => source.get(query.clone()),
        })
    }

    /// The indexes' bars from a day to another, and their member lists as of the days asked for.
    pub fn indexes(&mut self, (first, last): (i32, i32), asked: &[i32], input: &mut HistoryInput) -> Result<()> {
        let requests = INDEXES.len() * (asked.len() + 1);
        let mut done = 0;
        let mut one = |job: &mut Self, query: Query| {
            job.go_on()?;
            job.pace.at("build_indexes", part(done, requests), json!({}));
            job.pace.costs(!job.source.has(&query));
            done += 1;
            job.get(query)
        };
        for (index, list) in INDEXES {
            let bars = source::bars(index, &INDEX_FIELDS, &iso(first), &iso(last));
            input.index_bars.insert(index.into(), one(self, bars)?);
            let lists = asked.iter().map(|&day| Ok((day, one(self, list(&iso(day)))?)));
            input.members.insert(index.into(), lists.collect::<Result<_>>()?);
        }
        Ok(())
    }

    /// The done-th of so many stocks is next.
    pub fn at_stock(&mut self, code: &str, (done, total): (usize, usize)) -> Result<()> {
        self.go_on()?;
        let progress = json!({"code": code, "done": done, "total": total});
        self.pace.at("build_stocks", part(done, total), progress);
        Ok(())
    }

    /// The answer to a stock's history query.
    pub fn history(&mut self, code: &str, query: Query) -> Result<Table> {
        let rows = self.get(query.clone())?;
        self.checked(&query, merge::check_history(code, &rows))?;
        Ok(rows)
    }

    /// An answer that no merge can read is not kept.
    fn checked(&mut self, query: &Query, checked: std::result::Result<(), Stop>) -> Result<()> {
        checked.map_err(|stop| {
            self.source.refuse(query);
            MergeError::Stop(stop).into()
        })
    }

    /// A stock's factor table as of a day, after the done-th of so many. One without events is kept too.
    pub fn factors(&mut self, code: &str, as_of: i32, (done, total): (usize, usize)) -> Result<Table> {
        self.go_on()?;
        let progress = json!({"done": done, "total": total});
        self.pace.at("build_factors", part(done, total), progress);
        let query = source::factors(code, &iso(as_of));
        self.pace.costs(!self.source.has(&query));
        let table = self.ask(|source| source.settled(query.clone()))?;
        self.checked(&query, merge::check_factors(code, &table))?;
        Ok(table)
    }

    pub fn go_on(&self) -> Result<()> {
        update::go_on(&*self.watch)
    }
}

/// What BaoStock answers: while it cannot be reached, it is asked again after a minute, [`RECONNECTS`] times.
fn asking<T>(pace: &mut Pace, watch: &dyn Watch, mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    let mut attempt = 0;
    loop {
        match ask() {
            Err(Failure::Source(error)) if error.may_pass() && attempt < RECONNECTS => {
                attempt += 1;
                let params = json!({"seconds": RECONNECT_AFTER.as_secs(), "attempt": attempt, "of": RECONNECTS});
                pace.at("build_reconnect", 0.0, params);
                if !watch.wait(RECONNECT_AFTER) {
                    return Err(Failure::Stopped);
                }
            }
            answer => return answer,
        }
    }
}
