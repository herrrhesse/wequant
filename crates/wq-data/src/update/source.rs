//! What a job reads of BaoStock: each answer from the raw files where it is there, else asked for and kept there.

use std::fs;
use std::path::Path;

use wq_source::{Config, FetchOptions, Query, RawCache, Session, Table};
use wq_store::date::parse_iso;

use super::Failure;

/// The first day of trading in Shanghai: a factor table is asked for from there on.
const FIRST_DAY: &str = "1990-12-19";
/// The query of an index's member list on a day.
type MembersOn = fn(&str) -> Query;
/// The indexes whose bars and member lists the data has.
pub const INDEXES: [(&str, MembersOn); 2] = [("000300.SH", Query::hs300_stocks), ("000905.SH", Query::zz500_stocks)];

/// A session and the raw files of a data directory. An answer without rows is not kept: BaoStock may have some later.
pub struct Source {
    session: Session,
    files: RawCache,
    /// The queries whose answers this job read.
    read: Vec<Query>,
}

impl Source {
    /// Logs in, for the data directory root. Error::Linked where its raw files are elsewhere.
    pub fn open(root: &Path, config: Config) -> Result<Source, Failure> {
        for folder in ["raw", "raw/baostock"] {
            let path = root.join(folder);
            if fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink()) {
                return Err(wq_store::Error::Linked { path }.into());
            }
        }
        let files = RawCache::in_data_dir(root);
        files.sweep();
        Ok(Source {
            session: Session::open(config)?,
            files,
            read: Vec::new(),
        })
    }

    /// The answer kept, if there is one that reads.
    pub fn kept(&self, query: &Query) -> Option<Table> {
        self.files.get(query).ok().flatten()
    }

    /// A query's answer.
    pub fn get(&mut self, query: Query) -> Result<Table, Failure> {
        self.paged(query, &mut |_| {})
    }

    /// A query's answer; on_page hears how many rows have come so far.
    pub fn paged(&mut self, query: Query, on_page: &mut dyn FnMut(usize)) -> Result<Table, Failure> {
        self.fetch(query, false, on_page)
    }

    /// The answer BaoStock gives now, whatever is kept.
    pub fn fresh(&mut self, query: Query) -> Result<Table, Failure> {
        self.fetch(query, true, &mut |_| {})
    }

    /// The answer to a query about days BaoStock has published all of: one without rows is kept too.
    pub fn settled(&mut self, query: Query) -> Result<Table, Failure> {
        let options = FetchOptions {
            refresh: false,
            keep_empty: true,
        };
        self.fetch_as(query, options, &mut |_| {})
    }

    /// The last day up to which a stock's days or factors were asked for before, from the query's first day on and no
    /// further than the query.
    pub fn asked_until(&self, query: &Query) -> Option<i32> {
        let ends = self.files.ends(query);
        ends.iter()
            .find(|end| Some(end.as_str()) <= query.end())
            .and_then(|end| parse_iso(end))
    }

    /// Whether a query's answer is there, whatever is in it.
    pub fn has(&self, query: &Query) -> bool {
        self.files.has(query)
    }

    fn fetch(&mut self, query: Query, refresh: bool, on_page: &mut dyn FnMut(usize)) -> Result<Table, Failure> {
        let options = FetchOptions {
            refresh,
            keep_empty: false,
        };
        self.fetch_as(query, options, on_page)
    }

    fn fetch_as(
        &mut self,
        query: Query,
        options: FetchOptions,
        on_page: &mut dyn FnMut(usize),
    ) -> Result<Table, Failure> {
        let table = self.files.fetch(&mut self.session, &query, options, on_page)?;
        self.read.push(query);
        Ok(table)
    }

    /// The answers this job read so far are of use, whatever is wrong with a later one.
    pub fn trust(&mut self) {
        self.read.clear();
    }

    /// Of the answers this job read, this one is of no use, those before it are.
    pub fn refuse(&mut self, query: &Query) {
        self.read = vec![query.clone()];
        self.discard();
    }

    /// One of the answers this job read is of no use: the next job asks for all of them again. A version that holds
    /// some already does not need them.
    pub fn discard(&mut self) {
        for query in self.read.drain(..) {
            let _ = self.files.forget(&query); // one that stays is refused again
        }
    }

    /// How many requests were sent, logins included.
    pub fn requests(&self) -> u64 {
        self.session.stats().requests
    }
}

/// A stock's or an index's daily bars from a day to another.
pub fn bars(code: &str, fields: &[&str], first: &str, last: &str) -> Query {
    Query::daily_bars(&crate::merge::to_baostock(code), &fields.join(","), first, last)
}

/// A stock's factor table as of a day.
pub fn factors(code: &str, as_of: &str) -> Query {
    Query::adjust_factor(&crate::merge::to_baostock(code), FIRST_DAY, as_of)
}
