//! The file of one backtest record, runs/<id>.wqrun (docs/app-format.md, 回测记录): named parts behind a directory that
//! has the sha256 of each, so that a page reads, and checks, only the parts it shows. What the parts hold is for
//! wq_core::record and wq-service to know.
//!
//! ```text
//! offset size  field
//!  0      8    magic "WQRUN\0\0\0"
//!  8      2    u16 record format (record_format)
//! 10      6    zero
//! 16      8    u64 parts
//! 24      8    u64 bytes of the file
//! 32     32    sha256 of the 32 bytes above and the directory
//! 64           the directory, 64 bytes a part: name (16 bytes ASCII, zero-padded), u64 offset, u64 bytes, sha256
//! ```
//! Then the parts in the directory's order, each on a multiple of 8 and padded with zeros to one.

use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;
use sha2::{Digest as _, Sha256};

use crate::dtype::Element;
use crate::error::{At, Error, Result, format_error};
use crate::header::{ColumnInfo, Header, align8, table_directory};

/// The folder of a data directory that has the records.
pub const RUNS: &str = "runs";
/// The newest record format. This version goes on reading every older one: a record is never made again.
pub const RECORD_FORMAT: u16 = 2;
/// The parts that format 1 does not have, with the first format that does.
const SINCE: [(&str, u16); 1] = [("market", 2)];

const MAGIC: [u8; 8] = *b"WQRUN\0\0\0";
/// The header, and each entry of the directory.
const ENTRY: usize = 64;
const NAME: usize = 16;
const ENDS: &str = "ends in the middle";

/// The format of a record with these parts: the oldest that has them, so that older programs read what they can.
pub fn record_format<'p>(parts: impl IntoIterator<Item = &'p str>) -> u16 {
    let since = |part: &str| SINCE.iter().find(|(name, _)| *name == part);
    let formats = parts.into_iter().filter_map(since).map(|(_, format)| *format);
    formats.max().unwrap_or(1)
}

/// The bytes of a record file with these parts, in this order.
pub fn record_bytes(parts: &[(&str, Vec<u8>)]) -> Result<Vec<u8>> {
    let hashed: Vec<[u8; 32]> = parts.par_iter().map(|(_, bytes)| digest(bytes)).collect();
    let parts = parts.iter().zip(hashed);
    whole(parts.map(|((name, bytes), sha256)| (*name, Cow::Borrowed(&bytes[..]), sha256)))
}

/// The bytes of a record file with these parts, each with its sha256. One is let go once it is in the file: those of a
/// large record take as much memory as the file.
fn whole<'p>(parts: impl Iterator<Item = (&'p str, Cow<'p, [u8]>, [u8; 32])>) -> Result<Vec<u8>> {
    let parts: Vec<_> = parts.collect();
    let mut directory = Vec::with_capacity(parts.len() * ENTRY);
    let mut end = (ENTRY + parts.len() * ENTRY) as u64;
    for (i, (name, bytes, sha256)) in parts.iter().enumerate() {
        let taken = parts[..i].iter().any(|(other, ..)| other == name);
        if name.is_empty() || name.len() > NAME || !name.bytes().all(|b| b.is_ascii_graphic()) || taken {
            return Err(Error::Invalid(format!("{name:?} is no name for a record's part")));
        }
        let mut entry = [0; ENTRY];
        entry[..name.len()].copy_from_slice(name.as_bytes());
        entry[16..24].copy_from_slice(&end.to_le_bytes());
        entry[24..32].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        entry[32..].copy_from_slice(sha256);
        directory.extend_from_slice(&entry);
        end = align8(end + bytes.len() as u64);
    }
    let mut out = Vec::with_capacity(end as usize);
    out.extend_from_slice(&MAGIC);
    let format = record_format(parts.iter().map(|(name, ..)| *name));
    out.extend_from_slice(&format.to_le_bytes());
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&(parts.len() as u64).to_le_bytes());
    out.extend_from_slice(&end.to_le_bytes());
    let sha256 = Sha256::new().chain_update(&out).chain_update(&directory).finalize();
    out.extend_from_slice(&sha256);
    out.extend_from_slice(&directory);
    for (_, bytes, _) in parts {
        out.extend_from_slice(&bytes);
        out.resize(align8(out.len() as u64) as usize, 0);
    }
    Ok(out)
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A part, as the directory has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub bytes: u64,
    pub sha256: [u8; 32],
    offset: u64,
}

/// An open record: its directory is read and checked, each part when it is asked for. It stays the same record though
/// another takes its place meanwhile.
#[derive(Debug)]
pub struct RecordFile {
    path: PathBuf,
    source: Source,
    parts: Vec<Part>,
    /// Which parts in memory have their sha256: they are not hashed again.
    checked: Vec<AtomicBool>,
    bytes: u64,
}

#[derive(Debug)]
enum Source {
    File(File),
    /// Of a record that is not saved yet, or read whole.
    Bytes(Vec<u8>),
}

impl Source {
    fn read(&self, path: &Path, offset: u64, bytes: u64) -> Result<Cow<'_, [u8]>> {
        match self {
            Source::File(file) => read(file, path, offset, bytes).map(Cow::Owned),
            Source::Bytes(whole) => {
                let end = offset.checked_add(bytes).and_then(|end| usize::try_from(end).ok());
                let found = end.and_then(|end| whole.get(offset as usize..end));
                found.map(Cow::Borrowed).ok_or_else(|| format_error(path, ENDS))
            }
        }
    }
}

impl RecordFile {
    pub fn open(path: &Path) -> Result<RecordFile> {
        let file = File::open(path).at(path)?;
        let length = file.metadata().at(path)?.len();
        RecordFile::of(path, Source::File(file), length)
    }

    /// The record at path, read whole: who keeps it does not keep its file open, which Windows would not let go.
    pub fn load(path: &Path) -> Result<RecordFile> {
        let bytes = std::fs::read(path).at(path)?;
        let length = bytes.len() as u64;
        RecordFile::of(path, Source::Bytes(bytes), length)
    }

    /// The record with these parts, before it is saved.
    pub fn unsaved(parts: Vec<(&str, Vec<u8>)>) -> Result<RecordFile> {
        let hashed: Vec<[u8; 32]> = parts.par_iter().map(|(_, bytes)| digest(bytes)).collect();
        let parts = parts.into_iter().zip(hashed);
        let bytes = whole(parts.map(|((name, bytes), sha256)| (name, Cow::Owned(bytes), sha256)))?;
        let length = bytes.len() as u64;
        let record = RecordFile::of(Path::new("unsaved"), Source::Bytes(bytes), length)?;
        for checked in &record.checked {
            checked.store(true, Ordering::Relaxed);
        }
        Ok(record)
    }

    fn of(path: &Path, source: Source, length: u64) -> Result<RecordFile> {
        let damaged = |what: String| format_error(path, what);
        let head = source.read(path, 0, ENTRY as u64)?;
        if head[..8] != MAGIC {
            return Err(damaged("is no backtest record".into()));
        }
        let format = u16::from_le_bytes([head[8], head[9]]);
        if !(1..=RECORD_FORMAT).contains(&format) {
            return Err(Error::OtherFormat {
                path: path.to_path_buf(),
                what: "backtest record",
                found: u64::from(format),
                reads: u32::from(RECORD_FORMAT),
            });
        }
        let (count, bytes) = (u64_at(&head, 16), u64_at(&head, 24));
        let directory = source.read(path, ENTRY as u64, count.saturating_mul(ENTRY as u64))?;
        let sha256 = Sha256::new()
            .chain_update(&head[..32])
            .chain_update(&directory)
            .finalize();
        if sha256[..] != head[32..] {
            return Err(damaged(
                "its directory does not have the sha256 its header names".into(),
            ));
        }
        if length != bytes {
            return Err(damaged(format!("{length} bytes, its header names {bytes}")));
        }
        let parts: Vec<Part> = directory.as_chunks().0.iter().map(part_of).collect();
        let path = path.to_path_buf();
        drop(directory);
        Ok(RecordFile {
            path,
            source,
            checked: parts.iter().map(|_| AtomicBool::new(false)).collect(),
            parts,
            bytes,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The whole file's length.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The part called name, as long as it has the sha256 the directory names; None where the record has none.
    pub fn part(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
        let Some(at) = self.parts.iter().position(|part| part.name == name) else {
            return Ok(None);
        };
        let (part, checked) = (&self.parts[at], &self.checked[at]);
        let bytes = self.source.read(&self.path, part.offset, part.bytes)?;
        if checked.load(Ordering::Relaxed) {
            return Ok(Some(bytes));
        }
        if digest(&bytes) != part.sha256 {
            return Err(self.damaged(format!("its part {name} does not have the sha256 its directory names")));
        }
        checked.store(matches!(bytes, Cow::Borrowed(_)), Ordering::Relaxed);
        Ok(Some(bytes))
    }

    /// The bytes of the whole file, each of its parts checked, with other bytes for one of them if any are given.
    pub fn whole(&self, instead: Option<(&str, Vec<u8>)>) -> Result<Cow<'_, [u8]>> {
        let is_checked = || self.checked.iter().all(|checked| checked.load(Ordering::Relaxed));
        if let (Source::Bytes(whole), None, true) = (&self.source, &instead, is_checked()) {
            return Ok(Cow::Borrowed(whole));
        }
        let mut parts = Vec::with_capacity(self.parts.len());
        for of in &self.parts {
            let (bytes, sha256) = match &instead {
                Some((name, bytes)) if *name == of.name => (Cow::Borrowed(&bytes[..]), digest(bytes)),
                _ => (self.part(&of.name)?.unwrap_or_default(), of.sha256),
            };
            parts.push((&*of.name, bytes, sha256));
        }
        whole(parts.into_iter()).map(Cow::Owned)
    }

    /// The table called name; None where the record has none.
    pub fn table(&self, name: &str) -> Result<Option<PartTable<'_>>> {
        let Some(bytes) = self.part(name)? else { return Ok(None) };
        let failed = |why: String| self.damaged(format!("its table {name}: {why}"));
        let header = Header::decode(&bytes).map_err(failed)?;
        let columns = table_directory(&bytes, &header).map_err(failed)?;
        Ok(Some(PartTable {
            name: name.to_string(),
            path: self.path.clone(),
            rows: header.rows as usize, // no more than the bytes that are there
            columns,
            bytes,
        }))
    }

    /// That the content is not what a record has.
    pub fn damaged(&self, why: impl Into<String>) -> Error {
        format_error(&self.path, why)
    }
}

/// A table of a record, in memory.
#[derive(Debug)]
pub struct PartTable<'r> {
    name: String,
    path: PathBuf,
    rows: usize,
    columns: Vec<ColumnInfo>,
    bytes: Cow<'r, [u8]>,
}

impl PartTable<'_> {
    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn has(&self, column: &str) -> bool {
        self.columns.iter().any(|c| c.name == column)
    }

    pub fn column<T: Element>(&self, name: &str) -> Result<Vec<T>> {
        let of = self.values(name)?;
        Ok((0..self.rows).map(of).collect())
    }

    /// What a column has in each row, read when it is asked for.
    pub fn values<T: Element>(&self, name: &str) -> Result<impl Fn(usize) -> T + '_> {
        let column = self.columns.iter().find(|c| c.name == name && c.dtype == T::DTYPE);
        let column = column.ok_or_else(|| self.damaged(format!("has no column {name} of {}", T::DTYPE.name())))?;
        let from = column.offset as usize;
        let values = &self.bytes[from..from + self.rows * size_of::<T>()];
        Ok(|row| bytemuck::pod_read_unaligned(&values[row * size_of::<T>()..][..size_of::<T>()]))
    }

    /// That the content is not what this table has.
    pub fn damaged(&self, why: impl std::fmt::Display) -> Error {
        format_error(&self.path, format!("its table {} {why}", self.name))
    }
}

/// bytes of file from offset; a file that ends before them is damaged.
fn read(mut file: impl Read + Seek, path: &Path, offset: u64, bytes: u64) -> Result<Vec<u8>> {
    let mut found = Vec::new();
    file.seek(SeekFrom::Start(offset)).at(path)?;
    file.take(bytes).read_to_end(&mut found).at(path)?;
    match found.len() as u64 == bytes {
        true => Ok(found),
        false => Err(format_error(path, ENDS)),
    }
}

fn part_of(entry: &[u8; ENTRY]) -> Part {
    let name = entry[..NAME].split(|&b| b == 0).next().unwrap_or_default();
    Part {
        name: String::from_utf8_lossy(name).into_owned(),
        offset: u64_at(entry, 16),
        bytes: u64_at(entry, 24),
        sha256: entry[32..ENTRY].try_into().expect("32 bytes"),
    }
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::TableData;
    use crate::tests::TempDir;

    fn some_record() -> Vec<u8> {
        let days = TableData::new(3).column("date", &[5i32, 6, 9]).unwrap().bytes();
        record_bytes(&[
            ("run.json", b"{\"id\":1}!".to_vec()),
            ("daily", days),
            ("empty", Vec::new()),
        ])
        .unwrap()
    }

    /// What a reader of every part gets.
    fn read_whole(path: &Path) -> Result<Vec<Vec<u8>>> {
        let file = RecordFile::open(path)?;
        let parts = file.parts().iter();
        let bytes = |part: &Part| Ok(file.part(&part.name)?.unwrap().into_owned());
        parts.map(bytes).collect()
    }

    #[test]
    fn any_byte_that_changes_is_found_by_who_reads_its_part() {
        let (dir, record) = (TempDir::new("record"), some_record());
        let path = dir.path().join("a.wqrun");
        fs::write(&path, &record).unwrap();
        let whole = read_whole(&path).unwrap();
        let mut unseen = Vec::new();
        for at in 0..record.len() {
            let mut bytes = record.clone();
            bytes[at] ^= 0x81;
            fs::write(&path, bytes).unwrap();
            match read_whole(&path) {
                Err(Error::Format { .. } | Error::OtherFormat { .. }) => {}
                Err(error) => panic!("byte {at}: {error}"),
                Ok(parts) => {
                    assert_eq!(parts, whole, "byte {at}");
                    unseen.push(at);
                }
            }
        }
        let first = 4 * ENTRY + 9; // the end of run.json, which has 9 bytes
        assert_eq!(
            unseen,
            Vec::from_iter(first..first + 7),
            "only what fills up to a multiple of 8"
        );
    }

    #[test]
    fn a_record_that_is_not_as_long_as_it_says_is_damaged() {
        let (dir, record) = (TempDir::new("record"), some_record());
        let path = dir.path().join("a.wqrun");
        let longer = [&record[..], b"!"].concat();
        for bytes in (0..record.len()).map(|length| &record[..length]).chain([&longer[..]]) {
            fs::write(&path, bytes).unwrap();
            let found = RecordFile::open(&path).map(|file| file.bytes());
            assert!(
                matches!(found, Err(Error::Format { .. })),
                "{} bytes: {found:?}",
                bytes.len()
            );
        }
    }

    #[test]
    fn a_record_of_a_newer_wequant_is_told_from_a_damaged_one() {
        let (dir, mut record) = (TempDir::new("record"), some_record());
        record[8..10].copy_from_slice(&(RECORD_FORMAT + 1).to_le_bytes());
        let path = dir.path().join("a.wqrun");
        fs::write(&path, record).unwrap();
        let found = RecordFile::open(&path).map(|file| file.bytes());
        assert!(matches!(found, Err(Error::OtherFormat { .. })), "{found:?}");
    }

    /// The formats of docs/app-format.md: programs from before the market condition read every other record.
    #[test]
    fn a_record_is_of_the_oldest_format_that_has_its_parts() {
        let format = |parts: &[(&str, Vec<u8>)]| record_bytes(parts).unwrap()[8];
        let run = ("run.json", b"{}".to_vec());
        assert_eq!(format(&[run.clone(), ("exits", vec![])]), 1);
        assert_eq!(format(&[run, ("market", vec![])]), 2);
    }

    /// Whether it was just made, is in memory or in its file; a part that is damaged never gets into another file.
    #[test]
    fn a_record_with_another_part_is_the_one_made_with_it() {
        let (dir, record) = (TempDir::new("record"), some_record());
        let path = dir.path().join("a.wqrun");
        fs::write(&path, &record).unwrap();
        let parts = || {
            let file = RecordFile::open(&path).unwrap();
            let parts = file.parts().iter();
            parts
                .map(|part| (part.name.clone(), file.part(&part.name).unwrap().unwrap().into_owned()))
                .collect::<Vec<_>>()
        };
        let made = |instead: &[u8]| {
            let parts = parts();
            let of = |(name, bytes): &(String, Vec<u8>)| {
                if name == "run.json" {
                    instead.to_vec()
                } else {
                    bytes.clone()
                }
            };
            let parts: Vec<(&str, Vec<u8>)> = parts.iter().map(|part| (part.0.as_str(), of(part))).collect();
            RecordFile::unsaved(parts).unwrap()
        };
        let other = made(b"a longer text").whole(None).unwrap().into_owned();
        for file in [
            made(b"{\"id\":1}!"),
            RecordFile::load(&path).unwrap(),
            RecordFile::open(&path).unwrap(),
        ] {
            assert_eq!(file.whole(None).unwrap(), record);
            let instead = ("run.json", b"a longer text".to_vec());
            assert_eq!(file.whole(Some(instead)).unwrap(), other);
        }
        let mut damaged = record;
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, damaged).unwrap();
        for file in [RecordFile::load(&path).unwrap(), RecordFile::open(&path).unwrap()] {
            let instead = ("run.json", b"a longer text".to_vec());
            assert!(matches!(file.whole(Some(instead)), Err(Error::Format { .. })));
        }
    }

    #[test]
    fn an_open_record_stays_the_one_it_was_when_another_takes_its_place() {
        let dir = TempDir::new("record");
        let (path, other) = (dir.path().join("a.wqrun"), dir.path().join("b"));
        fs::write(&path, some_record()).unwrap();
        fs::write(&other, record_bytes(&[("run.json", b"another".to_vec())]).unwrap()).unwrap();
        let file = RecordFile::open(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        assert_eq!(*file.part("run.json").unwrap().unwrap(), *b"{\"id\":1}!");
    }

    #[test]
    fn each_part_needs_a_name_of_its_own_that_the_directory_can_hold() {
        for name in ["", "a-name-of-17-char", "价格", "a name", "twice"] {
            let made = record_bytes(&[("twice", Vec::new()), (name, Vec::new())]);
            assert!(matches!(made, Err(Error::Invalid(_))), "{name:?}");
        }
    }
}
