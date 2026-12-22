//! Committing versions, rolling back, and removing what no kept version needs.
//!
//! A commit writes every new file under tmp/, fsyncs it and renames it to its content-addressed name, then writes
//! versions/<id>.json the same way, and last replaces manifest.json: until that rename, readers see the old version,
//! and a commit that stops anywhere before it leaves only files no version references, which the next writer removes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::date;
use crate::dtype::{Code, GridElement, code_bytes};
use crate::encode::{TableData, grid_bytes, sha256_hex};
use crate::error::{At, Error, Result, format_error};
use crate::fields::{self, FIELDS};
use crate::lock::{WriteLock, reader_path, try_unread};
use crate::name;
use crate::read::{
    MANIFEST, Matrix, SecuritiesDoc, Security, Store, VERSIONS, read_manifest, read_version, version_path,
};
use crate::roles::Issue;
use crate::scope::{self, DataScope};
use crate::version::{BlockEntry, CalendarInfo, FileEntry, GridEntry, Manifest, Reason, VERSION_FORMAT, VersionDoc};

pub(crate) const TMP: &str = "tmp";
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

/// The folders data files live in; garbage collection looks only here.
pub(crate) const DATA_DIRS: [&str; 4] = ["axis", "grid", "meta", "issues"];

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
}

/// The single writer of a data directory: holds the write lock from begin to commit (or drop).
#[derive(Debug)]
pub struct Writer {
    root: PathBuf,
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
    /// commit left.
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
        collect(&root, manifest.as_ref())?;
        Ok(Writer {
            root,
            _lock: lock,
            manifest,
            base,
            calendar: None,
            codes: None,
            files: BTreeMap::new(),
            grid: BTreeMap::new(),
        })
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
        store_file(&self.root, &path, &bytes)?;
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
        store_file(&self.root, &path, bytes)?;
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

    /// issues: the rows as [`issue_lines`] writes them.
    pub fn put_issues(&mut self, issues: &[Issue]) -> Result<()> {
        self.put_json(fields::ISSUES, &issue_lines(issues)?)
    }

    /// A grid field over the whole calendar and code axis (put_calendar and put_codes first), split into one block per
    /// year, each as wide as its last column holding a value other than the fill.
    pub fn put_field<T: GridElement>(&mut self, name: &str, matrix: &Matrix<T>) -> Result<()> {
        let spec = fields::spec(name).ok_or_else(|| Error::Invalid(format!("{name} is not a grid field")))?;
        if spec.dtype != T::DTYPE {
            return Err(Error::Invalid(format!(
                "{name} holds {}, not {}",
                spec.dtype.name(),
                T::DTYPE.name()
            )));
        }
        let calendar = self
            .calendar
            .as_ref()
            .ok_or_else(|| Error::Invalid("put_calendar before put_field".into()))?;
        let codes = self
            .codes
            .as_ref()
            .ok_or_else(|| Error::Invalid("put_codes before put_field".into()))?;
        if matrix.rows() != calendar.len() || matrix.cols() != codes.len() {
            return Err(Error::Invalid(format!(
                "{name} is {} × {}, the calendar and axis {} × {}",
                matrix.rows(),
                matrix.cols(),
                calendar.len(),
                codes.len()
            )));
        }
        let mut blocks = Vec::new();
        for (year, rows) in year_ranges(calendar) {
            let width = (0..matrix.cols())
                .rev()
                .find(|&c| matrix.column(c)[rows.clone()].iter().any(|v| !v.is_fill(spec.fill)))
                .map_or(0, |c| c + 1);
            let mut data = Vec::with_capacity(rows.len() * width);
            for c in 0..width {
                data.extend_from_slice(&matrix.column(c)[rows.clone()]);
            }
            let bytes = grid_bytes(calendar[rows.start], rows.len(), width, &data);
            let sha = sha256_hex(&bytes);
            let path = fields::block_path(name, year, &sha);
            store_file(&self.root, &path, &bytes)?;
            blocks.push(BlockEntry {
                year,
                start: date::iso(calendar[rows.start]),
                rows: rows.len() as u64,
                cols: width as u64,
                path,
                sha256: sha,
                bytes: bytes.len() as u64,
            });
        }
        self.grid.insert(
            name.to_string(),
            GridEntry {
                dtype: spec.dtype.name().into(),
                blocks,
            },
        );
        Ok(())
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

    pub(crate) fn commit_until(self, meta: VersionMeta, stop: Stop) -> Result<u64> {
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
        write_atomic(&self.root, &version_path(&self.root, id), &text)?;
        if stop == Stop::AfterVersion {
            return Err(Error::Invalid("stopped after the version file (test)".into()));
        }
        // The marks carry over; then the roles move on as the new version and the time of its commit say (a
        // candidate a new error-level issue rules out goes; one old enough becomes the reliable version).
        let mut manifest = Manifest {
            marks: self.manifest.as_ref().map(|m| m.marks.clone()).unwrap_or_default(),
            ruled_out: self.manifest.as_ref().map(|m| m.ruled_out.clone()).unwrap_or_default(),
            last_id: id,
            ..Manifest::new(id, current)
        };
        let now = date::parse_timestamp(&doc.created_at).unwrap_or_else(date::now_seconds);
        let mut moved = manifest.clone();
        if crate::roles::step(&self.root, &mut moved, now).is_ok() {
            manifest = moved;
        }
        write_manifest(&self.root, &manifest)?;
        // The version is committed: a clean-up that fails now (a file it cannot read or list) leaves files behind
        // for the next writer, not a failed commit.
        let _ = collect(&self.root, Some(&manifest));
        Ok(id)
    }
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

/// What garbage collection removed and what it had to leave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    pub versions: Vec<u64>,
    pub files: Vec<String>,
    /// Versions no longer kept that a reader still holds; their files stay until it lets go.
    pub held: Vec<u64>,
    /// Files the system would not delete (Windows: still mapped).
    pub busy: Vec<String>,
}

/// Remove, under the write lock, what no kept or still-read version needs.
pub fn gc(root: impl AsRef<Path>) -> Result<Collected> {
    let root = root.as_ref();
    let _lock = WriteLock::acquire(root, Duration::ZERO)?;
    let manifest = read_manifest(root)?;
    collect(root, manifest.as_ref())
}

/// Garbage collection; the caller holds the write lock. Versions no role of the manifest keeps (current, previous,
/// the marked ones) are dropped once no reader holds them, with their check records; data files no remaining version
/// references, and leftover temporary files, go.
pub(crate) fn collect(root: &Path, manifest: Option<&Manifest>) -> Result<Collected> {
    let mut out = Collected::default();
    let kept: BTreeSet<u64> = manifest.map(Manifest::kept).unwrap_or_default();
    let mut referenced = BTreeSet::new();
    let mut dropping = Vec::new();
    // A kept version that cannot be read stops the cleanup: without its file list nothing is safe to delete.
    for &id in &kept {
        referenced.extend(read_version(root, id)?.all_files().into_iter().map(|f| f.0.to_string()));
    }
    let files_of = |id: u64| -> Vec<String> {
        read_version(root, id)
            .map(|doc| doc.all_files().into_iter().map(|f| f.0.to_string()).collect())
            .unwrap_or_default()
    };
    for id in version_ids(root)?.into_iter().filter(|id| !kept.contains(id)) {
        if let Some(lock) = try_unread(root, id)? {
            dropping.push((id, lock));
        } else {
            out.held.push(id);
            referenced.extend(files_of(id));
        }
    }
    // The version files go first: a crash after this leaves only unreferenced data files, removed next time. One
    // that cannot be deleted keeps its files.
    for (id, _lock) in &dropping {
        let files = files_of(*id);
        if remove(root, &version_path(root, *id), &mut out)? {
            out.versions.push(*id);
        } else {
            referenced.extend(files);
        }
    }
    for dir in DATA_DIRS {
        for path in files_under(&root.join(dir))? {
            let rel = relative(root, &path);
            if !referenced.contains(&rel) && remove(root, &path, &mut out)? {
                out.files.push(rel);
            }
        }
    }
    for path in files_under(&root.join(TMP))? {
        remove(root, &path, &mut out)?;
    }
    for (id, lock) in dropping {
        drop(lock);
        let _ = fs::remove_file(reader_path(root, id));
    }
    // A check record goes with its version: kept while its version is kept or still read.
    for path in files_under(&root.join(crate::check::CHECKS))? {
        let id = path
            .file_name()
            .and_then(|n| n.to_str()?.strip_suffix(".json")?.parse::<u64>().ok());
        if id.is_none_or(|id| !kept.contains(&id) && !out.held.contains(&id)) {
            remove(root, &path, &mut out)?;
        }
    }
    Ok(out)
}

/// Delete one file; false (and noted as busy) when the system refuses, as Windows does for a mapped file.
fn remove(root: &Path, path: &Path, out: &mut Collected) -> Result<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        // Still open somewhere (Windows refuses to delete a mapped file), or otherwise refused: the next clean-up
        // tries again; the commit that called this has already happened.
        Err(_) => {
            out.busy.push(relative(root, path));
            Ok(false)
        }
    }
}

/// The ids of versions/<id>.json files.
pub(crate) fn version_ids(root: &Path) -> Result<Vec<u64>> {
    let dir = root.join(VERSIONS);
    let mut ids: Vec<u64> = files_under(&dir)?
        .iter()
        .filter_map(|p| p.file_name()?.to_str()?.strip_suffix(".json")?.parse().ok())
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

/// The names of the versions on disk: the kept ones and those a reader still holds. One that does not read (only a
/// version no longer kept can be: the clean-up reads every kept one) has none.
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

/// Every file below dir, recursively; none when it does not exist.
pub(crate) fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e).at(dir),
    };
    for entry in entries {
        let entry = entry.at(dir)?;
        let path = entry.path();
        if entry.file_type().at(&path)?.is_dir() {
            out.extend(files_under(&path)?);
        } else {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// path relative to root with / separators: the form version files use.
pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn write_manifest(root: &Path, manifest: &Manifest) -> Result<()> {
    let mut text = serde_json::to_vec_pretty(manifest).map_err(|e| Error::Invalid(e.to_string()))?;
    text.push(b'\n');
    write_atomic(root, &root.join(MANIFEST), &text)
}

/// A content-addressed data file at rel: written unless a file of that name and size is already there.
fn store_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    let path = root.join(rel);
    if fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
        return Ok(());
    }
    write_atomic(root, &path, bytes)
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
        fs::rename(&tmp, path).at(path)
    })();
    match result {
        Ok(()) => drop(sync_dir(parent)),
        Err(_) => drop(fs::remove_file(&tmp)),
    }
    result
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
