//! Committing versions.
//!
//! A commit writes every new file under tmp/, fsyncs it and renames it to its content-addressed name, then writes
//! versions/<id>.json the same way, and last replaces manifest.json: until that rename, readers see the old version.
//! A writer that ends before it (stopped, a full disk) takes back the files it made; one that dies leaves files no
//! version references, which the next writer removes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use serde_json::Value;

use crate::clean::{TMP, collect, collect_if_listed, version_ids};
use crate::date;
use crate::dtype::{Code, GridElement, code_bytes};
use crate::encode::{TableData, grid_bytes, sha256_hex};
use crate::error::{At, Error, Result, format_error};
use crate::fields::{self, FIELDS};
use crate::first_build::Parked;
use crate::lock::WriteLock;
use crate::name;
use crate::read::{MANIFEST, Matrix, SecuritiesDoc, Security, Store, read_manifest, read_version, version_path};
use crate::roles::Issue;
use crate::scope::{self, DataScope};
use crate::validate::hash_file;
use crate::version::{BlockEntry, CalendarInfo, FileEntry, GridEntry, Manifest, Reason, VERSION_FORMAT, VersionDoc};

/// The issues file of these rows: one JSON line each, as the Python writer puts them (compact, UTF-8 as is), in
/// strictly ascending (table, code, date, kind) order.
pub fn issue_lines(issues: &[Issue]) -> Result<Vec<u8>> {
    if let Some(pair) = issues.windows(2).find(|pair| pair[0].key() >= pair[1].key()) {
        return Err(Error::Invalid(format!(
            "issues out of order or repeated at {:?}",
            pair[1].key()
        )));
    }
    let mut bytes = Vec::new();
    for issue in issues {
        serde_json::to_writer(&mut bytes, issue).map_err(|e| Error::Invalid(e.to_string()))?;
        bytes.push(b'\n');
    }
    Ok(bytes)
}

/// What a commit records about the version besides its files.
#[derive(Clone, Debug, PartialEq)]
pub struct VersionMeta {
    pub reason: Reason,
    pub source: Value,
    pub derived: Value,
    /// The stocks the version holds bars for; None: the base version's, carried as Python's commit carries a manifest's
    /// keys (a first version without one holds every stock from its first day).
    pub scope: Option<DataScope>,
    /// The version's timestamp; None: now.
    pub created_at: Option<String>,
}

impl VersionMeta {
    pub fn new(reason: &str) -> VersionMeta {
        VersionMeta {
            reason: Reason {
                code: reason.into(),
                params: Value::Object(Default::default()),
            },
            source: Value::Null,
            derived: Value::Null,
            scope: None,
            created_at: None,
        }
    }
}

/// Where a test makes a commit stop, as if the process died there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Never,
    AfterFiles,
    AfterVersion,
    /// build.json is gone, manifest.json is not there yet.
    AfterBuildPlan,
}

/// The files a commit made that were not there before, deleted when dropped unless the commit is done.
#[derive(Debug, Default)]
pub(crate) struct Made(Vec<PathBuf>);

impl Made {
    /// The files stay.
    fn keep(&mut self) {
        self.0.clear();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // the version file, made last, goes first: no version is left without its files
        for path in self.0.iter().rev() {
            let _ = fs::remove_file(path); // one the system keeps: the next writer removes it
        }
    }
}

/// Whether the caller wants the write to stop.
struct Until(Box<dyn Fn() -> bool + Send>);

impl std::fmt::Debug for Until {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Until")
    }
}

/// The single writer of a data directory: holds the write lock from begin to commit (or drop).
#[derive(Debug)]
pub struct Writer {
    root: PathBuf,
    until: Until,
    /// Before the lock: what it takes back, it takes back under the lock.
    made: Made,
    _lock: WriteLock,
    manifest: Option<Manifest>,
    base: Option<VersionDoc>,
    calendar: Option<Vec<i32>>,
    codes: Option<Vec<String>>,
    files: BTreeMap<String, FileEntry>,
    grid: BTreeMap<String, GridEntry>,
}

impl Writer {
    /// Take the write lock of root (created if missing), or Error::Locked at once, and clean up what an interrupted
    /// commit left (nothing where an old version that stays does not read).
    pub fn begin(root: impl AsRef<Path>) -> Result<Writer> {
        Writer::begin_waiting(root, Duration::ZERO)
    }

    /// begin, waiting up to timeout for another writer to finish.
    pub fn begin_waiting(root: impl AsRef<Path>, timeout: Duration) -> Result<Writer> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).at(&root)?;
        let lock = WriteLock::acquire(&root, timeout)?;
        let manifest = read_manifest(&root)?;
        let base = manifest.as_ref().map(|m| read_version(&root, m.current)).transpose()?;
        collect_if_listed(&root, manifest.as_ref())?;
        Ok(Writer {
            root,
            until: Until(Box::new(|| false)),
            made: Made::default(),
            _lock: lock,
            manifest,
            base,
            calendar: None,
            codes: None,
            files: BTreeMap::new(),
            grid: BTreeMap::new(),
        })
    }

    /// Ask stopped before each data file: Error::Stopped once it says so.
    pub fn until(mut self, stopped: impl Fn() -> bool + Send + 'static) -> Writer {
        self.until = Until(Box::new(stopped));
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The current version the new one starts from; None before the first commit.
    pub fn base(&self) -> Option<&VersionDoc> {
        self.base.as_ref()
    }

    /// The current version, opened for reading (to carry its codes or unchanged files over).
    pub fn base_store(&self) -> Result<Option<Store>> {
        self.manifest
            .as_ref()
            .map(|m| Store::open_version(&self.root, m.current))
            .transpose()
    }

    /// The trading days, ascending, as days since 1970-01-01.
    pub fn put_calendar(&mut self, days: &[i32]) -> Result<()> {
        if let Some(i) = days.windows(2).position(|w| w[0] >= w[1]) {
            return Err(Error::Invalid(format!(
                "calendar is not strictly ascending at row {}",
                i + 1
            )));
        }
        let table = TableData::new(days.len()).column("date", days)?;
        self.put_table(fields::CALENDAR.role, &table)?;
        self.calendar = Some(days.to_vec());
        Ok(())
    }

    /// The code axis: the base version's codes in their columns, then any new ones.
    pub fn put_codes(&mut self, codes: &[String]) -> Result<()> {
        let mut bytes: Vec<Code> = Vec::with_capacity(codes.len());
        let mut seen = BTreeSet::new();
        for code in codes {
            bytes.push(code_bytes(code).ok_or_else(|| Error::Invalid(format!("{code:?} is not a code")))?);
            if !seen.insert(code.as_str()) {
                return Err(Error::Invalid(format!("{code} is twice on the code axis")));
            }
        }
        if let Some(store) = self.base_store()? {
            let old = store.codes();
            if codes.len() < old.len() || codes[..old.len()] != *old {
                return Err(Error::Invalid(
                    "the code axis only grows: the base version's codes must come first, in their columns".into(),
                ));
            }
        }
        let table = TableData::new(codes.len()).column("code", &bytes)?;
        self.put_table(fields::CODES.role, &table)?;
        self.codes = Some(codes.to_vec());
        Ok(())
    }

    /// meta/securities: one entry per code of the axis (put_codes first).
    pub fn put_securities(&mut self, securities: &[Option<Security>]) -> Result<()> {
        let codes = self
            .codes
            .as_ref()
            .ok_or_else(|| Error::Invalid("put_codes before put_securities".into()))?;
        if securities.len() != codes.len() {
            return Err(Error::Invalid(format!(
                "{} securities for {} codes",
                securities.len(),
                codes.len()
            )));
        }
        if let Some((i, s)) = securities
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.as_ref().filter(|s| s.code != codes[i]).map(|s| (i, s)))
        {
            return Err(Error::Invalid(format!(
                "security {} at column {i} of {}",
                s.code, codes[i]
            )));
        }
        let doc = SecuritiesDoc {
            format: VERSION_FORMAT,
            securities: securities.to_vec(),
        };
        let bytes = serde_json::to_vec(&doc).map_err(|e| Error::Invalid(e.to_string()))?;
        self.put_json(fields::SECURITIES, &bytes)
    }

    /// A table file of its role (axis/calendar and axis/codes through put_calendar and put_codes).
    pub fn put_table(&mut self, role: &str, table: &TableData) -> Result<()> {
        let spec = fields::table_spec(role).ok_or_else(|| Error::Invalid(format!("{role} is not a table")))?;
        if table.schema() != spec.columns {
            return Err(Error::Invalid(format!(
                "{role} has columns {:?}, not {:?}",
                table.schema(),
                spec.columns
            )));
        }
        let bytes = table.bytes();
        let sha = sha256_hex(&bytes);
        let path = fields::file_path(role, &sha);
        self.store(&path, &bytes)?;
        let entry = FileEntry {
            path,
            sha256: sha,
            bytes: bytes.len() as u64,
            rows: Some(table.rows() as u64),
        };
        self.files.insert(role.to_string(), entry);
        Ok(())
    }

    /// A JSON file: meta/securities or issues (JSON lines).
    pub fn put_json(&mut self, role: &str, bytes: &[u8]) -> Result<()> {
        if role != fields::SECURITIES && role != fields::ISSUES {
            return Err(Error::Invalid(format!("{role} is not a JSON file of the format")));
        }
        let sha = sha256_hex(bytes);
        let path = fields::file_path(role, &sha);
        self.store(&path, bytes)?;
        self.files.insert(
            role.to_string(),
            FileEntry {
                path,
                sha256: sha,
                bytes: bytes.len() as u64,
                rows: None,
            },
        );
        Ok(())
    }

    fn store(&mut self, rel: &str, bytes: &[u8]) -> Result<()> {
        store(&self.root, (&self.until, &mut self.made), rel, bytes)
    }

    /// issues: the rows as [`issue_lines`] writes them.
    pub fn put_issues(&mut self, issues: &[Issue]) -> Result<()> {
        self.put_json(fields::ISSUES, &issue_lines(issues)?)
    }

    /// A grid field over the whole calendar and code axis (put_calendar and put_codes first), split into one block per
    /// year, each as wide as its last column holding a value other than the fill.
    pub fn put_field<T: GridElement>(&mut self, name: &str, matrix: &Matrix<T>) -> Result<()> {
        let (calendar, codes) = self.shape::<T>(name)?;
        fits(name, matrix, (calendar.len(), codes))?;
        let years = year_ranges(&calendar).into_iter();
        let blocks = years.map(|(year, rows)| self.block(name, (year, calendar[rows.start]), matrix, rows));
        let blocks = blocks.collect::<Result<_>>()?;
        self.put_blocks::<T>(name, blocks);
        Ok(())
    }

    /// [`Writer::put_field`] with a matrix for each year, of that year's days. None: the base version's block of the
    /// same days, carried over as it is; only its hash is read, and Error::Format names a file that has changed.
    pub fn put_years<T: GridElement>(&mut self, name: &str, years: &[Option<&Matrix<T>>]) -> Result<()> {
        let (calendar, codes) = self.shape::<T>(name)?;
        let ranges = year_ranges(&calendar);
        if ranges.len() != years.len() {
            let message = format!("{name} has {} years, the calendar {}", years.len(), ranges.len());
            return Err(Error::Invalid(message));
        }
        let base = self.base_store()?;
        let (mut blocks, mut kept) = (Vec::new(), Vec::new());
        for ((year, rows), cells) in ranges.into_iter().zip(years) {
            blocks.push(match cells {
                Some(cells) => {
                    fits(name, cells, (rows.len(), codes))?;
                    self.block(name, (year, calendar[rows.start]), cells, 0..rows.len())?
                }
                None => {
                    let block = base.as_ref().and_then(|base| block_of(base, name, &calendar[rows]));
                    let block = block.ok_or_else(|| {
                        Error::Invalid(format!("the base version has no {name} of the days of {year}"))
                    })?;
                    kept.push(block.clone());
                    block
                }
            });
        }
        if (self.until.0)() {
            return Err(Error::Stopped);
        }
        unchanged(&self.root, &kept)?;
        self.put_blocks::<T>(name, blocks);
        Ok(())
    }

    /// The calendar and the number of codes a grid field name of T's type is put on.
    fn shape<T: GridElement>(&self, name: &str) -> Result<(Vec<i32>, usize)> {
        let spec = fields::spec(name).ok_or_else(|| Error::Invalid(format!("{name} is not a grid field")))?;
        if spec.dtype != T::DTYPE {
            return Err(Error::Invalid(format!(
                "{name} holds {}, not {}",
                spec.dtype.name(),
                T::DTYPE.name()
            )));
        }
        let calendar = self.calendar.clone();
        let codes = self.codes.as_ref().map(Vec::len);
        calendar
            .zip(codes)
            .ok_or_else(|| Error::Invalid(format!("put_calendar and put_codes before {name}")))
    }

    /// Store matrix's rows as the block of a year, whose first day is given.
    fn block<T: GridElement>(
        &mut self,
        name: &str,
        (year, first): (i32, i32),
        matrix: &Matrix<T>,
        rows: Range<usize>,
    ) -> Result<BlockEntry> {
        let fill = fields::spec(name).expect("a grid field").fill;
        let width = (0..matrix.cols())
            .rev()
            .find(|&c| matrix.column(c)[rows.clone()].iter().any(|v| !v.is_fill(fill)))
            .map_or(0, |c| c + 1);
        let mut data = Vec::with_capacity(rows.len() * width);
        for c in 0..width {
            data.extend_from_slice(&matrix.column(c)[rows.clone()]);
        }
        let bytes = grid_bytes(first, rows.len(), width, &data);
        let sha = sha256_hex(&bytes);
        let path = fields::block_path(name, year, &sha);
        self.store(&path, &bytes)?;
        Ok(BlockEntry {
            year,
            start: date::iso(first),
            rows: rows.len() as u64,
            cols: width as u64,
            path,
            sha256: sha,
            bytes: bytes.len() as u64,
        })
    }

    fn put_blocks<T: GridElement>(&mut self, name: &str, blocks: Vec<BlockEntry>) {
        let dtype = T::DTYPE.name().into();
        self.grid.insert(name.to_string(), GridEntry { dtype, blocks });
    }

    /// Carry a file role or a grid field over from the base version unchanged.
    pub fn keep(&mut self, key: &str) -> Result<()> {
        let base = self
            .base
            .as_ref()
            .ok_or_else(|| Error::Invalid("no base version to keep from".into()))?;
        if let Some(entry) = base.files.get(key) {
            let entry = entry.clone();
            if key == fields::CALENDAR.role || key == fields::CODES.role {
                let store = self
                    .base_store()?
                    .ok_or_else(|| Error::Invalid("no base version to keep from".into()))?;
                if key == fields::CALENDAR.role {
                    self.calendar = Some(store.calendar().to_vec());
                } else {
                    self.codes = Some(store.codes().to_vec());
                }
            }
            self.files.insert(key.into(), entry);
        } else if let Some(entry) = base.grid.get(key) {
            self.grid.insert(key.into(), entry.clone());
        } else {
            return Err(Error::Invalid(format!("the base version has no {key}")));
        }
        Ok(())
    }

    /// Make the new version current and the old current the previous one; the marks stay, then move on
    /// ([`crate::roles`]); a version left without a role goes (once no reader holds it).
    pub fn commit(self, meta: VersionMeta) -> Result<u64> {
        self.commit_until(meta, Stop::Never)
    }

    pub(crate) fn commit_until(mut self, meta: VersionMeta, stop: Stop) -> Result<u64> {
        let missing: Vec<&str> = [
            fields::CALENDAR.role,
            fields::CODES.role,
            fields::SECURITIES,
            fields::FACTORS.role,
        ]
        .into_iter()
        .chain([fields::MEMBERS.role, fields::INDEX_BARS.role, fields::ISSUES])
        .filter(|role| !self.files.contains_key(*role))
        .chain(
            FIELDS
                .iter()
                .map(|f| f.name)
                .filter(|name| !self.grid.contains_key(*name)),
        )
        .collect();
        if !missing.is_empty() {
            return Err(Error::Invalid(format!("the version lacks {missing:?}")));
        }
        // A kept calendar or axis is the base's; check the grids against what the version will hold.
        let days = self.files[fields::CALENDAR.role].rows.unwrap_or(0);
        let codes = self.files[fields::CODES.role].rows.unwrap_or(0);
        for (name, grid) in &self.grid {
            if grid.blocks.iter().map(|b| b.rows).sum::<u64>() != days || grid.blocks.iter().any(|b| b.cols > codes) {
                return Err(Error::Invalid(format!(
                    "grid {name} does not fit the calendar and code axis"
                )));
            }
        }
        let calendar = match &self.calendar {
            Some(found) => CalendarInfo {
                days,
                first: found.first().map(|&d| date::iso(d)),
                last: found.last().map(|&d| date::iso(d)),
            },
            None => self
                .base
                .as_ref()
                .map(|b| b.calendar.clone())
                .ok_or_else(|| Error::Invalid("no calendar".into()))?,
        };
        if stop == Stop::AfterFiles {
            self.made.keep();
            return Err(Error::Invalid("stopped after the files (test)".into()));
        }
        let id = next_id(&self.root, self.manifest.as_ref())?;
        let current = self.manifest.as_ref().map(|m| m.current);
        let scope = meta.scope.or_else(|| self.base.as_ref().and_then(|b| b.scope.clone()));
        if let Some(problem) = scope.as_ref().and_then(|s| scope::problems(s).into_iter().next()) {
            return Err(Error::Invalid(problem));
        }
        let created_at = meta.created_at.unwrap_or_else(date::utc_now);
        let name = name::next(&name::day(calendar.last.as_deref(), &created_at), &names(&self.root)?);
        if name::parts(&name).is_none() {
            return Err(Error::Invalid(format!("{name:?} is no version name (YYYYMMDD.N)")));
        }
        let doc = VersionDoc {
            format: VERSION_FORMAT,
            id,
            name,
            parent: current,
            created_at,
            reason: meta.reason,
            source: meta.source,
            derived: meta.derived,
            scope,
            calendar,
            codes,
            files: self.files,
            grid: self.grid,
        };
        let mut text = serde_json::to_vec_pretty(&doc).map_err(|e| Error::Invalid(e.to_string()))?;
        text.push(b'\n');
        self.made.0.push(version_path(&self.root, id));
        write_atomic(&self.root, &version_path(&self.root, id), &text)?;
        if stop == Stop::AfterVersion {
            self.made.keep();
            return Err(Error::Invalid("stopped after the version file (test)".into()));
        }
        if stop == Stop::AfterBuildPlan {
            Parked::take(&self.root);
            self.made.keep();
            return Err(Error::Invalid("stopped after build.json (test)".into()));
        }
        // The marks carry over; then the roles move on.
        let manifest = Manifest {
            marks: self.manifest.as_ref().map(|m| m.marks.clone()).unwrap_or_default(),
            ruled_out: self.manifest.as_ref().map(|m| m.ruled_out.clone()).unwrap_or_default(),
            last_id: id,
            ..Manifest::new(id, current)
        };
        let manifest = make_current(&self.root, manifest, &doc, &mut self.made)?;
        // The version is committed: a clean-up that fails now (a file it cannot read or list) leaves files behind
        // for the next writer, not a failed commit.
        let _ = collect(&self.root, Some(&manifest));
        Ok(id)
    }
}

/// Replace root's manifest.json, which makes doc's version, whose file is written, the current one: the one moment that
/// commits it. The roles move on first, as the version and the time of its commit say (a candidate a new error-level
/// issue rules out goes; one old enough becomes the reliable version). A first build's build.json goes before: a crash
/// in between leaves a whole version 1, which [`crate::finish_first`] makes current. The manifest written.
///
/// On an error made's files are for its owner to take back, unless the version may be current.
pub(crate) fn make_current(root: &Path, manifest: Manifest, doc: &VersionDoc, made: &mut Made) -> Result<Manifest> {
    let now = date::parse_timestamp(&doc.created_at).unwrap_or_else(date::now_seconds);
    let mut moved = manifest.clone();
    let manifest = match crate::roles::step(root, &mut moved, now) {
        Ok(_) => moved,
        Err(_) => manifest,
    };
    let plan = Parked::take(root);
    if let Err(error) = write_manifest(root, &manifest) {
        // A network drive may refuse a rename it has done: the files are taken back only where that is ruled out.
        match read_manifest(root) {
            Ok(found) if found.as_ref().map(|m| m.current) != Some(doc.id) => {
                plan.put_back(root);
                return Err(error);
            }
            Ok(_) => {}
            Err(_) => {
                made.keep();
                return Err(error);
            }
        }
    }
    made.keep();
    Ok(manifest)
}

/// An error where matrix has not shape's days and codes.
fn fits<T: Copy>(name: &str, matrix: &Matrix<T>, (days, codes): (usize, usize)) -> Result<()> {
    if (matrix.rows(), matrix.cols()) == (days, codes) {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{name} is {} × {}, the calendar and axis {days} × {codes}",
        matrix.rows(),
        matrix.cols(),
    )))
}

/// store's block of a field over days, a calendar year's; None where the year has other days there.
fn block_of(store: &Store, name: &str, days: &[i32]) -> Option<BlockEntry> {
    let first = date::iso(*days.first()?);
    let block = store.doc().grid.get(name)?.blocks.iter().find(|b| b.start == first)?;
    let from = store.calendar().binary_search(&days[0]).ok()?;
    let held = store.calendar().get(from..from + block.rows as usize)?;
    (held == days).then(|| block.clone())
}

/// An error for the first of blocks whose file is gone or not what was written.
fn unchanged(root: &Path, blocks: &[BlockEntry]) -> Result<()> {
    let checked = blocks.par_iter().map(|block| {
        let path = root.join(&block.path);
        match hash_file(&path).at(&path)? == block.sha256 {
            true => Ok(()),
            false => Err(format_error(&path, "changed since it was written")),
        }
    });
    checked.collect::<Vec<_>>().into_iter().collect()
}

/// The rows of each calendar year, in order.
pub fn year_ranges(calendar: &[i32]) -> Vec<(i32, std::ops::Range<usize>)> {
    let mut out: Vec<(i32, std::ops::Range<usize>)> = Vec::new();
    for (row, &day) in calendar.iter().enumerate() {
        let year = date::year_of(day);
        match out.last_mut() {
            Some((y, rows)) if *y == year => rows.end = row + 1,
            _ => out.push((year, row..row + 1)),
        }
    }
    out
}

/// The names of the versions on disk: the kept ones and those a reader still holds. One that does not read has none, so
/// a new version may take its name.
fn names(root: &Path) -> Result<Vec<String>> {
    let docs = version_ids(root)?
        .into_iter()
        .filter_map(|id| read_version(root, id).ok());
    Ok(docs.map(|doc| doc.name).collect())
}

/// One past every id a version file or the manifest has used, dropped versions' included (last_id).
fn next_id(root: &Path, manifest: Option<&Manifest>) -> Result<u64> {
    let found = version_ids(root)?
        .into_iter()
        .chain(manifest.iter().flat_map(|m| m.kept().into_iter().chain([m.last_id])));
    Ok(found.max().map_or(1, |m| m + 1))
}

pub(crate) fn write_manifest(root: &Path, manifest: &Manifest) -> Result<()> {
    let mut text = serde_json::to_vec_pretty(manifest).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push(b'\n');
    write_atomic(root, &root.join(MANIFEST), &text)
}

/// A content-addressed data file at rel: written unless it is already there with these bytes, or in this size where it
/// does not read now: Windows replaces no file another program has open. One of that name is not the writer's, whatever
/// is in it.
fn store(root: &Path, (until, made): (&Until, &mut Made), rel: &str, bytes: &[u8]) -> Result<()> {
    if (until.0)() {
        return Err(Error::Stopped);
    }
    let path = root.join(rel);
    let same_size = fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64);
    if same_size && fs::read(&path).map_or(true, |found| found == bytes) {
        return Ok(());
    }
    let new = fs::symlink_metadata(&path).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    write_atomic(root, &path, bytes)?;
    if new {
        made.0.push(path);
    }
    Ok(())
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write bytes to a new file in tmp/, fsync it and rename it to path (replacing what is there). It is written once it has
/// its name: that path's folder is not fsynced (some network drives cannot) takes nothing back.
pub(crate) fn write_atomic(root: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp_dir = root.join(TMP);
    fs::create_dir_all(&tmp_dir).at(&tmp_dir)?;
    let parent = path.parent().ok_or_else(|| format_error(path, "has no folder"))?;
    fs::create_dir_all(parent).at(parent)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = tmp_dir.join(format!("{}-{n}-{nanos}.tmp", std::process::id()));
    let result = (|| {
        let mut file = File::create(&tmp).at(&tmp)?;
        file.write_all(bytes).at(&tmp)?;
        file.sync_all().at(&tmp)?;
        drop(file);
        rename(&tmp, path).at(path)
    })();
    match result {
        Ok(()) => drop(sync_dir(parent)),
        Err(_) => drop(fs::remove_file(&tmp)),
    }
    result
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some((name, done)) = crate::tests::REFUSED.get()
        && to.ends_with(name)
    {
        if done {
            fs::rename(from, to)?;
        }
        return Err(std::io::Error::other("a rename that is refused"));
    }
    fs::rename(from, to)
}

/// fsync a folder so a rename in it survives a crash; Windows cannot open folders this way and needs none.
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if crate::tests::NO_SYNC.get() {
        return Err(std::io::Error::other("a folder that cannot be synced"));
    }
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}
