//! wq validate: check a data directory against docs/app-format.md. Every writer (the built-in update, the own-data
//! import, the Python expert pipeline) must leave a directory this accepts.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::check::{CHECKS, read_check};
use crate::clean::{DATA_DIRS, TMP, files_under, id_of, is_data_file, is_temporary, relative, version_ids};
use crate::date;
use crate::delistings::{self, Delisting};
use crate::dtype::{Code, DType, GridElement, code_bytes, code_str};
use crate::encode::hex;
use crate::error::{self, At, format_error};
use crate::fields::{
    self, FIELDS, FieldSpec, LIMITED, NA_I32, NA_I64, NO_BAR, PRECLOSE_NONE, PRECLOSE_SOURCED, TRADED, Values,
};
use crate::name;
use crate::read::{Security, Store, read_manifest, read_version};
use crate::scope;
use crate::version::{CANDIDATE, Manifest, MarkedBy, RELIABLE};
use crate::write::year_ranges;

/// Said of a file in one of the data directory's own folders that no WeQuant writes.
const FOREIGN: &str = "not a file WeQuant writes; it stays as it is";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The directory breaks the format: a reader may fail or read wrong values.
    Error,
    /// Allowed, but worth knowing: leftovers of an interrupted commit, a block wider than it needs to be.
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub level: Level,
    /// The file, relative to the data directory.
    pub path: String,
    pub message: String,
}

/// What validate found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub problems: Vec<Problem>,
    /// The versions checked: current, previous, candidate, reliable (each once).
    pub versions: Vec<u64>,
    pub files: u64,
    pub bytes: u64,
    /// Grid cells whose values were checked.
    pub cells: u64,
}

impl Report {
    pub fn errors(&self) -> impl Iterator<Item = &Problem> {
        self.problems.iter().filter(|p| p.level == Level::Error)
    }

    /// No error (warnings allowed).
    pub fn ok(&self) -> bool {
        self.errors().next().is_none()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for p in &self.problems {
            let level = if p.level == Level::Error { "error" } else { "warning" };
            writeln!(f, "{level}: {}: {}", p.path, p.message)?;
        }
        let errors = self.errors().count();
        write!(
            f,
            "versions {:?}: {} files, {} bytes, {} cells checked; {errors} errors, {} warnings",
            self.versions,
            self.files,
            self.bytes,
            self.cells,
            self.problems.len() - errors
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Hash every file and compare with the version's sha256 (reads everything).
    pub hashes: bool,
    /// Check every grid cell's value and the fields against each other.
    pub values: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            hashes: true,
            values: true,
        }
    }
}

/// Check the kept versions of root (current, previous, candidate, reliable) and what lies around them.
pub fn validate(root: impl AsRef<Path>) -> Report {
    validate_with(root, Options::default())
}

/// Check one kept version of root alone: its files and values, as [`validate`] checks each version; not the
/// manifest, the other versions or leftovers. What [`crate::record_check`] records.
pub fn validate_version(root: impl AsRef<Path>, id: u64, options: Options) -> Report {
    validate_until(root.as_ref(), id, options, &|| false).expect("nobody stops it")
}

/// [`validate_version`], stopped asked before each file and each field: None once it says so.
pub(crate) fn validate_until(root: &Path, id: u64, options: Options, stopped: &dyn Fn() -> bool) -> Option<Report> {
    let mut checker = Checker {
        root,
        listed: true,
        options,
        stopped,
        halted: false,
        report: Report::default(),
    };
    checker.report.versions.push(id);
    checker.version(id);
    (!checker.halted).then_some(checker.report)
}

/// The first error of one kept version of root, its files' hashes and values aside: what keeps a reader from using it.
pub fn trouble(root: impl AsRef<Path>, id: u64) -> Option<Problem> {
    first_error(validate_version(root, id, QUICK))
}

/// [`trouble`] of a version that manifest.json, gone or damaged, does not name.
pub(crate) fn trouble_unlisted(root: &Path, id: u64) -> Option<Problem> {
    let mut checker = Checker {
        root,
        listed: false,
        options: QUICK,
        stopped: &|| false,
        halted: false,
        report: Report::default(),
    };
    checker.version(id);
    first_error(checker.report)
}

const QUICK: Options = Options {
    hashes: false,
    values: false,
};

fn first_error(report: Report) -> Option<Problem> {
    let mut problems = report.problems.into_iter();
    problems.find(|problem| problem.level == Level::Error)
}

pub fn validate_with(root: impl AsRef<Path>, options: Options) -> Report {
    let mut checker = Checker {
        root: root.as_ref(),
        listed: true,
        options,
        stopped: &|| false,
        halted: false,
        report: Report::default(),
    };
    checker.run();
    checker.report
}

struct Checker<'a> {
    root: &'a Path,
    /// Whether a version is one only where manifest.json names it.
    listed: bool,
    options: Options,
    /// Whether the caller wants the check to stop, and whether it did.
    stopped: &'a dyn Fn() -> bool,
    halted: bool,
    report: Report,
}

/// Counts cells breaking a rule and remembers the first.
struct Tally {
    count: u64,
    first: Option<String>,
}

impl Tally {
    fn new() -> Tally {
        Tally { count: 0, first: None }
    }

    fn add(&mut self, example: impl FnOnce() -> String) {
        self.count += 1;
        if self.first.is_none() {
            self.first = Some(example());
        }
    }
}

impl Checker<'_> {
    fn problem(&mut self, level: Level, path: impl Into<String>, message: impl Into<String>) {
        self.report.problems.push(Problem {
            level,
            path: path.into(),
            message: message.into(),
        });
    }

    fn error(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.problem(Level::Error, path, message);
    }

    fn warn(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.problem(Level::Warning, path, message);
    }

    fn tally(&mut self, path: &str, what: &str, tally: Tally) {
        if tally.count > 0 {
            let first = tally.first.unwrap_or_default();
            self.error(path, format!("{} {what}; first: {first}", tally.count));
        }
    }

    fn run(&mut self) {
        let manifest = match read_manifest(self.root) {
            Ok(Some(m)) => m,
            Ok(None) => return self.error("manifest.json", "missing: nothing committed"),
            Err(e) => return self.error("manifest.json", e.to_string()),
        };
        if manifest.previous == Some(manifest.current) {
            self.error("manifest.json", "previous is the current version");
        }
        self.marks(&manifest);
        let mut axes = Vec::new();
        for id in manifest.roles() {
            self.report.versions.push(id);
            if let Some(codes) = self.version(id) {
                axes.push((id, codes));
            }
        }
        // The code axis only grows, from each version a version is built on; one gone back from has codes of its own.
        axes.sort_by_key(|(id, _)| *id);
        for (id, codes) in &axes {
            for (older, had) in &axes {
                if manifest.is_built_on(*id, *older) && !codes.starts_with(had) {
                    self.error(
                        format!("versions/{id}.json"),
                        format!("the code axis is not version {older}'s plus new codes"),
                    );
                }
            }
        }
        self.names(&manifest);
        self.leftovers(&manifest);
        self.overrides(&manifest);
    }

    /// No two kept versions share a name.
    fn names(&mut self, manifest: &Manifest) {
        let mut held: HashMap<String, u64> = HashMap::new();
        for id in manifest.kept() {
            let Ok(doc) = read_version(self.root, id) else { continue };
            if let Some(older) = held.insert(doc.name.clone(), id) {
                self.error(
                    format!("versions/{id}.json"),
                    format!("its name {} is version {older}'s too", doc.name),
                );
            }
        }
    }

    /// The marks and the ruled-out versions make sense together.
    fn marks(&mut self, manifest: &Manifest) {
        if manifest.last_id < manifest.kept().last().copied().unwrap_or(0) {
            self.error(
                "manifest.json",
                format!("last_id {} is below a kept version", manifest.last_id),
            );
        }
        for r in &manifest.rollbacks {
            if date::parse_timestamp(&r.at).is_none() || date::parse_iso(&r.after).is_none() {
                self.error(
                    "manifest.json",
                    format!("the rollback to version {} has no time or no day", r.to),
                );
            }
        }
        for (day, number) in &manifest.names {
            if name::parts(&format!("{day}.{number}")).is_none() {
                self.error(
                    "manifest.json",
                    format!("names: {day:?} {number} is no version's day and number"),
                );
            }
        }
        for (role, mark) in &manifest.marks {
            if role != CANDIDATE && role != RELIABLE {
                self.warn(
                    "manifest.json",
                    format!("role {role} is unknown to this WeQuant; its version is kept"),
                );
            }
            if date::parse_timestamp(&mark.at).is_none() {
                self.error("manifest.json", format!("{role}: at {:?} is not a time", mark.at));
            }
        }
        if let Some(c) = manifest.marks.get(CANDIDATE) {
            if c.by != MarkedBy::Auto {
                self.error("manifest.json", "the candidate is chosen automatically only");
            }
            if manifest.reliable() == Some(c.version) {
                self.error("manifest.json", "the candidate is the reliable version");
            }
            if manifest.ruled_out(c.version).is_some() {
                self.error("manifest.json", "the candidate is ruled out");
            }
        }
        for r in &manifest.ruled_out {
            if date::parse_timestamp(&r.at).is_none() {
                self.error(
                    "manifest.json",
                    format!("ruled_out {}: at {:?} is not a time", r.version, r.at),
                );
            }
        }
    }

    /// Files the versions on disk do not reference, temporary files, dropped versions still there, and check records.
    fn leftovers(&mut self, manifest: &Manifest) {
        let kept = manifest.kept();
        let mut referenced = HashSet::new();
        let mut unreadable = false;
        for id in version_ids(self.root).unwrap_or_default() {
            if !kept.contains(&id) {
                self.warn(
                    format!("versions/{id}.json"),
                    "a version no longer kept: a reader still held it, or a writer's cleanup is due",
                );
            }
            match read_version(self.root, id) {
                Ok(doc) => referenced.extend(doc.all_files().into_iter().map(|f| f.0.to_string())),
                Err(_) => unreadable = true,
            }
        }
        // A version file that cannot be read (its error is above) leaves no way to tell which data files are left
        // over: every one of its files would be reported.
        let data_dirs: &[&str] = if unreadable { &[] } else { &DATA_DIRS };
        for dir in data_dirs {
            for path in files_under(&self.root.join(dir)).unwrap_or_default() {
                let rel = relative(self.root, &path);
                if !is_data_file(&rel) {
                    self.warn(rel, FOREIGN);
                } else if !referenced.contains(&rel) {
                    self.warn(
                        rel,
                        "no version references it: left by an interrupted commit; the next writer removes it",
                    );
                }
            }
        }
        for path in files_under(&self.root.join(TMP)).unwrap_or_default() {
            let rel = relative(self.root, &path);
            let message = match rel.strip_prefix("tmp/").is_some_and(is_temporary) {
                true => "a temporary file of an interrupted write",
                false => FOREIGN,
            };
            self.warn(rel, message);
        }
        let on_disk: HashSet<u64> = version_ids(self.root).unwrap_or_default().into_iter().collect();
        for path in files_under(&self.root.join(CHECKS)).unwrap_or_default() {
            let rel = relative(self.root, &path);
            match rel.strip_prefix("checks/").and_then(|name| id_of(name, ".json")) {
                None => self.warn(rel, FOREIGN),
                Some(id) if !on_disk.contains(&id) => self.warn(
                    rel,
                    "the check record of a version no longer there; the next writer removes it",
                ),
                Some(id) => {
                    if let Err(e) = read_check(self.root, id) {
                        self.warn(
                            rel,
                            format!("a check record that cannot be read, so it counts as no check: {e}"),
                        );
                    }
                }
            }
        }
    }

    /// Check one version; its code axis when it could be read.
    fn version(&mut self, id: u64) -> Option<Vec<String>> {
        let vpath = format!("versions/{id}.json");
        let doc = match read_version(self.root, id) {
            Ok(doc) => doc,
            Err(e) => {
                self.error(&vpath, e.to_string());
                return None;
            }
        };
        if name::parts(&doc.name).is_none() {
            self.error(&vpath, format!("name {:?} is not YYYYMMDD.N", doc.name));
        }
        let mut intact = true;
        for (role, entry) in &doc.files {
            let known = fields::table_spec(role).is_some() || role == fields::SECURITIES || role == fields::ISSUES;
            if !known {
                self.warn(&vpath, format!("unknown file role {role}"));
            }
            if entry.path != fields::file_path(role, &entry.sha256) {
                self.error(
                    &vpath,
                    format!(
                        "{role}: path {} is not {}",
                        entry.path,
                        fields::file_path(role, &entry.sha256)
                    ),
                );
            }
            intact &= self.file(&entry.path, &entry.sha256, entry.bytes);
        }
        let required = fields::TABLES
            .iter()
            .map(|t| t.role)
            .chain([fields::SECURITIES, fields::ISSUES]);
        for role in required {
            if !doc.files.contains_key(role) {
                self.error(&vpath, format!("has no {role} file"));
                intact = false;
            }
        }
        for problem in doc.scope.iter().flat_map(scope::problems) {
            self.error(&vpath, problem);
        }
        for (name, grid) in &doc.grid {
            if fields::spec(name).is_none() {
                self.warn(&vpath, format!("unknown grid field {name}"));
            }
            for block in &grid.blocks {
                if block.path != fields::block_path(name, block.year, &block.sha256) {
                    self.error(
                        &vpath,
                        format!("{name} {}: path {} is not its content's name", block.year, block.path),
                    );
                }
                intact &= self.file(&block.path, &block.sha256, block.bytes);
            }
        }
        if !intact {
            // Damaged files would only repeat as format errors below.
            return None;
        }
        let opened = match self.listed {
            true => Store::open_version(self.root, id),
            false => Store::open_unlisted(self.root, id),
        };
        let store = match opened {
            Ok(store) => store,
            Err(e) => {
                self.error(&vpath, format!("cannot be opened: {e}"));
                return None;
            }
        };
        self.axes(&store, &vpath);
        let absent: Vec<bool> = match store.securities() {
            Ok(securities) => {
                self.securities(&store, securities);
                securities.iter().map(Option::is_none).collect()
            }
            Err(e) => {
                self.error(&doc.files[fields::SECURITIES].path, e.to_string());
                vec![false; store.codes().len()]
            }
        };
        self.factors(&store);
        self.members(&store);
        self.index_bars(&store);
        self.issues(&store);
        let mut fields_ok = true;
        for spec in &FIELDS {
            if self.halts() {
                return None;
            }
            fields_ok &= match spec.dtype {
                DType::I8 => self.grid::<i8>(&store, spec, &absent),
                DType::I16 => self.grid::<i16>(&store, spec, &absent),
                DType::I32 => self.grid::<i32>(&store, spec, &absent),
                DType::I64 => self.grid::<i64>(&store, spec, &absent),
                DType::F64 => self.grid::<f64>(&store, spec, &absent),
                other => {
                    self.error(
                        &vpath,
                        format!("{} is {}, which no grid holds", spec.name, other.name()),
                    );
                    false
                }
            };
        }
        if fields_ok && self.options.values {
            self.cross(&store, &vpath);
        }
        Some(store.codes().to_vec())
    }

    fn halts(&mut self) -> bool {
        self.halted = self.halted || (self.stopped)();
        self.halted
    }

    /// The file exists, has its size and (with hashes) its sha256; false when not.
    fn file(&mut self, rel: &str, sha256: &str, bytes: u64) -> bool {
        if self.halts() {
            return false;
        }
        let path = self.root.join(rel);
        let size = match std::fs::metadata(&path) {
            Ok(m) => m.len(),
            Err(e) => {
                self.error(rel, format!("cannot be read: {e}"));
                return false;
            }
        };
        self.report.files += 1;
        self.report.bytes += size;
        if size != bytes {
            self.error(rel, format!("{size} bytes, the version says {bytes}"));
            return false;
        }
        if self.options.hashes {
            match hash_file(&path) {
                Ok(found) if found == sha256 => {}
                Ok(found) => {
                    self.error(rel, format!("sha256 {found}, the version says {sha256}"));
                    return false;
                }
                Err(e) => {
                    self.error(rel, format!("cannot be read: {e}"));
                    return false;
                }
            }
        }
        true
    }

    fn axes(&mut self, store: &Store, vpath: &str) {
        let doc = store.doc();
        let calendar = store.calendar();
        let path = doc.files[fields::CALENDAR.role].path.clone();
        if let Some(i) = calendar.windows(2).position(|w| w[0] >= w[1]) {
            self.error(
                &path,
                format!(
                    "not strictly ascending at row {}: {}",
                    i + 1,
                    date::iso(calendar[i + 1])
                ),
            );
        }
        if doc.calendar.first != calendar.first().map(|&d| date::iso(d))
            || doc.calendar.last != calendar.last().map(|&d| date::iso(d))
        {
            self.error(vpath, "calendar first or last is not the calendar's");
        }
        let path = doc.files[fields::CODES.role].path.clone();
        let mut seen = HashSet::new();
        for (col, code) in store.codes().iter().enumerate() {
            if code_bytes(code).is_none() {
                self.error(&path, format!("column {col}: {code:?} is not a code"));
            }
            if !seen.insert(code.as_str()) {
                self.error(&path, format!("{code} is twice on the axis"));
            }
        }
    }

    fn securities(&mut self, store: &Store, securities: &[Option<Security>]) {
        let path = store.doc().files[fields::SECURITIES].path.clone();
        let end = store.calendar().last().copied();
        let mut bad = Tally::new();
        let mut delisting = Tally::new();
        for security in securities.iter().flatten() {
            let first = date::parse_iso(&security.first_date);
            let last = date::parse_iso(&security.last_date);
            let optional_ok = |d: &Option<String>| d.as_deref().is_none_or(|t| date::parse_iso(t).is_some());
            let fine = matches!((first, last), (Some(a), Some(b)) if a <= b)
                && optional_ok(&security.list_date)
                && optional_ok(&security.delist_date)
                && matches!(security.exchange.as_str(), "SH" | "SZ" | "BJ")
                && security.delisting_days >= 0;
            if !fine {
                bad.add(|| format!("{security:?}"));
            }
            let left = security.delist_date.is_some() || matches!((last, end), (Some(l), Some(e)) if l < e);
            if !delisting_fits(security.delisting.as_ref(), left) {
                delisting.add(|| format!("{security:?}"));
            }
        }
        self.tally(&path, "securities with a bad date, exchange or delisting_days", bad);
        self.tally(
            &path,
            "securities whose delisting does not fit (null exactly while the code has not left the market: no \
             delist_date and data up to the calendar's last day; a known kind; the evidence and source of an \
             override and of nothing else)",
            delisting,
        );
    }

    /// A warning when the current version was derived with another overrides file than the directory holds now.
    fn overrides(&mut self, manifest: &Manifest) {
        let Ok(doc) = read_version(self.root, manifest.current) else {
            return; // its own check reports it
        };
        match delistings::changed(self.root, &doc) {
            Ok(false) => {}
            Ok(true) => self.warn(
                delistings::OVERRIDES,
                format!(
                    "not the overrides file version {} was derived with: run `wq rederive` on this directory (or \
                     wait for the next update) for the delisting kinds to follow it",
                    doc.id
                ),
            ),
            Err(e) => self.error(delistings::OVERRIDES, e.to_string()),
        }
    }

    fn factors(&mut self, store: &Store) {
        let path = store.doc().files[fields::FACTORS.role].path.clone();
        let table = match store.table(fields::FACTORS.role) {
            Ok(t) => t,
            Err(e) => return self.error(&path, e.to_string()),
        };
        let (Ok(cols), Ok(days), Ok(factors)) = (
            table.column::<u32>("col"),
            table.column::<i32>("ex_date"),
            table.column::<f64>("factor"),
        ) else {
            return self.error(&path, "unreadable columns");
        };
        let n = store.codes().len();
        let securities = store.securities().ok();
        let (mut order, mut range, mut value, mut unknown) = (Tally::new(), Tally::new(), Tally::new(), Tally::new());
        for k in 0..table.rows() {
            if cols[k] as usize >= n {
                range.add(|| format!("record {k}: column {}", cols[k]));
                continue;
            }
            if securities.is_some_and(|s| s[cols[k] as usize].is_none()) {
                unknown.add(|| format!("record {k}: {}", store.codes()[cols[k] as usize]));
            }
            if k > 0 && (cols[k - 1], days[k - 1]) >= (cols[k], days[k]) {
                order.add(|| format!("record {k}"));
            }
            if !(factors[k].is_finite() && factors[k] > 0.0) {
                value.add(|| format!("record {k}: {}", factors[k]));
            }
        }
        self.tally(&path, "events of a column outside the axis", range);
        self.tally(&path, "events not in strictly ascending (col, ex_date) order", order);
        self.tally(&path, "factors that are not finite and positive", value);
        if unknown.count > 0 {
            self.warn(
                &path,
                format!("{} events of codes the version does not hold", unknown.count),
            );
        }
    }

    fn members(&mut self, store: &Store) {
        let path = store.doc().files[fields::MEMBERS.role].path.clone();
        let table = match store.table(fields::MEMBERS.role) {
            Ok(t) => t,
            Err(e) => return self.error(&path, e.to_string()),
        };
        let (Ok(indexes), Ok(codes), Ok(starts), Ok(ends)) = (
            table.column::<Code>("index"),
            table.column::<Code>("code"),
            table.column::<i32>("start"),
            table.column::<i32>("end"),
        ) else {
            return self.error(&path, "unreadable columns");
        };
        let (mut malformed, mut order, mut span) = (Tally::new(), Tally::new(), Tally::new());
        for k in 0..table.rows() {
            if !valid_code(&indexes[k]) || !valid_code(&codes[k]) {
                malformed.add(|| format!("record {k}"));
            }
            if starts[k] > ends[k] {
                span.add(|| format!("record {k}: {} to {}", date::iso(starts[k]), date::iso(ends[k])));
            }
            if k > 0 && (indexes[k - 1], codes[k - 1], starts[k - 1]) >= (indexes[k], codes[k], starts[k]) {
                order.add(|| format!("record {k}"));
            }
        }
        self.tally(&path, "malformed codes", malformed);
        self.tally(&path, "spans that end before they start", span);
        self.tally(
            &path,
            "spans not in strictly ascending (index, code, start) order",
            order,
        );
    }

    fn index_bars(&mut self, store: &Store) {
        let path = store.doc().files[fields::INDEX_BARS.role].path.clone();
        let table = match store.table(fields::INDEX_BARS.role) {
            Ok(t) => t,
            Err(e) => return self.error(&path, e.to_string()),
        };
        let (Ok(codes), Ok(days), Ok(volume), Ok(amount)) = (
            table.column::<Code>("code"),
            table.column::<i32>("date"),
            table.column::<i64>("volume"),
            table.column::<f64>("amount"),
        ) else {
            return self.error(&path, "unreadable columns");
        };
        let prices: Vec<&[i32]> = ["open", "high", "low", "close"]
            .iter()
            .filter_map(|c| table.column::<i32>(c).ok())
            .collect();
        let calendar = store.calendar();
        let (mut malformed, mut order, mut off, mut value) = (Tally::new(), Tally::new(), Tally::new(), Tally::new());
        for k in 0..table.rows() {
            if !valid_code(&codes[k]) {
                malformed.add(|| format!("record {k}"));
            }
            if k > 0 && (codes[k - 1], days[k - 1]) >= (codes[k], days[k]) {
                order.add(|| format!("record {k}"));
            }
            if calendar.binary_search(&days[k]).is_err() {
                off.add(|| format!("{} {}", code_str(&codes[k]), date::iso(days[k])));
            }
            let bad_price = prices.iter().any(|p| p[k] <= 0);
            if bad_price || volume[k] < 0 || amount[k] < 0.0 || amount[k].is_infinite() {
                value.add(|| format!("{} {}", code_str(&codes[k]), date::iso(days[k])));
            }
        }
        self.tally(&path, "malformed codes", malformed);
        self.tally(&path, "bars not in strictly ascending (code, date) order", order);
        self.tally(&path, "bars on days that are not trading days", off);
        self.tally(
            &path,
            "bars with a price not above zero or a negative volume or amount",
            value,
        );
    }

    fn issues(&mut self, store: &Store) {
        let path = store.doc().files[fields::ISSUES].path.clone();
        let bytes = match store.json_bytes(fields::ISSUES) {
            Ok(b) => b,
            Err(e) => return self.error(&path, e.to_string()),
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return self.error(&path, "not UTF-8");
        };
        let mut bad = Tally::new();
        let mut keys = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let row: serde_json::Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(e) => {
                    bad.add(|| format!("line {}: {e}", n + 1));
                    continue;
                }
            };
            let text_of = |k: &str| row.get(k).and_then(|v| v.as_str()).map(str::to_string);
            let fine = ["table", "code", "kind", "action", "source"]
                .iter()
                .all(|k| text_of(k).is_some())
                && text_of("date").is_some_and(|d| date::parse_iso(&d).is_some())
                && row.get("detail").is_some_and(|d| d.is_null() || d.is_string());
            if !fine {
                bad.add(|| format!("line {}", n + 1));
                continue;
            }
            keys.push((text_of("table"), text_of("code"), text_of("date"), text_of("kind")));
        }
        self.tally(&path, "lines that are not data_issues rows", bad);
        if keys.windows(2).any(|w| w[0] >= w[1]) {
            self.error(&path, "rows not in strictly ascending (table, code, date, kind) order");
        }
    }

    /// One grid field: its blocks are the calendar's years, its values in range, absent codes empty.
    fn grid<T: GridElement>(&mut self, store: &Store, spec: &'static FieldSpec, absent: &[bool]) -> bool {
        let vpath = format!("versions/{}.json", store.id());
        let Some(entry) = store.doc().grid.get(spec.name) else {
            self.error(&vpath, format!("has no grid {}", spec.name));
            return false;
        };
        if entry.dtype != spec.dtype.name() {
            self.error(
                &vpath,
                format!(
                    "grid {} is {}, the format says {}",
                    spec.name,
                    entry.dtype,
                    spec.dtype.name()
                ),
            );
            return false;
        }
        let years = year_ranges(store.calendar());
        let found: Vec<(i32, String, u64)> = entry.blocks.iter().map(|b| (b.year, b.start.clone(), b.rows)).collect();
        let wanted: Vec<(i32, String, u64)> = years
            .iter()
            .map(|(y, r)| (*y, date::iso(store.calendar()[r.start]), r.len() as u64))
            .collect();
        if found != wanted {
            self.error(
                &vpath,
                format!(
                    "grid {}: blocks {found:?} are not the calendar's years {wanted:?}",
                    spec.name
                ),
            );
            return false;
        }
        let field = match store.field::<T>(spec.name) {
            Ok(f) => f,
            Err(e) => {
                self.error(&vpath, e.to_string());
                return false;
            }
        };
        if !self.options.values {
            return true;
        }
        let codes = store.codes();
        for (block, entry) in field.blocks().iter().zip(&entry.blocks) {
            let (mut range, mut empty) = (Tally::new(), Tally::new());
            for c in 0..block.cols {
                let column = block.column(c);
                for (r, &v) in column.iter().enumerate() {
                    if v.is_fill(spec.fill) {
                        continue;
                    }
                    let x = v.as_f64();
                    let fine = match spec.values {
                        Values::Positive => x.is_finite() && x > 0.0,
                        Values::NonNegative => x.is_finite() && x >= 0.0,
                        Values::OneOf(set) => set.contains(&(x as i64)),
                    };
                    let at = || format!("{} {} = {v:?}", date::iso(store.calendar()[block.start + r]), codes[c]);
                    if !fine {
                        range.add(at);
                    } else if absent[c] {
                        empty.add(at);
                    }
                }
            }
            self.report.cells += (block.rows * block.cols) as u64;
            self.tally(
                &entry.path,
                &format!("{} values outside the field's range", spec.name),
                range,
            );
            self.tally(&entry.path, "values of codes the version does not hold", empty);
            if block.cols > 0 && block.column(block.cols - 1).iter().all(|v| v.is_fill(spec.fill)) {
                self.warn(
                    &entry.path,
                    "its last column holds only the fill: the block is wider than it needs to be",
                );
            }
        }
        true
    }

    /// The fields against each other, year by year: a bar has all its prices, a status and a limit state.
    fn cross(&mut self, store: &Store, vpath: &str) {
        let fields = (
            store.field::<i32>("close"),
            store.field::<i8>("status"),
            store.field::<i8>("limit_state"),
            store.field::<i32>("limit_up"),
            store.field::<i32>("limit_down"),
            store.field::<i64>("volume"),
        );
        let (Ok(close), Ok(status), Ok(state), Ok(up), Ok(down), Ok(volume)) = fields else {
            return self.error(vpath, "the fields could not be read together");
        };
        let others: Vec<_> = ["open", "high", "low"]
            .iter()
            .filter_map(|n| store.field::<i32>(n).ok())
            .collect();
        let preclose = store.field::<i32>("preclose").ok();
        let source = store.field::<i8>("preclose_source").ok();
        let (amount, turn) = (store.field::<f64>("amount").ok(), store.field::<f64>("turn").ok());
        let (mut traded, mut bar, mut limit, mut price) = (Tally::new(), Tally::new(), Tally::new(), Tally::new());
        let mut sourced = Tally::new();
        let codes = store.codes();
        for (_, rows) in year_ranges(store.calendar()) {
            if self.halts() {
                return;
            }
            let read = |r: Result<crate::read::Matrix<i32>, _>| r.ok();
            let Some(c) = read(close.matrix(rows.clone())) else {
                continue;
            };
            let (Ok(s), Ok(ls), Ok(u), Ok(d), Ok(v)) = (
                status.matrix(rows.clone()),
                state.matrix(rows.clone()),
                up.matrix(rows.clone()),
                down.matrix(rows.clone()),
                volume.matrix(rows.clone()),
            ) else {
                continue;
            };
            let o: Vec<_> = others.iter().filter_map(|f| f.matrix(rows.clone()).ok()).collect();
            let p = preclose.as_ref().and_then(|f| f.matrix(rows.clone()).ok());
            let a = amount.as_ref().and_then(|f| f.matrix(rows.clone()).ok());
            let t = turn.as_ref().and_then(|f| f.matrix(rows.clone()).ok());
            let src = source.as_ref().and_then(|f| f.matrix(rows.clone()).ok());
            for (col, code) in codes.iter().enumerate().take(c.cols()) {
                for row in 0..c.rows() {
                    let has = c.get(row, col) != NA_I32;
                    let at = || format!("{} {}", date::iso(store.calendar()[rows.start + row]), code);
                    if has != (s.get(row, col) == TRADED) {
                        traded.add(at);
                    }
                    let parts = o.iter().all(|m| (m.get(row, col) != NA_I32) == has)
                        && (v.get(row, col) != NA_I64) == has
                        && (has || p.as_ref().is_none_or(|m| m.get(row, col) == NA_I32))
                        && (has || a.as_ref().is_none_or(|m| m.get(row, col).is_nan()))
                        && (has || t.as_ref().is_none_or(|m| m.get(row, col).is_nan()));
                    if !parts {
                        bar.add(at);
                    }
                    if has != (ls.get(row, col) != NO_BAR) {
                        limit.add(at);
                    }
                    if let (Some(p), Some(src)) = (&p, &src)
                        && !source_agrees(p.get(row, col), src.get(row, col))
                    {
                        sourced.add(at);
                    }
                    let limited = ls.get(row, col) == LIMITED;
                    if (u.get(row, col) != NA_I32) != limited || (d.get(row, col) != NA_I32) != limited {
                        price.add(at);
                    }
                }
            }
        }
        self.tally(
            vpath,
            "cells where status says traded and close is missing, or the other way round",
            traded,
        );
        self.tally(vpath, "cells where some bar field is there without the others", bar);
        self.tally(vpath, "cells where limit_state and the bar disagree", limit);
        self.tally(
            vpath,
            "cells whose preclose_source does not fit their preclose (a code without a preclose, none with one, or a \
             derived preclose not in whole fen)",
            sourced,
        );
        self.tally(
            vpath,
            "cells with limit prices where limit_state is not 1, or none where it is",
            price,
        );
    }
}

/// A preclose and its source code: a code exactly where there is a preclose, and a derived preclose in whole fen (it is
/// rounded to the fen before it is stored).
/// A delisting is null exactly for a code that has not left; else a known kind by the rule, or one of the override
/// kinds with non-empty evidence and source.
fn delisting_fits(delisting: Option<&Delisting>, left: bool) -> bool {
    let Some(d) = delisting else { return !left };
    let text = |t: &Option<String>| t.as_deref().is_some_and(|t| !t.trim().is_empty());
    left && match d.by.as_str() {
        "rule" => delistings::KINDS.contains(&d.kind.as_str()) && d.evidence.is_none() && d.source.is_none(),
        "override" => delistings::KINDS[..3].contains(&d.kind.as_str()) && text(&d.evidence) && text(&d.source),
        _ => false,
    }
}

fn source_agrees(preclose: i32, source: i8) -> bool {
    match (preclose == NA_I32, source) {
        (true, s) => s == PRECLOSE_NONE,
        (false, PRECLOSE_SOURCED) => true,
        (false, s) => s != PRECLOSE_NONE && preclose % 10 == 0,
    }
}

fn valid_code(code: &Code) -> bool {
    let text = code_str(code);
    code_bytes(text).is_some_and(|b| b == *code)
}

/// An error for the first of files, each a path and its sha256, that is gone or not what was written.
pub(crate) fn unchanged(root: &Path, files: &[(&str, &str)]) -> error::Result<()> {
    let checked = files.par_iter().map(|(rel, sha256)| {
        let path = root.join(rel);
        match hash_file(&path).at(&path)? == *sha256 {
            true => Ok(()),
            false => Err(format_error(&path, "changed since it was written")),
        }
    });
    checked.collect::<Vec<_>>().into_iter().collect()
}

pub(crate) fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::hash_file;
    use crate::tests::TempDir;

    #[test]
    fn a_file_longer_than_the_read_buffer_hashes_whole() {
        let dir = TempDir::new("hash-file");
        let path = dir.path().join("three-mib.bin");
        let bytes: Vec<u8> = (0..=255u8).cycle().take(256 * 12_289).collect(); // 3 MiB + 256: three reads and a bit
        std::fs::write(&path, &bytes).unwrap();
        // hashlib.sha256(bytes(range(256)) * 12289).hexdigest()
        let digest = "679361bf172a2b2f3d48919ee7b2b6fea9cf6e351005736ac7274ac8fde4e0f2";
        assert_eq!(hash_file(&path).unwrap(), digest);
    }
}
