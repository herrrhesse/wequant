//! The 64-byte header every .bin file starts with, and the column directory of a table file (docs/app-format.md).
//!
//! ```text
//! offset size  field
//!  0      8    magic "WQSTORE\0"
//!  8      2    u16 format version (1)
//! 10      1    u8 kind: 1 grid, 2 table
//! 11      1    u8 dtype code (grid); 0 (table)
//! 12      4    zero
//! 16      8    u64 rows: trading days of the block (grid), records (table)
//! 24      8    u64 cols: codes of the block (grid), columns (table)
//! 32      8    i64 start: the block's first trading day as days since 1970-01-01 (grid); 0 (table)
//! 40      8    u64 payload bytes after the header
//! 48     16    zero
//! ```
//! All numbers little-endian. A grid's payload is rows × cols elements, column by column. A table's payload is a
//! directory of cols 32-byte entries (name: 16 bytes ASCII zero-padded, dtype u8, 7 zero bytes, u64 offset from the
//! start of the file), then each column's rows elements at its offset, every column starting on a multiple of 8 and
//! padded with zeros to one.

use crate::dtype::DType;

pub const MAGIC: [u8; 8] = *b"WQSTORE\0";
pub const FORMAT: u16 = 1;
pub const HEADER_BYTES: usize = 64;
pub const COLUMN_ENTRY_BYTES: usize = 32;
pub const KIND_GRID: u8 = 1;
pub const KIND_TABLE: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grid(DType),
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: Kind,
    pub rows: u64,
    pub cols: u64,
    pub start: i64,
    pub payload: u64,
}

impl Header {
    pub fn grid(dtype: DType, rows: u64, cols: u64, start: i64) -> Header {
        Header {
            kind: Kind::Grid(dtype),
            rows,
            cols,
            start,
            payload: rows * cols * dtype.size() as u64,
        }
    }

    pub fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut out = [0u8; HEADER_BYTES];
        out[0..8].copy_from_slice(&MAGIC);
        out[8..10].copy_from_slice(&FORMAT.to_le_bytes());
        let (kind, dtype) = match self.kind {
            Kind::Grid(d) => (KIND_GRID, d.code()),
            Kind::Table => (KIND_TABLE, 0),
        };
        out[10] = kind;
        out[11] = dtype;
        out[16..24].copy_from_slice(&self.rows.to_le_bytes());
        out[24..32].copy_from_slice(&self.cols.to_le_bytes());
        out[32..40].copy_from_slice(&self.start.to_le_bytes());
        out[40..48].copy_from_slice(&self.payload.to_le_bytes());
        out
    }

    /// The header at the start of bytes; Err says what is wrong with it.
    pub fn decode(bytes: &[u8]) -> Result<Header, String> {
        if bytes.len() < HEADER_BYTES {
            return Err(format!(
                "{} bytes, shorter than the {HEADER_BYTES}-byte header",
                bytes.len()
            ));
        }
        if bytes[0..8] != MAGIC {
            return Err(format!("magic {:?} is not {:?}", &bytes[0..8], MAGIC));
        }
        let format = u16::from_le_bytes([bytes[8], bytes[9]]);
        if format != FORMAT {
            return Err(format!("format version {format}, this reader knows {FORMAT}"));
        }
        let kind = match (bytes[10], bytes[11]) {
            (KIND_GRID, code) => Kind::Grid(DType::from_code(code).ok_or(format!("unknown dtype code {code}"))?),
            (KIND_TABLE, 0) => Kind::Table,
            (KIND_TABLE, code) => return Err(format!("a table header with dtype code {code}, not 0")),
            (kind, _) => return Err(format!("unknown kind {kind}")),
        };
        if bytes[12..16].iter().chain(&bytes[48..64]).any(|&b| b != 0) {
            return Err("reserved header bytes are not zero".into());
        }
        let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
        let header = Header {
            kind,
            rows: u64_at(16),
            cols: u64_at(24),
            start: u64_at(32) as i64,
            payload: u64_at(40),
        };
        if header.kind == Kind::Table && header.start != 0 {
            return Err(format!("a table header with start {}, not 0", header.start));
        }
        Ok(header)
    }

    /// The payload size the shape implies: rows × cols × size for a grid; None for a table (its directory decides).
    pub fn grid_payload(&self) -> Option<u64> {
        match self.kind {
            Kind::Grid(d) => self.rows.checked_mul(self.cols)?.checked_mul(d.size() as u64),
            Kind::Table => None,
        }
    }
}

/// One column of a table file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub dtype: DType,
    pub offset: u64,
}

pub fn align8(n: u64) -> u64 {
    n.div_ceil(8) * 8
}

/// The canonical offsets of columns of these types over rows records, and the file length they make.
pub fn table_layout(rows: u64, dtypes: &[DType]) -> (Vec<u64>, u64) {
    let mut at = (HEADER_BYTES + COLUMN_ENTRY_BYTES * dtypes.len()) as u64;
    let mut offsets = Vec::with_capacity(dtypes.len());
    for dtype in dtypes {
        offsets.push(at);
        at = align8(at + rows * dtype.size() as u64);
    }
    (offsets, at)
}

/// The column directory of a table file, checked against the canonical layout and the file length.
pub fn table_directory(bytes: &[u8], header: &Header) -> Result<Vec<ColumnInfo>, String> {
    let cols = usize::try_from(header.cols).map_err(|_| "too many columns".to_string())?;
    let directory_end = HEADER_BYTES
        .checked_add(cols.checked_mul(COLUMN_ENTRY_BYTES).ok_or("too many columns")?)
        .ok_or("too many columns")?;
    if bytes.len() < directory_end {
        return Err(format!(
            "{} bytes, shorter than the directory of {cols} columns",
            bytes.len()
        ));
    }
    let mut columns = Vec::with_capacity(cols);
    for i in 0..cols {
        let entry = &bytes[HEADER_BYTES + i * COLUMN_ENTRY_BYTES..HEADER_BYTES + (i + 1) * COLUMN_ENTRY_BYTES];
        let end = entry[..16].iter().position(|&b| b == 0).unwrap_or(16);
        if end == 0 || !entry[..end].iter().all(|b| b.is_ascii_graphic()) || entry[end..16].iter().any(|&b| b != 0) {
            return Err(format!("column {i} has a malformed name {:?}", &entry[..16]));
        }
        let name = String::from_utf8(entry[..end].to_vec()).expect("ascii");
        let dtype = DType::from_code(entry[16]).ok_or(format!("column {name}: unknown dtype code {}", entry[16]))?;
        if entry[17..24].iter().any(|&b| b != 0) {
            return Err(format!("column {name}: reserved bytes are not zero"));
        }
        let offset = u64::from_le_bytes(entry[24..32].try_into().expect("8 bytes"));
        columns.push(ColumnInfo { name, dtype, offset });
    }
    let dtypes: Vec<DType> = columns.iter().map(|c| c.dtype).collect();
    let (offsets, length) = table_layout(header.rows, &dtypes);
    for (column, offset) in columns.iter().zip(&offsets) {
        if column.offset != *offset {
            return Err(format!(
                "column {} at offset {}, the layout puts it at {offset}",
                column.name, column.offset
            ));
        }
    }
    if header.payload != length - HEADER_BYTES as u64 {
        return Err(format!(
            "header payload {} bytes, the columns make {}",
            header.payload,
            length - 64
        ));
    }
    if bytes.len() as u64 != length {
        return Err(format!("{} bytes, the header and columns make {length}", bytes.len()));
    }
    Ok(columns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_round_trips_and_rejects_damage() {
        let header = Header::grid(DType::I32, 242, 5300, 19_725);
        let bytes = header.encode();
        assert_eq!(Header::decode(&bytes), Ok(header));
        assert_eq!(header.grid_payload(), Some(242 * 5300 * 4));
        let mut bad = bytes;
        bad[0] = b'X';
        assert!(Header::decode(&bad).unwrap_err().contains("magic"));
        let mut bad = bytes;
        bad[11] = 99;
        assert!(Header::decode(&bad).unwrap_err().contains("dtype"));
        let mut bad = bytes;
        bad[60] = 1;
        assert!(Header::decode(&bad).unwrap_err().contains("reserved"));
        assert!(Header::decode(&bytes[..10]).is_err());
    }

    #[test]
    fn the_table_layout_aligns_every_column_to_8_bytes() {
        let (offsets, length) = table_layout(3, &[DType::I8, DType::F64, DType::S16]);
        assert_eq!(offsets, vec![64 + 96, 64 + 96 + 8, 64 + 96 + 8 + 24]);
        assert_eq!(length, 64 + 96 + 8 + 24 + 48);
    }
}
