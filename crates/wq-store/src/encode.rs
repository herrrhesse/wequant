//! The bytes of grid blocks and table files: one canonical encoding, so the same content always has the same sha256.

use sha2::{Digest as _, Sha256};

use crate::dtype::{DType, Element, GridElement};
use crate::error::{Error, Result};
use crate::header::{COLUMN_ENTRY_BYTES, HEADER_BYTES, Header, Kind, table_layout};

/// A grid block file: rows days from start_day (days since 1970-01-01) × cols codes, data column by column.
pub fn grid_bytes<T: GridElement>(start_day: i32, rows: usize, cols: usize, data: &[T]) -> Vec<u8> {
    assert_eq!(
        data.len(),
        rows * cols,
        "{rows} × {cols} block from {} values",
        data.len()
    );
    let header = Header::grid(T::DTYPE, rows as u64, cols as u64, i64::from(start_day));
    let payload: &[u8] = bytemuck::cast_slice(data);
    let mut out = Vec::with_capacity(HEADER_BYTES + payload.len());
    out.extend_from_slice(&header.encode());
    out.extend_from_slice(payload);
    out
}

/// The columns of a table file, built one by one.
#[derive(Clone, Debug, Default)]
pub struct TableData {
    rows: usize,
    columns: Vec<(String, DType, Vec<u8>)>,
}

impl TableData {
    pub fn new(rows: usize) -> TableData {
        TableData {
            rows,
            columns: Vec::new(),
        }
    }

    /// Add a column; Error::Invalid when it has not rows values or its name is not 1 to 16 ASCII characters.
    pub fn column<T: Element>(mut self, name: &str, values: &[T]) -> Result<TableData> {
        if values.len() != self.rows {
            return Err(Error::Invalid(format!(
                "column {name} has {} values, the table {} rows",
                values.len(),
                self.rows
            )));
        }
        if name.is_empty() || name.len() > 16 || !name.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::Invalid(format!(
                "column name {name:?} is not 1 to 16 ASCII characters"
            )));
        }
        self.columns
            .push((name.to_string(), T::DTYPE, bytemuck::cast_slice(values).to_vec()));
        Ok(self)
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn schema(&self) -> Vec<(&str, DType)> {
        self.columns.iter().map(|(n, d, _)| (n.as_str(), *d)).collect()
    }

    /// Add the columns of another table of as many rows.
    pub fn beside(mut self, other: TableData) -> TableData {
        assert_eq!(self.rows, other.rows, "rows of one table");
        self.columns.extend(other.columns);
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
        let dtypes: Vec<DType> = self.columns.iter().map(|c| c.1).collect();
        let (offsets, length) = table_layout(self.rows as u64, &dtypes);
        let header = Header {
            kind: Kind::Table,
            rows: self.rows as u64,
            cols: self.columns.len() as u64,
            start: 0,
            payload: length - 64,
        };
        let mut out = vec![0u8; length as usize];
        out[..HEADER_BYTES].copy_from_slice(&header.encode());
        for (i, ((name, dtype, data), offset)) in self.columns.iter().zip(&offsets).enumerate() {
            let entry = HEADER_BYTES + i * COLUMN_ENTRY_BYTES;
            out[entry..entry + name.len()].copy_from_slice(name.as_bytes());
            out[entry + 16] = dtype.code();
            out[entry + 24..entry + 32].copy_from_slice(&offset.to_le_bytes());
            out[*offset as usize..*offset as usize + data.len()].copy_from_slice(data);
        }
        out
    }
}

/// sha256 of bytes, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The sha256 of bytes that come in pieces.
#[derive(Default)]
pub struct Digest(Sha256);

impl Digest {
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Lowercase hex.
    pub fn hex(self) -> String {
        hex(&self.0.finalize())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 15)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sha256_hex;

    #[test]
    fn sha256_hex_gives_the_fips_180_2_digests() {
        let a_million = vec![b'a'; 1_000_000];
        let cases: [(&[u8], &str); 4] = [
            (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                &a_million,
                "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            ),
        ];
        for (bytes, digest) in cases {
            assert_eq!(sha256_hex(bytes), digest, "{} bytes", bytes.len());
        }
    }
}
