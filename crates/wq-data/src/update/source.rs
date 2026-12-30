//! What a job reads of BaoStock: each answer from the raw files where it is there, else asked for and kept there.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use wq_source::{Config, FetchOptions, Query, RawCache, Session, Table};
use wq_store::date::{parse_iso, parse_timestamp};
use wq_store::relocate;
use wq_store::version::Rollback;

use super::Failure;

/// The first day of trading in Shanghai: a factor table is asked for from there on.
const FIRST_DAY: &str = "1990-12-19";
/// The query of an index's member list on a day.
type MembersOn = fn(&str) -> Query;
/// The indexes whose bars and member lists the data has.
pub const INDEXES: [(&str, MembersOn); 2] = [("000300.SH", Query::hs300_stocks), ("000905.SH", Query::zz500_stocks)];

/// A session and the raw files of a data directory. An answer without rows is not kept: BaoStock may have some later.
/// One the user went back behind counts as not there ([`Source::is_dropped`]).
pub struct Source {
    session: Session,
    files: RawCache,
    /// The times the user went back that the current version goes on from.
    went_back: Vec<Rollback>,
    /// The queries whose answers this job read.
    read: Vec<Query>,
    /// The last query sent, and the last of each kind that was answered.
    asked: Option<Query>,
    worked: HashMap<&'static str, Query>,
}

impl Source {
    /// For the data directory root; it logs in for its first request. Error::Linked where its raw files are elsewhere.
    pub fn open(root: &Path, config: Config) -> Result<Source, Failure> {
        for folder in ["raw", "raw/baostock"] {
            let path = root.join(folder);
            if fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink()) {
                return Err(wq_store::Error::Linked { path }.into());
            }
        }
        let manifest = wq_store::read_manifest(root)?;
        let went_back = manifest.iter().flat_map(|m| m.rollbacks_of(m.current)).cloned();
        relocate::begin_use(root)?; // the answers are kept without the write lock
        let files = RawCache::in_data_dir(root);
        files.sweep();
        Ok(Source {
            session: Session::closed(config)?,
            files,
            went_back: went_back.collect(),
            read: Vec::new(),
            asked: None,
            worked: HashMap::new(),
        })
    }

    /// The answer kept, if there is one that reads.
    pub fn kept(&self, query: &Query) -> Option<Table> {
        let answer = self.files.get(query).ok().flatten();
        answer.filter(|_| !self.is_dropped(query))
    }

    /// Whether the answer kept is about days after the version the user went back to, and from before that: what was
    /// wrong with the versions made of it may have been in it. One that does not say when it is from may be.
    fn is_dropped(&self, query: &Query) -> bool {
        let is_later = |back: &&Rollback| query.last_day().is_some_and(|day| day > back.after.as_str());
        let last = self
            .went_back
            .iter()
            .filter(is_later)
            .map(|back| parse_timestamp(&back.at))
            .max();
        let fetched = || parse_timestamp(&self.files.fetched_at(query)?);
        last.is_some_and(|at| fetched() <= at)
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

    /// A query's answer; one without rows is kept too where the days it is about were all published long ago.
    pub fn got(&mut self, query: &Query, keep_empty: bool) -> Result<Table, Failure> {
        let options = FetchOptions {
            refresh: false,
            keep_empty,
        };
        self.fetch_as(query.clone(), options, &mut |_| {})
    }

    /// The answer BaoStock gives now, where it has more than so many rows: it is kept then. None: it has not.
    pub fn if_fuller(&mut self, query: &Query, rows: usize) -> Result<Option<Table>, Failure> {
        let fetched = self.sent(query, |session| session.fetch(query, &mut |_| {}))?;
        if fetched.table.len() <= rows {
            return Ok(None);
        }
        self.files.put(query, &fetched.frames)?;
        self.read.push(query.clone());
        Ok(Some(fetched.table))
    }

    /// Asks what BaoStock answered before, of the kind it was asked for last; without any, that again.
    pub fn probe(&mut self) -> Result<(), Failure> {
        let asked = self.asked.clone().unwrap_or_else(Query::stock_basic);
        let query = self.worked.get(asked.method()).cloned().unwrap_or(asked);
        self.session.query(&query)?;
        Ok(())
    }

    /// What the session gives for a query.
    fn sent<T>(&mut self, query: &Query, ask: impl FnOnce(&mut Session) -> wq_source::Result<T>) -> Result<T, Failure> {
        let before = self.requests();
        self.asked = Some(query.clone());
        let answer = ask(&mut self.session)?;
        if self.requests() > before {
            self.worked.insert(query.method(), query.clone());
        }
        Ok(answer)
    }

    /// How often a request that fails is tried again before the failure is told: as often as BaoStock may need, once
    /// for one of many stocks, never for a job that waits.
    pub fn be_patient(&mut self) {
        self.session.be_patient(usize::MAX);
    }

    pub fn try_twice(&mut self) {
        self.session.be_patient(1);
    }

    pub fn try_once(&mut self) {
        self.session.be_patient(0);
    }

    /// Logs out: nothing is asked for some time.
    pub fn leave(&mut self) {
        self.session.leave();
    }

    /// Whether the last request failed because BaoStock was not reached or let no one in.
    pub fn is_outside(&self) -> bool {
        self.session.is_outside()
    }

    /// How many requests failed, those tried again too.
    pub fn failures(&self) -> usize {
        self.session.stats().errors.len()
    }

    /// The last day up to which a stock's days or factors were asked for before, from the query's first day on and no
    /// further than the query.
    pub fn asked_until(&self, query: &Query) -> Option<i32> {
        let ends = self.files.ends(query);
        ends.iter()
            .filter(|end| Some(end.as_str()) <= query.last_day())
            .find(|end| query.until(end).is_some_and(|asked| !self.is_dropped(&asked)))
            .and_then(|end| parse_iso(end))
    }

    /// Whether a query's answer is there, whatever is in it.
    pub fn has(&self, query: &Query) -> bool {
        self.files.has(query) && !self.is_dropped(query)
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
        mut options: FetchOptions,
        on_page: &mut dyn FnMut(usize),
    ) -> Result<Table, Failure> {
        options.refresh |= self.is_dropped(&query);
        let files = self.files.clone();
        let table = self.sent(&query, |session| files.fetch(session, &query, options, on_page))?;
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

    /// The query is asked again the next time.
    pub fn forget(&mut self, query: &Query) {
        self.read.retain(|read| read != query);
        let _ = self.files.forget(query); // one that stays is found out again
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

#[cfg(test)]
mod tests {
    use wq_source::RawEntry;
    use wq_source::fake::{Answer, FakeServer};

    use super::*;

    fn server() -> FakeServer {
        FakeServer::answering(Box::new(|_| Answer {
            fields: vec!["code".into()],
            rows: vec![vec!["sh.600000".into()]],
            blank_when_empty: false,
        }))
    }

    /// Else a move would put the data it was copied from over what is downloaded there.
    #[test]
    fn a_copy_counts_as_used_from_the_first_download_on() {
        let root = std::env::temp_dir().join(format!("wq-download-copy-{}", std::process::id()));
        let mark = root.join(relocate::MARK);
        fs::create_dir_all(&root).unwrap();
        fs::write(&mark, r#"{"format": 1, "from": "/data"}"#).unwrap();
        Source::open(&root, server().config()).ok().unwrap();
        assert!(!mark.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    /// The user went back to a version whose last day is January 8th, at noon on the 20th.
    fn gone_back(root: &Path, server: &FakeServer) -> Source {
        Source {
            session: Session::open(server.config()).unwrap(),
            files: RawCache::new(root),
            went_back: vec![Rollback {
                to: 1,
                last_id: 2,
                after: "2026-01-08".into(),
                at: "2026-01-20T12:00:00+00:00".into(),
                versions: [1].into(),
            }],
            read: Vec::new(),
            asked: None,
            worked: HashMap::new(),
        }
    }

    /// Keeps an answer as one fetched at a time.
    fn keep(source: &Source, query: &Query, fetched_at: &str) {
        let mut entry = RawEntry::new(query, Vec::new(), "ok");
        entry.fetched_at = fetched_at.into();
        let path = source.files.path(query);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, entry.to_bytes()).unwrap();
    }

    #[test]
    fn an_answer_counts_unless_it_is_about_later_days_and_from_before_the_user_went_back() {
        let root = std::env::temp_dir().join(format!("wq-went-back-{}", std::process::id()));
        let server = server();
        let source = gone_back(&root, &server);
        let counts = |query: &Query, fetched_at: &str| {
            keep(&source, query, fetched_at);
            source.has(query)
        };
        let (before, after) = ("2026-01-20T12:00:00Z", "2026-01-20T12:00:01Z"); // the second itself is before
        for of_a_day in [Query::daily_snapshot, Query::daily_adjust_factor, Query::hs300_stocks] {
            assert!(counts(&of_a_day("2026-01-08"), before));
            assert!(!counts(&of_a_day("2026-01-09"), before));
            assert!(counts(&of_a_day("2026-01-09"), after));
        }
        assert!(counts(&Query::stock_basic(), before), "it is of no day");

        let until = |day: &str| factors("600000.SH", day);
        let last = until("2026-01-12");
        assert!(counts(&until("2026-01-07"), before) && !counts(&until("2026-01-09"), before));
        assert_eq!(source.asked_until(&last), parse_iso("2026-01-07"));
        assert!(counts(&until("2026-01-09"), after));
        assert_eq!(source.asked_until(&last), parse_iso("2026-01-09"));
        fs::remove_dir_all(&root).unwrap();
    }

    /// Also behind January 12th, on the 25th.
    #[test]
    fn of_two_times_the_user_went_back_the_later_one_about_a_day_counts_for_it() {
        let root = std::env::temp_dir().join(format!("wq-went-back-twice-{}", std::process::id()));
        let server = server();
        let mut source = gone_back(&root, &server);
        source.went_back.push(Rollback {
            after: "2026-01-12".into(),
            at: "2026-01-25T12:00:00+00:00".into(),
            ..source.went_back[0].clone()
        });
        for (day, counts) in [("2026-01-09", true), ("2026-01-13", false)] {
            let query = Query::daily_snapshot(day);
            keep(&source, &query, "2026-01-22T12:00:00Z");
            assert_eq!(source.has(&query), counts, "{day}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_answer_from_before_the_user_went_back_is_asked_for_again_once() {
        let root = std::env::temp_dir().join(format!("wq-went-back-again-{}", std::process::id()));
        let server = server();
        let mut source = gone_back(&root, &server);
        let query = Query::daily_snapshot("2026-01-09");
        source.get(query.clone()).unwrap(); // answered now, long after
        let asked = source.requests();
        let mut entry = RawEntry::from_bytes(&fs::read(source.files.path(&query)).unwrap()).unwrap();
        entry.fetched_at = "2026-01-20T12:00:00Z".into();
        fs::write(source.files.path(&query), entry.to_bytes()).unwrap();
        assert!(source.kept(&query).is_none());
        for _ in 0..2 {
            assert_eq!(source.get(query.clone()).unwrap().rows, [["sh.600000"]]);
            assert_eq!(source.requests(), asked + 1);
        }
        assert!(source.kept(&query).is_some());
        fs::remove_dir_all(&root).unwrap();
    }
}
