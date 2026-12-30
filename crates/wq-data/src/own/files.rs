//! The files a user names: each one's kind, and its lines after the first.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::row::{Broken, Header, Row};
use super::text::{Encoding, Lines};
use super::{Failure, ROWS_A_REPORT, Refused};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bars,
    Securities,
    /// No CSV file, or an empty one: not read.
    Other,
}

/// One of the files, as the user is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub name: String,
    pub kind: Kind,
    /// Without the first line and empty ones.
    pub rows: usize,
}

/// Hears how many more bytes are read, and says whether to go on.
pub type On<'a> = &'a mut dyn FnMut(u64) -> Result<(), Failure>;

/// A CSV file that has a first line.
#[derive(Debug)]
pub struct Source {
    path: PathBuf,
    encoding: Encoding,
    stamp: Stamp,
    pub header: Header,
}

/// What tells that a file is still the same.
type Stamp = (u64, Option<SystemTime>);

fn stamp(path: &Path) -> Result<Stamp, Failure> {
    let about = fs::metadata(path).map_err(|error| failed(path, error))?;
    Ok((about.len(), about.modified().ok()))
}

fn failed(path: &Path, error: std::io::Error) -> Failure {
    let path = path.to_path_buf();
    match error.kind() {
        std::io::ErrorKind::NotFound => Refused::Missing(path),
        _ => Refused::Io { path, error },
    }
    .into()
}

fn has_ending(path: &Path, ending: &str) -> bool {
    path.extension().is_some_and(|found| found.eq_ignore_ascii_case(ending))
}

/// The files the paths name, each once: a folder's own, by name, without those of its subfolders. Refused where one is
/// a Parquet file.
pub fn named(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Failure> {
    let mut found = Vec::new();
    for path in paths {
        if !fs::metadata(path).map_err(|error| failed(path, error))?.is_dir() {
            found.push(path.clone());
            continue;
        }
        let entries = fs::read_dir(path).map_err(|error| failed(path, error))?;
        let mut inside = Vec::new();
        for entry in entries {
            inside.push(entry.map_err(|error| failed(path, error))?.path());
        }
        inside.retain(|path| path.is_file() || has_ending(path, "parquet"));
        inside.sort();
        found.extend(inside);
    }
    if let Some(parquet) = found.iter().find(|path| has_ending(path, "parquet")) {
        return Err(Refused::Parquet(parquet.clone()).into());
    }
    let mut seen = HashSet::new();
    found.retain(|path| seen.insert(fs::canonicalize(path).unwrap_or_else(|_| path.clone())));
    Ok(found)
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// How many bytes the CSV files among these have.
pub fn size(paths: &[PathBuf]) -> Result<u64, Failure> {
    let csv = paths.iter().filter(|path| has_ending(path, "csv"));
    csv.map(|path| Ok(stamp(path)?.0)).sum()
}

impl Source {
    /// The file at path; None for one that is no CSV file or has no line.
    pub fn open(path: &Path, on: On) -> Result<Option<Source>, Failure> {
        if !has_ending(path, "csv") {
            return Ok(None);
        }
        let stamp = stamp(path)?;
        let encoding = Encoding::of(path, on)?;
        let mut lines = Lines::open(path, encoding)?;
        let first = lines.next()?;
        Ok(first.map(|(_, line)| Source {
            path: path.into(),
            encoding,
            stamp,
            header: Header::read(&line),
        }))
    }

    pub fn name(&self) -> String {
        name(&self.path)
    }

    /// Each line after the first that is not empty, with its number. Refused where the file is no longer the same.
    pub fn lines(&self, on: On, each: &mut dyn FnMut(usize, &str)) -> Result<(), Failure> {
        if stamp(&self.path)? != self.stamp {
            return Err(Refused::Changed(self.path.clone()).into());
        }
        let mut lines = Lines::open(&self.path, self.encoding)?;
        lines.next()?;
        while let Some((number, line)) = lines.next()? {
            if !line.bytes().all(|b| matches!(b, b',' | b' ' | b'\t')) {
                each(number, &line);
            }
            if number.is_multiple_of(ROWS_A_REPORT) {
                on(lines.read())?;
            }
        }
        on(lines.read())
    }

    /// Each row of daily bars, with its line's number and the line; none of a file of another kind.
    pub fn bars(&self, today: i32, on: On, each: &mut dyn FnMut(usize, Result<Row, Broken>)) -> Result<(), Failure> {
        let Header::Bars(columns) = &self.header else {
            return Ok(());
        };
        let mut buffer = Vec::new();
        self.lines(on, &mut |number, line| {
            each(number, columns.row(line, &mut buffer, today))
        })
    }
}
