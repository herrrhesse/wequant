//! Reading one version: the axes, grid fields as matrices over a range of days, tables and JSON files.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use bytemuck::Zeroable;
use memmap2::Mmap;
use rayon::prelude::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::clean::uncommitted;
use crate::date;
use crate::delistings::Delisting;
use crate::dtype::{Code, Element, GridElement, code_str};
use crate::encode::sha256_hex;
use crate::error::{At, Error, Result, format_error};
use crate::fields::{self, FieldSpec, TableSpec};
use crate::header::{ColumnInfo, HEADER_BYTES, Header, Kind, table_directory};
use crate::lock::{ReaderLock, read_lock};
use crate::mmap;
use crate::validate::unchanged;
use crate::version::{FileEntry, MANIFEST_FORMAT, Manifest, VERSION_FORMAT, VersionDoc};

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const VERSIONS: &str = "versions";

/// manifest.json of root; None before the first commit.
pub fn read_manifest(root: &Path) -> Result<Option<Manifest>> {
    let path = root.join(MANIFEST);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).at(&path),
    };
    parse_format(&path, &text, "manifest", MANIFEST_FORMAT).map(Some)
}

/// A JSON document that names its format: its format number is checked before anything else, so a document of
/// another format is refused as such, not by the first field it lacks.
pub(crate) fn parse_format<T: DeserializeOwned>(
    path: &Path,
    text: &[u8],
    what: &'static str,
    expected: u32,
) -> Result<T> {
    #[derive(Deserialize)]
    struct Head {
        format: Option<u64>,
    }
    let head: Head = serde_json::from_slice(text).map_err(|e| format_error(path, format!("not a {what}: {e}")))?;
    match head.format {
        None => return Err(format_error(path, format!("not a {what}: it has no format number"))),
        Some(found) if found != u64::from(expected) => {
            return Err(Error::OtherFormat {
                path: path.to_path_buf(),
                what,
                found,
                reads: expected,
            });
        }
        Some(_) => {}
    }
    serde_json::from_slice(text).map_err(|e| format_error(path, format!("{what} of format {expected}, but {e}")))
}

pub(crate) fn version_path(root: &Path, id: u64) -> PathBuf {
    root.join(VERSIONS).join(format!("{id}.json"))
}

/// versions/<id>.json of root.
pub fn read_version(root: &Path, id: u64) -> Result<VersionDoc> {
    read_version_digest(root, id).map(|(doc, _)| doc)
}

/// The sha256 of versions/<id>.json of root ([`Store::digest`]), if the App reads it.
pub fn version_digest(root: &Path, id: u64) -> Result<String> {
    read_version_digest(root, id).map(|(_, digest)| digest)
}

/// versions/<id>.json of root, and the sha256 of the file.
fn read_version_digest(root: &Path, id: u64) -> Result<(VersionDoc, String)> {
    let path = version_path(root, id);
    let text = std::fs::read(&path).at(&path)?;
    let doc: VersionDoc = parse_format(&path, &text, "version file", VERSION_FORMAT)?;
    if doc.id != id {
        return Err(format_error(&path, format!("holds version {}, not {id}", doc.id)));
    }
    Ok((doc, sha256_hex(&text)))
}

/// A security of the version (meta/securities), at its column of the code axis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Security {
    pub code: String,
    pub exchange: String,
    pub board: String,
    pub first_date: String,
    pub last_date: String,
    pub list_date: Option<String>,
    pub delist_date: Option<String>,
    pub name: Option<String>,
    pub source: String,
    /// Trading days of the code's delisting period; 0 without one (derived).
    pub delisting_days: i16,
    /// list_days is a lower bound: the listing day is unknown or before the calendar list_days was counted on
    /// (derived, with list_days).
    pub list_days_bound: bool,
    /// How the code left the market; None while it has not (derived, with the overrides file).
    pub delisting: Option<Delisting>,
}

/// meta/securities.<sha>.json: one entry per column of the code axis, null for a code this version does not hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecuritiesDoc {
    pub format: u32,
    pub securities: Vec<Option<Security>>,
}

/// One version of a data directory, opened for reading. Holds the version's reader lock while it lives, so a
/// concurrent commit's cleanup leaves its files alone.
pub struct Store {
    root: PathBuf,
    manifest: Manifest,
    doc: VersionDoc,
    digest: String,
    calendar: Vec<i32>,
    codes: Vec<String>,
    columns: HashMap<String, usize>,
    maps: Mutex<HashMap<String, Arc<Mmap>>>,
    securities: OnceLock<Vec<Option<Security>>>,
    _reader: Option<ReaderLock>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("root", &self.root)
            .field("version", &self.doc.id)
            .finish()
    }
}

impl Store {
    /// The current version of root.
    pub fn open(root: impl AsRef<Path>) -> Result<Store> {
        let root = root.as_ref();
        let mut attempts = 0;
        loop {
            let manifest = read_manifest(root)?.ok_or_else(|| uncommitted(root))?;
            match Store::open_in(root, manifest.current, manifest) {
                // A commit replaced the manifest and its cleanup removed the version in between: read again.
                Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound && attempts < 5 => {
                    attempts += 1;
                }
                found => return found,
            }
        }
    }

    /// A kept version of root: the current or the previous one, or a marked one (the reliable version).
    pub fn open_version(root: impl AsRef<Path>, id: u64) -> Result<Store> {
        let root = root.as_ref();
        let manifest = read_manifest(root)?.ok_or_else(|| uncommitted(root))?;
        if !manifest.kept().contains(&id) {
            return Err(Error::NoVersion {
                root: root.into(),
                message: format!("version {id} is not kept"),
            });
        }
        Store::open_in(root, id, manifest)
    }

    /// A version of root whose manifest.json is gone or damaged.
    pub(crate) fn open_unlisted(root: &Path, id: u64) -> Result<Store> {
        Store::open_in(root, id, Manifest::new(id, None))
    }

    fn open_in(root: &Path, id: u64, manifest: Manifest) -> Result<Store> {
        let reader = read_lock(root, id)?;
        let (doc, digest) = read_version_digest(root, id)?;
        let mut store = Store {
            root: root.into(),
            manifest,
            doc,
            digest,
            calendar: Vec::new(),
            codes: Vec::new(),
            columns: HashMap::new(),
            maps: Mutex::new(HashMap::new()),
            securities: OnceLock::new(),
            _reader: reader,
        };
        store.check_axes()?;
        let calendar = store.table(fields::CALENDAR.role)?;
        store.calendar = calendar.column::<i32>("date")?.to_vec();
        let codes = store.table(fields::CODES.role)?;
        store.codes = codes
            .column::<Code>("code")?
            .iter()
            .map(|c| code_str(c).to_string())
            .collect();
        let version = version_path(root, id);
        if store.calendar.len() as u64 != store.doc.calendar.days {
            return Err(format_error(&version, "calendar.days is not the calendar's length"));
        }
        if store.codes.len() as u64 != store.doc.codes {
            return Err(format_error(&version, "codes is not the code axis' length"));
        }
        store.columns = store.codes.iter().enumerate().map(|(i, c)| (c.clone(), i)).collect();
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn id(&self) -> u64 {
        self.doc.id
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn doc(&self) -> &VersionDoc {
        &self.doc
    }

    /// The sha256 of the version file. The file names every data file by its content's sha256, so the digest tells
    /// apart versions of the same id in two data directories.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// An error for the calendar or the code axis if it is gone or not what was written: they say which day and which
    /// stock every cell is of.
    fn check_axes(&self) -> Result<()> {
        for role in [fields::CALENDAR.role, fields::CODES.role] {
            let axis = self.entry(role)?;
            unchanged(&self.root, &[(&axis.path, &axis.sha256)])?;
        }
        Ok(())
    }

    /// An error for the first file a merge is about to copy (VersionDoc::sources) that is gone or not what was
    /// written. A merge would write its content into the next version under a name that fits it, where nothing finds
    /// the change any more.
    pub fn check_sources(&self) -> Result<()> {
        unchanged(&self.root, &self.doc.sources())
    }

    /// Trading days as days since 1970-01-01, ascending.
    pub fn calendar(&self) -> &[i32] {
        &self.calendar
    }

    /// The code axis: code → column, append-only across versions.
    pub fn codes(&self) -> &[String] {
        &self.codes
    }

    pub fn column_of(&self, code: &str) -> Option<usize> {
        self.columns.get(code).copied()
    }

    /// The calendar rows of the days in [start, end], both included.
    pub fn rows_between(&self, start: i32, end: i32) -> Range<usize> {
        self.calendar.partition_point(|&d| d < start)..self.calendar.partition_point(|&d| d <= end)
    }

    /// The bytes of a mapped file of the version, mapped once.
    fn mapped(&self, rel: &str) -> Result<Arc<Mmap>> {
        let mut maps = self.maps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = maps.get(rel) {
            return Ok(found.clone());
        }
        let map = Arc::new(mmap::map(&self.root.join(rel))?);
        maps.insert(rel.to_string(), map.clone());
        Ok(map)
    }

    fn entry(&self, role: &str) -> Result<&FileEntry> {
        self.doc
            .files
            .get(role)
            .ok_or_else(|| format_error(&version_path(&self.root, self.doc.id), format!("has no {role} file")))
    }

    /// A table file of the version (axis/calendar, axis/codes, meta/factors, meta/members, meta/index_bars).
    pub fn table(&self, role: &str) -> Result<Table> {
        let spec = fields::table_spec(role).ok_or_else(|| Error::Invalid(format!("{role} is not a table")))?;
        let entry = self.entry(role)?;
        let path = self.root.join(&entry.path);
        let map = self.mapped(&entry.path)?;
        let table = Table::parse(path.clone(), map, Some(spec))?;
        check_size(&path, map_len(&table.map), entry.bytes)?;
        if entry.rows.is_some_and(|rows| rows != table.rows as u64) {
            return Err(format_error(
                &path,
                format!("{} records, the version says {:?}", table.rows, entry.rows),
            ));
        }
        Ok(table)
    }

    /// The bytes of a JSON file of the version (meta/securities, issues).
    pub fn json_bytes(&self, role: &str) -> Result<Vec<u8>> {
        let entry = self.entry(role)?;
        let path = self.root.join(&entry.path);
        let bytes = std::fs::read(&path).at(&path)?;
        check_size(&path, bytes.len(), entry.bytes)?;
        Ok(bytes)
    }

    /// meta/securities: one entry per column of the code axis, None where this version holds no such security.
    pub fn securities(&self) -> Result<&[Option<Security>]> {
        if let Some(found) = self.securities.get() {
            return Ok(found);
        }
        let path = self.root.join(&self.entry(fields::SECURITIES)?.path);
        let doc: SecuritiesDoc = parse_format(
            &path,
            &self.json_bytes(fields::SECURITIES)?,
            "securities file",
            VERSION_FORMAT,
        )?;
        if doc.securities.len() != self.codes.len() {
            return Err(format_error(&path, "does not have one entry per code of the axis"));
        }
        for (column, security) in doc.securities.iter().enumerate() {
            if let Some(s) = security
                && s.code != self.codes[column]
            {
                return Err(format_error(
                    &path,
                    format!("entry {column} is {}, the axis has {}", s.code, self.codes[column]),
                ));
            }
        }
        let _ = self.securities.set(doc.securities);
        Ok(self.securities.get().expect("just set"))
    }

    /// A grid field over the whole calendar, its year blocks mapped.
    pub fn field<T: GridElement>(&self, name: &str) -> Result<Field<T>> {
        let spec = fields::spec(name).ok_or_else(|| Error::Invalid(format!("{name} is not a grid field")))?;
        if spec.dtype != T::DTYPE {
            return Err(Error::Invalid(format!(
                "{name} holds {}, not {}",
                spec.dtype.name(),
                T::DTYPE.name()
            )));
        }
        let version = version_path(&self.root, self.doc.id);
        let entry = self
            .doc
            .grid
            .get(name)
            .ok_or_else(|| format_error(&version, format!("has no grid {name}")))?;
        if entry.dtype != spec.dtype.name() {
            return Err(format_error(
                &version,
                format!("grid {name} is {}, the format says {}", entry.dtype, spec.dtype.name()),
            ));
        }
        let mut blocks = Vec::with_capacity(entry.blocks.len());
        let mut next = 0usize;
        for block in &entry.blocks {
            let path = self.root.join(&block.path);
            let map = self.mapped(&block.path)?;
            let header = Header::decode(&map).map_err(|m| format_error(&path, m))?;
            let start_day = date::parse_iso(&block.start).ok_or_else(|| {
                format_error(&version, format!("{}: start {} is not a date", block.path, block.start))
            })?;
            if header.kind != Kind::Grid(spec.dtype)
                || header.rows != block.rows
                || header.cols != block.cols
                || header.start != i64::from(start_day)
            {
                return Err(format_error(
                    &path,
                    format!("header {header:?} does not match the version's entry"),
                ));
            }
            if header.grid_payload() != Some(header.payload) {
                return Err(format_error(&path, "header payload is not rows × cols × element size"));
            }
            check_size(&path, map_len(&map), HEADER_BYTES as u64 + header.payload)?;
            check_size(&path, map_len(&map), block.bytes)?;
            let start = self.calendar.partition_point(|&d| d < start_day);
            let rows = block.rows as usize;
            if start != next || self.calendar.get(start) != Some(&start_day) || start + rows > self.calendar.len() {
                return Err(format_error(
                    &path,
                    format!(
                        "block of {rows} days from {} does not continue the calendar at row {next}",
                        block.start
                    ),
                ));
            }
            if block.cols as usize > self.codes.len() {
                return Err(format_error(
                    &path,
                    format!("{} columns, the axis has {}", block.cols, self.codes.len()),
                ));
            }
            next = start + rows;
            blocks.push(Block {
                year: block.year,
                start,
                rows,
                cols: block.cols as usize,
                map,
                _t: PhantomData,
            });
        }
        if next != self.calendar.len() {
            return Err(format_error(
                &version,
                format!("grid {name} covers {next} of {} days", self.calendar.len()),
            ));
        }
        Ok(Field {
            spec,
            blocks,
            days: self.calendar.len(),
            codes: self.codes.len(),
        })
    }
}

fn map_len(map: &Mmap) -> usize {
    map.len()
}

fn check_size(path: &Path, found: usize, expected: u64) -> Result<()> {
    if found as u64 != expected {
        return Err(format_error(path, format!("{found} bytes, expected {expected}")));
    }
    Ok(())
}

/// One year of a grid field, mapped: rows trading days from calendar row start × the first cols codes of the axis,
/// column by column.
pub struct Block<T> {
    pub year: i32,
    pub start: usize,
    pub rows: usize,
    pub cols: usize,
    map: Arc<Mmap>,
    _t: PhantomData<T>,
}

impl<T: GridElement> Block<T> {
    /// The block's cells, column by column, straight from the mapping.
    pub fn data(&self) -> &[T] {
        bytemuck::cast_slice(&self.map[HEADER_BYTES..])
    }

    /// The days of one column (code) of the block.
    pub fn column(&self, col: usize) -> &[T] {
        &self.data()[col * self.rows..(col + 1) * self.rows]
    }
}

/// A grid field of a version: its year blocks over the whole calendar. Columns past a block's width and codes the
/// block does not reach read as the field's fill.
pub struct Field<T> {
    spec: &'static FieldSpec,
    blocks: Vec<Block<T>>,
    days: usize,
    codes: usize,
}

impl<T: GridElement> Field<T> {
    pub fn spec(&self) -> &'static FieldSpec {
        self.spec
    }

    /// What a cell without data reads as.
    pub fn fill(&self) -> T {
        T::from_fill(self.spec.fill)
    }

    pub fn blocks(&self) -> &[Block<T>] {
        &self.blocks
    }

    /// Days × codes of the whole field.
    pub fn shape(&self) -> (usize, usize) {
        (self.days, self.codes)
    }

    /// One cell.
    pub fn get(&self, row: usize, col: usize) -> T {
        assert!(
            row < self.days && col < self.codes,
            "cell ({row}, {col}) outside {:?}",
            self.shape()
        );
        let block = &self.blocks[self.blocks.partition_point(|b| b.start <= row) - 1];
        if col < block.cols {
            block.data()[col * block.rows + row - block.start]
        } else {
            self.fill()
        }
    }

    /// The field over calendar rows for every code of the axis.
    pub fn matrix(&self, rows: Range<usize>) -> Result<Matrix<T>> {
        let cols: Vec<usize> = (0..self.codes).collect();
        self.matrix_cols(rows, &cols)
    }

    /// The field over calendar rows for the given columns of the axis, in that order.
    pub fn matrix_cols(&self, rows: Range<usize>, cols: &[usize]) -> Result<Matrix<T>> {
        if rows.start > rows.end || rows.end > self.days {
            return Err(Error::Invalid(format!(
                "rows {rows:?} outside the calendar's {} days",
                self.days
            )));
        }
        if let Some(bad) = cols.iter().find(|&&c| c >= self.codes) {
            return Err(Error::Invalid(format!(
                "column {bad} outside the axis' {} codes",
                self.codes
            )));
        }
        // The blocks tile the calendar (checked when the field was opened), so a column is the concatenation of its
        // pieces in the blocks the rows overlap.
        let n = rows.len();
        let pieces: Vec<(&Block<T>, Range<usize>)> = self
            .blocks
            .iter()
            .filter_map(|b| {
                let lo = rows.start.max(b.start) - b.start;
                let hi = rows.end.min(b.start + b.rows).saturating_sub(b.start);
                (lo < hi).then_some((b, lo..hi))
            })
            .collect();
        let fill = self.fill();
        Ok(Matrix::from_columns(n, cols.len(), |at, column| {
            let (c, mut row) = (cols[at], 0);
            for (block, within) in &pieces {
                let piece = &mut column[row..row + within.len()];
                if c < block.cols {
                    piece.copy_from_slice(&block.data()[c * block.rows..][within.clone()]);
                } else {
                    piece.fill(fill);
                }
                row += within.len();
            }
        }))
    }
}

/// A days × codes matrix, column by column (the layout of the blocks: one code's days are contiguous).
#[derive(Clone, Debug, PartialEq)]
pub struct Matrix<T> {
    rows: usize,
    cols: usize,
    data: Vec<T>,
}

impl<T: Copy> Matrix<T> {
    pub fn new(rows: usize, cols: usize, data: Vec<T>) -> Matrix<T> {
        assert_eq!(
            data.len(),
            rows * cols,
            "{rows} × {cols} matrix from {} values",
            data.len()
        );
        Matrix { rows, cols, data }
    }

    pub fn filled(rows: usize, cols: usize, value: T) -> Matrix<T> {
        Matrix {
            rows,
            cols,
            data: vec![value; rows * cols],
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Column by column.
    pub fn data(&self) -> &[T] {
        &self.data
    }

    pub fn into_data(self) -> Vec<T> {
        self.data
    }

    pub fn get(&self, row: usize, col: usize) -> T {
        self.data[col * self.rows + row]
    }

    pub fn set(&mut self, row: usize, col: usize, value: T) {
        self.data[col * self.rows + row] = value;
    }

    pub fn column(&self, col: usize) -> &[T] {
        &self.data[col * self.rows..(col + 1) * self.rows]
    }

    pub fn column_mut(&mut self, col: usize) -> &mut [T] {
        &mut self.data[col * self.rows..(col + 1) * self.rows]
    }
}

impl<T: Copy + Send + Sync> Matrix<T> {
    /// A rows × cols matrix whose columns fill(col, cells) writes, in parallel; the cells start zeroed, which costs no
    /// pass of its own (the system hands out zeroed pages).
    pub fn from_columns(rows: usize, cols: usize, fill: impl Fn(usize, &mut [T]) + Sync) -> Matrix<T>
    where
        T: Zeroable,
    {
        let mut data = vec![T::zeroed(); rows * cols];
        if rows > 0 {
            data.par_chunks_mut(rows)
                .enumerate()
                .for_each(|(col, cells)| fill(col, cells));
        }
        Matrix::new(rows, cols, data)
    }

    /// Each cell through f, in parallel.
    pub fn map<U: Copy + Send>(&self, f: impl Fn(T) -> U + Sync) -> Matrix<U> {
        Matrix {
            rows: self.rows,
            cols: self.cols,
            data: self.data.par_iter().map(|&v| f(v)).collect(),
        }
    }

    /// f of this matrix's cells and other's of the same shape, cell by cell, in parallel.
    pub fn zip<B: Copy + Send + Sync, U: Copy + Send>(
        &self,
        other: &Matrix<B>,
        f: impl Fn(T, B) -> U + Sync,
    ) -> Matrix<U> {
        assert_eq!((self.rows, self.cols), (other.rows, other.cols), "matrix shapes differ");
        let data = self.data.par_iter().zip(&other.data).map(|(&a, &b)| f(a, b)).collect();
        Matrix::new(self.rows, self.cols, data)
    }
}

/// A table file, mapped: its columns by name.
pub struct Table {
    path: PathBuf,
    map: Arc<Mmap>,
    rows: usize,
    columns: Vec<ColumnInfo>,
}

impl Table {
    pub(crate) fn parse(path: PathBuf, map: Arc<Mmap>, spec: Option<&TableSpec>) -> Result<Table> {
        let header = Header::decode(&map).map_err(|m| format_error(&path, m))?;
        if header.kind != Kind::Table {
            return Err(format_error(&path, "is not a table file"));
        }
        let columns = table_directory(&map, &header).map_err(|m| format_error(&path, m))?;
        if let Some(spec) = spec {
            let found: Vec<(&str, _)> = columns.iter().map(|c| (c.name.as_str(), c.dtype)).collect();
            if found != spec.columns {
                return Err(format_error(
                    &path,
                    format!("columns {found:?}, {} has {:?}", spec.role, spec.columns),
                ));
            }
        }
        let rows = usize::try_from(header.rows).map_err(|_| format_error(&path, "too many records"))?;
        Ok(Table {
            path,
            map,
            rows,
            columns,
        })
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn columns(&self) -> &[ColumnInfo] {
        &self.columns
    }

    /// One column's values, straight from the mapping.
    pub fn column<T: Element>(&self, name: &str) -> Result<&[T]> {
        let column = self
            .columns
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format_error(&self.path, format!("has no column {name}")))?;
        if column.dtype != T::DTYPE {
            return Err(Error::Invalid(format!(
                "column {name} is {}, not {}",
                column.dtype.name(),
                T::DTYPE.name()
            )));
        }
        let at = column.offset as usize;
        let bytes = &self.map[at..at + self.rows * T::DTYPE.size()];
        bytemuck::try_cast_slice(bytes).map_err(|e| format_error(&self.path, format!("column {name}: {e}")))
    }
}
