//! A text file line by line, in UTF-8 (with or without a byte order mark) or GBK, whichever it is written in.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::ops::Range;
use std::path::{Path, PathBuf};

use encoding_rs::GBK;

use super::{Failure, Refused};

const BUFFER: usize = 1 << 20;
const MARK: &str = "\u{feff}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Gbk,
}

impl Encoding {
    /// The line in it; None for bytes that are none. A NUL is in no text file: such a file is another kind's, UTF-16
    /// among them.
    fn decode(self, line: &[u8]) -> Option<Cow<'_, str>> {
        if line.contains(&0) {
            return None;
        }
        match self {
            Encoding::Utf8 => std::str::from_utf8(line).ok().map(Cow::Borrowed),
            Encoding::Gbk => GBK.decode_without_bom_handling_and_without_replacement(line),
        }
    }

    /// What a file is written in: UTF-8 where every line reads as that, else GBK. Refused with the line from which on
    /// it can be neither. A comma, a quote and a line's end are the same byte in both, and part of no other character.
    pub fn of(path: &Path, on: &mut dyn FnMut(u64) -> Result<(), Failure>) -> Result<Encoding, Failure> {
        let mut lines = Bytes::open(path)?;
        let mut left = vec![Encoding::Utf8, Encoding::Gbk];
        while let Some(line) = lines.next()? {
            left.retain(|encoding| encoding.decode(line).is_some());
            if left.is_empty() {
                let (path, line) = (path.to_path_buf(), lines.number);
                return Err(Refused::Encoding { path, line }.into());
            }
            if lines.number.is_multiple_of(super::ROWS_A_REPORT) {
                on(std::mem::take(&mut lines.read))?;
            }
        }
        on(lines.read)?;
        Ok(left[0])
    }
}

/// A file's lines as they are, without their ends.
struct Bytes {
    path: PathBuf,
    file: BufReader<File>,
    line: Vec<u8>,
    /// The line's number, the first one 1.
    number: usize,
    /// The bytes read since this was last taken.
    read: u64,
}

impl Bytes {
    fn open(path: &Path) -> Result<Bytes, Failure> {
        let file = File::open(path).map_err(|error| failed(path, error))?;
        Ok(Bytes {
            path: path.into(),
            file: BufReader::with_capacity(BUFFER, file),
            line: Vec::new(),
            number: 0,
            read: 0,
        })
    }

    fn next(&mut self) -> Result<Option<&[u8]>, Failure> {
        self.line.clear();
        let read = self.file.read_until(b'\n', &mut self.line);
        let read = read.map_err(|error| failed(&self.path, error))?;
        self.number += 1;
        self.read += read as u64;
        let end = self.line.iter().rposition(|b| !matches!(b, b'\n' | b'\r'));
        Ok((read > 0).then(|| &self.line[..end.map_or(0, |at| at + 1)]))
    }
}

fn failed(path: &Path, error: io::Error) -> Failure {
    let path = path.to_path_buf();
    Refused::Io { path, error }.into()
}

/// A file's lines, in an encoding known already.
pub struct Lines {
    bytes: Bytes,
    encoding: Encoding,
}

impl Lines {
    pub fn open(path: &Path, encoding: Encoding) -> Result<Lines, Failure> {
        Ok(Lines {
            bytes: Bytes::open(path)?,
            encoding,
        })
    }

    /// The next line and its number.
    pub fn next(&mut self) -> Result<Option<(usize, Cow<'_, str>)>, Failure> {
        let (path, encoding) = (self.bytes.path.clone(), self.encoding);
        let number = self.bytes.number + 1;
        let Some(line) = self.bytes.next()? else {
            return Ok(None);
        };
        let text = encoding.decode(line).ok_or(Refused::Changed(path))?;
        Ok(Some((number, without_mark(text, number))))
    }

    /// The bytes read since this was last asked.
    pub fn read(&mut self) -> u64 {
        std::mem::take(&mut self.bytes.read)
    }
}

fn without_mark(text: Cow<'_, str>, number: usize) -> Cow<'_, str> {
    match text {
        Cow::Borrowed(text) if number == 1 => Cow::Borrowed(text.strip_prefix(MARK).unwrap_or(text)),
        text => text,
    }
}

/// Where a line's cells are, without the spaces around them and the quotes around those; a comma in quotes is part of
/// its cell.
pub fn split(line: &str, cells: &mut Vec<Range<usize>>) {
    cells.clear();
    let (mut from, mut quoted) = (0, false);
    for (at, byte) in line.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => {
                cells.push(trimmed(line, from..at));
                from = at + 1;
            }
            _ => {}
        }
    }
    cells.push(trimmed(line, from..line.len()));
}

fn trimmed(line: &str, cell: Range<usize>) -> Range<usize> {
    let text = line[cell.clone()].trim_start();
    let start = cell.end - text.len();
    let text = text.trim_end();
    let quoted = text.len() >= 2 && text.starts_with('"') && text.ends_with('"');
    let edge = usize::from(quoted);
    start + edge..start + text.len() - edge
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(line: &str) -> Vec<&str> {
        let mut found = Vec::new();
        split(line, &mut found);
        found.into_iter().map(|cell| &line[cell]).collect()
    }

    #[test]
    fn a_line_is_split_at_the_commas_outside_quotes() {
        assert_eq!(cells(r#"600000.SH, 1.5 ,,"a,b""#), ["600000.SH", "1.5", "", "a,b"]);
        assert_eq!(cells(""), [""]);
    }
}
