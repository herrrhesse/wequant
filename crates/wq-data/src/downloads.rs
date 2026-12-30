//! What every job that downloads does alike: ask BaoStock and wait for it while it cannot be used, ask for each stock's
//! days and factors ([`stocks`](crate::stocks)), the indexes' bars and member lists, and say how far it is.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use wq_source::{Config, Error, Event, Listener, Pause, Query, Table};
use wq_store::date::{iso, parse_iso};

use crate::merge::{HistoryInput, INDEX_FIELDS, MergeError, Stop};
use crate::stocks::is_whole;
use crate::update::pace::Pace;
use crate::update::source::{self, INDEXES, Source};
use crate::update::{self, Failure, Result, Watch, part};
use crate::waits::Waits;

/// One stock's factor table (measured 2026-11-14).
pub const FACTOR_SECONDS: f64 = 0.51;
/// The indexes' bars and monthly member lists.
pub const INDEX_SECONDS: f64 = 180.0;
/// Merging and writing a stock's day.
pub(crate) const MERGE_SECONDS: f64 = 5e-6;

/// One stock's history over some years, in seconds: 2.0 for one and 0.95 for each more (measured 2026-11-14).
pub fn history_seconds(years: f64) -> f64 {
    (105.0 + 95.0 * years) / 100.0
}

pub(crate) struct Downloads {
    pub source: Source,
    pub pace: Pace,
    pub watch: Arc<dyn Watch>,
    /// The days asked about were all published long ago: an answer without rows is kept too.
    pub settled: bool,
    waits: Waits,
}

impl Downloads {
    /// For the data directory root; BaoStock is not asked yet.
    pub fn open(root: &Path, config: Config, pace: Pace, watch: &Arc<dyn Watch>) -> Result<Downloads> {
        Ok(Downloads {
            source: Source::open(root, told(config, watch))?,
            pace,
            watch: Arc::clone(watch),
            settled: false,
            waits: Waits::default(),
        })
    }

    /// What BaoStock answers, waited for while it cannot be used.
    pub fn ask<T>(&mut self, mut ask: impl FnMut(&mut Source, &mut Pace) -> Result<T>) -> Result<T> {
        self.waits.begin();
        let mut waiting = false;
        self.source.be_patient();
        loop {
            match ask(&mut self.source, &mut self.pace) {
                Err(Failure::Source(error)) if self.watch.is_patient() => {
                    self.rest(error)?;
                    self.source.try_once();
                    waiting = true;
                }
                answer => {
                    if waiting {
                        self.watch.note("BaoStock 又能用了，接着下载");
                        self.pace.again();
                    }
                    self.source.be_patient();
                    return answer;
                }
            }
        }
    }

    /// Logs out, and waits as long as an error calls for; the error where another try would be no use.
    pub fn rest(&mut self, error: Error) -> Result<()> {
        self.source.leave();
        let waited = self.waits.after(error, &*self.watch)?;
        self.pace.waited(waited);
        Ok(())
    }

    pub fn get(&mut self, query: Query) -> Result<Table> {
        let settled = self.settled;
        self.ask(|source, _| source.got(&query, settled))
    }

    /// The answer BaoStock gives now, whatever is kept.
    pub fn fresh(&mut self, query: &Query) -> Result<Table> {
        self.ask(|source, _| source.fresh(query.clone()))
    }

    /// The answer now to a query that always has rows: asked twice where it has none.
    pub fn fresh_rows(&mut self, query: &Query) -> Result<Table> {
        let answer = self.fresh(query)?;
        match answer.is_empty() {
            true => self.fresh(query),
            false => Ok(answer),
        }
    }

    /// The rows of a day's stocks, of which so many are listed, and whether they are all. Where they are not, they are
    /// asked for once more, and not kept: BaoStock may still be loading them. on_page hears how many have come so far.
    pub fn snapshot(
        &mut self,
        day: i32,
        listed: usize,
        on_page: &mut dyn FnMut(&mut Pace, usize),
    ) -> Result<(Table, bool)> {
        let query = Query::daily_snapshot(&iso(day));
        let whole = |rows: &Table| !rows.is_empty() && is_whole(rows.len(), listed);
        let mut rows = self.ask(|source, pace| source.paged(query.clone(), &mut |found| on_page(pace, found)))?;
        if !whole(&rows) {
            let fuller = self.ask(|source, _| source.if_fuller(&query, rows.len()))?;
            rows = fuller.unwrap_or(rows);
        }
        let is_whole = whole(&rows);
        if !is_whole {
            self.source.forget(&query);
        }
        Ok((rows, is_whole))
    }

    /// The indexes' bars on the trading days from the first of a range to its last, and their member lists as of the
    /// days asked for.
    pub fn indexes(
        &mut self,
        (first, last): (i32, i32),
        (days, asked): (&[i32], &[i32]),
        input: &mut HistoryInput,
    ) -> Result<()> {
        let requests = INDEXES.len() * (asked.len() + 1);
        let mut done = 0;
        let mut next = |job: &mut Self, query: &Query| {
            job.go_on()?;
            job.pace.at("build_indexes", part(done, requests), json!({}));
            job.pace.costs(!job.source.has(query));
            done += 1;
            Ok::<_, Failure>(())
        };
        for (index, list) in INDEXES {
            let bars = source::bars(index, &INDEX_FIELDS, &iso(first), &iso(last));
            next(self, &bars)?;
            input.index_bars.insert(index.into(), self.index_bars(&bars, days)?);
            let mut lists = BTreeMap::new();
            for &day in asked {
                let query = list(&iso(day));
                next(self, &query)?;
                lists.insert(day, self.get(query)?);
            }
            input.members.insert(index.into(), lists);
        }
        Ok(())
    }

    /// An index's bars on some trading days. From its first one on it has one on each: where some are missing they are
    /// asked for once more.
    pub fn index_bars(&mut self, query: &Query, days: &[i32]) -> Result<Table> {
        let bars = self.get(query.clone())?;
        let first = bars.rows.first().and_then(|row| parse_iso(row.first()?)).unwrap_or(0);
        let expected = days.iter().filter(|&&day| day >= first).count();
        if bars.len() >= expected {
            return Ok(bars);
        }
        let fuller = self.ask(|source, _| source.if_fuller(query, bars.len()))?;
        Ok(fuller.unwrap_or(bars))
    }

    /// An answer that no merge can read is not kept.
    pub fn checked(&mut self, query: &Query, checked: std::result::Result<(), Stop>) -> Result<()> {
        checked.map_err(|stop| {
            self.source.refuse(query);
            MergeError::Stop(stop).into()
        })
    }

    pub fn go_on(&self) -> Result<()> {
        update::go_on(&*self.watch)
    }
}

/// config for a session that waits as watch says and tells it what goes wrong.
pub(crate) fn told(config: Config, watch: &Arc<dyn Watch>) -> Config {
    let (waits, hears) = (Arc::clone(watch), Arc::clone(watch));
    Config {
        pause: Pause::new(move |time| waits.wait(time)),
        listener: Listener::new(move |event| hears_of(&*hears, event)),
        ..config
    }
}

fn hears_of(watch: &dyn Watch, event: &Event<'_>) {
    match event {
        Event::Failed { error, again, .. } => watch.failed(error, *again),
        Event::Answered => return watch.answered(),
        Event::LoggedInAgain => {}
    }
    watch.note(&line(event));
}

/// An event as a line of the log.
fn line(event: &Event<'_>) -> String {
    match event {
        Event::LoggedInAgain => "重新登录了 BaoStock".into(),
        Event::Answered => "BaoStock 回答了".into(),
        Event::Failed { asked, error, again } => {
            let trouble = error.trouble().map_or("other", |trouble| trouble.name());
            let then = match again {
                Some(wait) => format!("{} 秒后再试", wait.as_secs()),
                None => "这次不再试".into(),
            };
            format!("{asked} 没有成功（{trouble}）：{error}；{then}")
        }
    }
}
