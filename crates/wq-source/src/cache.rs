//! The raw response cache: each query's replies kept as received, one file per request, under
//! `<data directory>/raw/baostock/`. A request already on disk is answered from its file instead of BaoStock. The
//! cache can be deleted at any time.
//!
//! A file holds the replies exactly as they came over the wire (compressed pages stay compressed), so reading one
//! goes through the same parser as a live reply. The same format serves as a recording of BaoStock's answers for the
//! replay tests. Layout:
//!
//! ```text
//! wq-source raw 1\n
//! {"method": ..., "params": [[name, value], ...], "label": ..., "fetched_at": ..., "client_version": ...,
//!  "outcome": "ok", "frames": [<bytes of reply 1>, <bytes of reply 2>, ...]}\n
//! <reply 1><reply 2>...
//! ```
//!
//! Files are written in `tmp/`, synced and renamed, so a file that exists is complete; a cancelled or failed query
//! leaves nothing behind, a process that dies a file in `tmp/` for [`RawCache::sweep`].

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::client::Session;
use crate::clock::utc_now;
use crate::error::{Error, Result};
use crate::protocol::CLIENT_VERSION;
use crate::query::Query;
use crate::reply::table_from_frames;
use crate::table::Table;

const MAGIC: &str = "wq-source raw 1";
const TMP: &str = "tmp";
/// Of an answer's file.
const EXTENSION: &str = "bsr";
/// The age of a temporary file that nobody writes any more.
const LEFT: Duration = Duration::from_secs(3600);

/// What a fetch through the cache does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchOptions {
    /// Ask BaoStock even if the file exists, and replace it (the Python version's `force`, for lists that change
    /// such as query_stock_basic and query_trade_dates).
    pub refresh: bool,
    /// Keep an answer without rows. Off: an empty answer is returned but not written (a day BaoStock has not
    /// published yet must be asked again later).
    pub keep_empty: bool,
}

/// One file of the cache: the request, when it was made, and the replies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    pub method: String,
    pub params: Vec<(String, String)>,
    pub fetched_at: String,
    pub client_version: String,
    /// `ok`, or (in recordings only) the error the replies amounted to.
    pub outcome: String,
    pub frames: Vec<Vec<u8>>,
}

impl RawEntry {
    pub fn new(query: &Query, frames: Vec<Vec<u8>>, outcome: &str) -> RawEntry {
        RawEntry {
            method: query.method().to_string(),
            params: query
                .params()
                .into_iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            fetched_at: utc_now(),
            client_version: CLIENT_VERSION.to_string(),
            outcome: outcome.to_string(),
            frames,
        }
    }

    pub fn query(&self) -> Result<Query> {
        Query::from_parts(&self.method, &self.params)
    }

    /// The table the replies make, parsed now.
    pub fn table(&self) -> Result<Table> {
        table_from_frames(&self.query()?, &self.frames)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let params: Vec<Value> = self.params.iter().map(|(name, value)| json!([name, value])).collect();
        let label = self.query().map(|q| q.label()).unwrap_or_else(|_| self.method.clone());
        let header = json!({
            "method": self.method,
            "params": params,
            "label": label,
            "fetched_at": self.fetched_at,
            "client_version": self.client_version,
            "outcome": self.outcome,
            "frames": self.frames.iter().map(Vec::len).collect::<Vec<_>>(),
        });
        let mut bytes = format!("{MAGIC}\n{header}\n").into_bytes();
        for frame in &self.frames {
            bytes.extend_from_slice(frame);
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> std::result::Result<RawEntry, String> {
        let magic_end = bytes.iter().position(|&b| b == b'\n').ok_or("no format line")?;
        if &bytes[..magic_end] != MAGIC.as_bytes() {
            return Err(format!("not a {MAGIC} file"));
        }
        let rest = &bytes[magic_end + 1..];
        let header_end = rest.iter().position(|&b| b == b'\n').ok_or("no header line")?;
        let header: Value = serde_json::from_slice(&rest[..header_end]).map_err(|e| format!("header: {e}"))?;
        let text = |name: &str| {
            header
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or(format!("no {name}"))
        };
        let params = header
            .get("params")
            .and_then(Value::as_array)
            .ok_or("no params")?
            .iter()
            .map(|pair| match pair.as_array().map(Vec::as_slice) {
                Some([Value::String(name), Value::String(value)]) => Ok((name.clone(), value.clone())),
                _ => Err(format!("param {pair}")),
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let lengths: Vec<usize> = header
            .get("frames")
            .and_then(Value::as_array)
            .ok_or("no frames")?
            .iter()
            .map(|n| n.as_u64().map(|n| n as usize).ok_or(format!("frame length {n}")))
            .collect::<std::result::Result<_, _>>()?;
        let mut body = &rest[header_end + 1..];
        let mut frames = Vec::with_capacity(lengths.len());
        for length in lengths {
            if body.len() < length {
                return Err("replies are cut short".into());
            }
            let (frame, more) = body.split_at(length);
            frames.push(frame.to_vec());
            body = more;
        }
        if !body.is_empty() {
            return Err(format!("{} bytes after the last reply", body.len()));
        }
        Ok(RawEntry {
            method: text("method")?,
            params,
            fetched_at: text("fetched_at")?,
            client_version: text("client_version")?,
            outcome: text("outcome")?,
            frames,
        })
    }
}

/// The cache under a directory chosen by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCache {
    root: PathBuf,
}

impl RawCache {
    /// A cache rooted at `root` itself.
    pub fn new(root: impl Into<PathBuf>) -> RawCache {
        RawCache { root: root.into() }
    }

    /// The cache of a data directory: `<dir>/raw/baostock`.
    pub fn in_data_dir(dir: impl AsRef<Path>) -> RawCache {
        RawCache::new(dir.as_ref().join("raw").join("baostock"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where a query's file goes, relative to the root (the query must pass `Query::check`).
    ///
    /// ```text
    /// meta/trade_dates/<start>_<end>.bsr
    /// meta/stock_basic/all.bsr                       or <code>.bsr, with _n<crc32 of the name> for a name
    /// all_stock/<YYYY>/<day>.bsr
    /// history/<code>/<start>_<end>_<frequency>_<adjustflag>_<crc32 of the fields>.bsr
    /// daily/<YYYY>/<date>.bsr                        query_daily_history_k_AStock
    /// adjust_factor/<code>/<start>_<end>.bsr
    /// daily_factor/<YYYY>/<date>.bsr                 query_daily_adjust_factor
    /// members/hs300/<date>.bsr, members/zz500/<date>.bsr   (latest.bsr without a date)
    /// ```
    pub fn relative_path(query: &Query) -> PathBuf {
        let year = |date: &str| date.get(..4).unwrap_or_default().to_string();
        let hash = |text: &str| format!("{:08x}", crc32fast::hash(text.as_bytes()));
        let parts: Vec<String> = match query {
            Query::TradeDates { start_date, end_date } => {
                vec!["meta".into(), "trade_dates".into(), format!("{start_date}_{end_date}")]
            }
            Query::StockBasic { code, code_name } => {
                let mut name = if code.is_empty() {
                    "all".to_string()
                } else {
                    code.clone()
                };
                if !code_name.is_empty() {
                    name += &format!("_n{}", hash(code_name));
                }
                vec!["meta".into(), "stock_basic".into(), name]
            }
            Query::AllStock { day } => vec!["all_stock".into(), year(day), day.clone()],
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                frequency,
                adjustflag,
            } => vec![
                "history".into(),
                code.clone(),
                format!("{start_date}_{end_date}_{frequency}_{adjustflag}_{}", hash(fields)),
            ],
            Query::DailyHistoryKAStock { date } => vec!["daily".into(), year(date), date.clone()],
            Query::AdjustFactor {
                code,
                start_date,
                end_date,
            } => {
                vec!["adjust_factor".into(), code.clone(), format!("{start_date}_{end_date}")]
            }
            Query::DailyAdjustFactor { date } => vec!["daily_factor".into(), year(date), date.clone()],
            Query::Hs300Stocks { date } | Query::Zz500Stocks { date } => {
                let index = if matches!(query, Query::Hs300Stocks { .. }) {
                    "hs300"
                } else {
                    "zz500"
                };
                let name = if date.is_empty() {
                    "latest".to_string()
                } else {
                    date.clone()
                };
                vec!["members".into(), index.into(), name]
            }
        };
        // Appended, not set as an extension: a name like sh.600000 has a dot of its own.
        let (name, dirs) = parts.split_last().expect("every query has a file name");
        dirs.iter()
            .map(String::as_str)
            .chain([format!("{name}.{EXTENSION}").as_str()])
            .collect()
    }

    /// The file of a query, under the root.
    pub fn path(&self, query: &Query) -> PathBuf {
        self.root.join(RawCache::relative_path(query))
    }

    /// Whether a query's file exists, whatever is in it.
    pub fn has(&self, query: &Query) -> bool {
        self.path(query).is_file()
    }

    /// Whether a query's file is there and not empty. It is not opened, for one who asks of thousands: its name says
    /// what it answers, and it had that name only once it was whole.
    pub fn is_filled(&self, query: &Query) -> bool {
        fs::metadata(self.path(query)).is_ok_and(|found| found.is_file() && found.len() > 0)
    }

    /// When a query's file was asked for, as [`RawEntry::fetched_at`]; None without one that says so. Its replies are
    /// not read.
    pub fn fetched_at(&self, query: &Query) -> Option<String> {
        let file = BufReader::new(fs::File::open(self.path(query)).ok()?);
        let header: Value = serde_json::from_str(&file.lines().nth(1)?.ok()?).ok()?;
        Some(header.get("fetched_at")?.as_str()?.into())
    }

    /// The days up to which a query about a stock has its file, from its own first day on and with its own fields: the
    /// ends of the ranges asked for as the data grew. The last comes first.
    pub fn ends(&self, query: &Query) -> Vec<String> {
        let path = self.path(query);
        let names = path.parent().and_then(|folder| fs::read_dir(folder).ok());
        let end_of = |name: String| {
            let end = name.split('_').nth(1)?.get(..10)?.to_string();
            let path = RawCache::relative_path(&query.until(&end)?);
            (path.file_name()? == name.as_str()).then_some(end)
        };
        let mut ends: Vec<String> = names
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| end_of(entry.file_name().into_string().ok()?))
            .collect();
        ends.sort_unstable_by(|a, b| b.cmp(a));
        ends
    }

    /// Whether there is any answer's file.
    pub fn has_answers(&self) -> bool {
        fn within(folder: &Path) -> bool {
            fs::read_dir(folder).is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let path = entry.path();
                    path.extension().is_some_and(|found| found == EXTENSION) || within(&path)
                })
            })
        }
        within(&self.root)
    }

    /// The cached answer of a query, if its file exists. A file made for another request is an error.
    pub fn get(&self, query: &Query) -> Result<Option<Table>> {
        query.check()?;
        let path = self.path(query);
        let Some(entry) = self.read(&path)? else {
            return Ok(None);
        };
        if entry.query().ok().as_ref() != Some(query) {
            return Err(Error::cache(
                &path,
                format!("holds {}, not {}", entry.method, query.label()),
            ));
        }
        entry.table().map(Some).map_err(|e| Error::cache(&path, e))
    }

    /// Writes a query's replies to its file, replacing any; the path written.
    pub fn put(&self, query: &Query, frames: &[Vec<u8>]) -> Result<PathBuf> {
        query.check()?;
        let path = self.path(query);
        let bytes = RawEntry::new(query, frames.to_vec(), "ok").to_bytes();
        write_atomic(&self.root.join(TMP), &path, &bytes)?;
        Ok(path)
    }

    /// Deletes a query's file, if there is one: its answer is asked for again.
    pub fn forget(&self, query: &Query) -> Result<()> {
        let path = self.path(query);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::file(&path, &e)),
            _ => Ok(()),
        }
    }

    /// Deletes the files processes that died were writing: a live one has its own there for a moment only.
    pub fn sweep(&self) {
        let entries = fs::read_dir(self.root.join(TMP)).into_iter().flatten().flatten();
        for entry in entries {
            let written = entry.metadata().and_then(|found| found.modified());
            if written.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFT)) {
                let _ = fs::remove_file(entry.path()); // one the system keeps harms nothing
            }
        }
    }

    /// A query's answer from its file, or from BaoStock (then written to the file, and `on_page` told of the rows so
    /// far) when there is none that reads or when `options.refresh`.
    pub fn fetch(
        &self,
        session: &mut Session,
        query: &Query,
        options: FetchOptions,
        on_page: &mut dyn FnMut(usize),
    ) -> Result<Table> {
        if !options.refresh
            && let Ok(Some(table)) = self.get(query)
        {
            return Ok(table);
        }
        let fetched = session.fetch(query, on_page)?;
        if options.keep_empty || !fetched.table.is_empty() {
            self.put(query, &fetched.frames)?;
        }
        Ok(fetched.table)
    }

    /// The entry in a file; None if there is no file.
    pub fn read(&self, path: &Path) -> Result<Option<RawEntry>> {
        match fs::read(path) {
            Ok(bytes) => RawEntry::from_bytes(&bytes)
                .map(Some)
                .map_err(|e| Error::cache(path, e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::file(path, &e)),
        }
    }
}

static TEMP: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a file in the folder `tmp`, syncs it and renames it over `path`.
pub fn write_atomic(tmp: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| Error::cache(path, "no parent directory"))?;
    for folder in [dir, tmp] {
        fs::create_dir_all(folder).map_err(|e| Error::file(folder, &e))?;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("raw");
    let temp = tmp.join(format!(
        "{name}.{}.{}.tmp",
        std::process::id(),
        TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    // some network drives cannot sync a folder: the file is there all the same
    #[cfg(unix)]
    let _ = fs::File::open(dir).and_then(|dir| dir.sync_all());
    written.map_err(|e| {
        let _ = fs::remove_file(&temp);
        Error::file(path, &e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_round_trip() {
        let query = Query::daily_snapshot("2024-03-01");
        let entry = RawEntry::new(&query, vec![b"abc".to_vec(), Vec::new(), b"\n\x01".to_vec()], "ok");
        let bytes = entry.to_bytes();
        assert_eq!(RawEntry::from_bytes(&bytes).unwrap(), entry);
        assert!(RawEntry::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        let mut longer = bytes.clone();
        longer.push(b'x');
        assert!(RawEntry::from_bytes(&longer).is_err());
        assert!(RawEntry::from_bytes(b"something else\n{}\n").is_err());
    }

    #[test]
    fn a_file_forgotten_and_what_a_dead_process_left_are_gone() {
        let root = std::env::temp_dir().join(format!("wq-raw-sweep-{}", std::process::id()));
        let (cache, query) = (RawCache::new(&root), Query::daily_snapshot("2024-03-01"));
        cache.forget(&query).unwrap(); // there is none
        let path = cache.put(&query, &[b"abc".to_vec()]).unwrap();
        let [left, written] = ["1.0", "2.0"].map(|name| root.join(TMP).join(format!("2024-03-01.bsr.{name}.tmp")));
        for file in [&left, &written] {
            fs::write(file, b"half").unwrap();
        }
        let before = std::time::SystemTime::now() - 2 * LEFT;
        let file = fs::File::options().write(true).open(&left).unwrap();
        file.set_modified(before).unwrap();
        drop(file);
        cache.sweep();
        assert!(path.is_file() && written.exists() && !left.exists());
        cache.forget(&query).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn answers_are_found_whatever_is_in_them() {
        let root = std::env::temp_dir().join(format!("wq-raw-has-{}", std::process::id()));
        let (cache, query) = (RawCache::new(&root), Query::daily_snapshot("2024-03-01"));
        assert!(!cache.has_answers());
        fs::create_dir_all(root.join("daily/2024")).unwrap();
        fs::write(root.join("daily/2024/2024-03-01.parquet"), b"Python's").unwrap();
        assert!(!cache.has_answers() && !cache.has(&query));
        fs::write(cache.path(&query), b"half").unwrap();
        assert!(cache.has_answers() && cache.has(&query));
        assert!(!cache.has(&Query::daily_snapshot("2024-03-04")));
        fs::remove_dir_all(&root).unwrap();
    }

    /// A file without a byte is what a power failure can leave of one just renamed.
    #[test]
    fn a_file_says_when_it_was_asked_for_whatever_its_replies_are() {
        let root = std::env::temp_dir().join(format!("wq-raw-asked-{}", std::process::id()));
        let (cache, query) = (RawCache::new(&root), Query::daily_snapshot("2024-03-01"));
        let mut entry = RawEntry::new(&query, vec![vec![0xff, 0xfe, b'\n']], "ok");
        entry.fetched_at = "2024-03-01T10:00:00Z".into();
        fs::create_dir_all(cache.path(&query).parent().unwrap()).unwrap();
        fs::write(cache.path(&query), entry.to_bytes()).unwrap();
        assert_eq!(cache.fetched_at(&query).as_deref(), Some("2024-03-01T10:00:00Z"));
        fs::write(cache.path(&query), b"wq-source raw 1\n").unwrap();
        assert_eq!(cache.fetched_at(&query), None);
        assert_eq!(cache.fetched_at(&Query::daily_snapshot("2024-03-04")), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_is_filled_with_any_byte() {
        let root = std::env::temp_dir().join(format!("wq-raw-filled-{}", std::process::id()));
        let (cache, query) = (RawCache::new(&root), Query::daily_snapshot("2024-03-01"));
        assert!(!cache.is_filled(&query));
        let path = cache.put(&query, &[b"abc\n".to_vec()]).unwrap();
        assert!(cache.is_filled(&query));
        assert!(!cache.is_filled(&Query::daily_snapshot("2024-03-04")), "another day's");
        fs::write(&path, b"").unwrap();
        assert!(!cache.is_filled(&query));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_ends_of_the_ranges_asked_for_of_a_stock_are_those_of_the_same_first_day_and_fields() {
        let root = std::env::temp_dir().join(format!("wq-raw-ends-{}", std::process::id()));
        let cache = RawCache::new(&root);
        let bars = |code: &str, fields: &str, first: &str, last: &str| Query::daily_bars(code, fields, first, last);
        let factors = |last: &str| Query::adjust_factor("sh.600000", "1990-12-19", last);
        for query in [
            bars("sh.600000", "date,close", "2020-01-01", "2024-03-01"),
            bars("sh.600000", "date,close", "2020-01-01", "2024-12-31"),
            bars("sh.600000", "date,open", "2020-01-01", "2024-06-28"),
            bars("sh.600000", "date,close", "2019-01-01", "2024-06-27"),
            bars("sh.600001", "date,close", "2020-01-01", "2024-06-26"),
            factors("2024-05-31"),
            Query::daily_snapshot("2024-03-04"),
        ] {
            cache.put(&query, &[b"abc".to_vec()]).unwrap();
        }
        let asked = bars("sh.600000", "date,close", "2020-01-01", "2023-01-01");
        fs::write(cache.path(&asked).with_file_name("notes.txt"), b"").unwrap();
        assert_eq!(cache.ends(&asked), ["2024-12-31", "2024-03-01"]);
        assert_eq!(cache.ends(&factors("2026-01-05")), ["2024-05-31"]);
        assert_eq!(
            cache.ends(&bars("sh.600002", "date,close", "2020-01-01", "2023-01-01")),
            [""; 0]
        );
        assert_eq!(cache.ends(&Query::daily_snapshot("2024-03-05")), [""; 0]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn paths() {
        let fields = "date,code,open";
        let cases = [
            (
                Query::trade_dates("2024-01-01", "2024-12-31"),
                "meta/trade_dates/2024-01-01_2024-12-31.bsr",
            ),
            (Query::stock_basic(), "meta/stock_basic/all.bsr"),
            (Query::daily_snapshot("2024-03-01"), "daily/2024/2024-03-01.bsr"),
            (
                Query::daily_adjust_factor("2024-03-01"),
                "daily_factor/2024/2024-03-01.bsr",
            ),
            (
                Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11"),
                "adjust_factor/sh.600000/1990-12-19_2026-12-11.bsr",
            ),
            (Query::hs300_stocks(""), "members/hs300/latest.bsr"),
            (Query::zz500_stocks("2024-03-01"), "members/zz500/2024-03-01.bsr"),
            (Query::all_stock("2024-03-01"), "all_stock/2024/2024-03-01.bsr"),
            (
                Query::StockBasic {
                    code: "sh.600000".into(),
                    code_name: String::new(),
                },
                "meta/stock_basic/sh.600000.bsr",
            ),
        ];
        for (query, expected) in cases {
            let expected: PathBuf = expected.split('/').collect();
            assert_eq!(RawCache::relative_path(&query), expected);
        }
        let bars = RawCache::relative_path(&Query::daily_bars("sh.600000", fields, "2024-01-01", "2024-12-31"));
        let name = bars.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("2024-01-01_2024-12-31_d_3_") && name.ends_with(".bsr"));
        let other = RawCache::relative_path(&Query::daily_bars("sh.600000", "date,code", "2024-01-01", "2024-12-31"));
        assert_ne!(bars, other);
        assert_eq!(
            RawCache::in_data_dir("/d").root(),
            Path::new("/d").join("raw").join("baostock")
        );
    }
}
