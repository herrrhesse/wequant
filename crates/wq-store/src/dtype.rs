//! Element types of the .bin files and the values a missing cell reads as.

use std::fmt::Debug;

/// The element type of a grid or of a table column; the code is the byte in the file header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DType {
    I8,
    I16,
    I32,
    I64,
    F64,
    U32,
    /// 16 bytes of ASCII, zero-padded on the right: a security or index code.
    S16,
}

impl DType {
    pub const ALL: [DType; 7] = [
        DType::I8,
        DType::I16,
        DType::I32,
        DType::I64,
        DType::F64,
        DType::U32,
        DType::S16,
    ];

    pub fn code(self) -> u8 {
        match self {
            DType::I8 => 1,
            DType::I16 => 2,
            DType::I32 => 3,
            DType::I64 => 4,
            DType::F64 => 5,
            DType::U32 => 6,
            DType::S16 => 7,
        }
    }

    pub fn from_code(code: u8) -> Option<DType> {
        DType::ALL.into_iter().find(|d| d.code() == code)
    }

    /// Bytes per element.
    pub fn size(self) -> usize {
        match self {
            DType::I8 => 1,
            DType::I16 => 2,
            DType::I32 | DType::U32 => 4,
            DType::I64 | DType::F64 => 8,
            DType::S16 => 16,
        }
    }

    /// The name the version files and the format document use.
    pub fn name(self) -> &'static str {
        match self {
            DType::I8 => "i8",
            DType::I16 => "i16",
            DType::I32 => "i32",
            DType::I64 => "i64",
            DType::F64 => "f64",
            DType::U32 => "u32",
            DType::S16 => "s16",
        }
    }

    pub fn from_name(name: &str) -> Option<DType> {
        DType::ALL.into_iter().find(|d| d.name() == name)
    }
}

/// A security or index code as the files hold it.
pub type Code = [u8; 16];

/// The code as text: the bytes before the first zero.
pub fn code_str(code: &Code) -> &str {
    let end = code.iter().position(|&b| b == 0).unwrap_or(code.len());
    std::str::from_utf8(&code[..end]).unwrap_or("")
}

/// The code's 16 bytes; None when it is empty, longer than 16 bytes or not printable ASCII.
pub fn code_bytes(code: &str) -> Option<Code> {
    let bytes = code.as_bytes();
    if bytes.is_empty() || bytes.len() > 16 || !bytes.iter().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut out = [0u8; 16];
    out[..bytes.len()].copy_from_slice(bytes);
    Some(out)
}

/// A type a .bin file can hold.
pub trait Element: bytemuck::Pod + PartialEq + Debug + Send + Sync + 'static {
    const DTYPE: DType;
}

impl Element for i8 {
    const DTYPE: DType = DType::I8;
}
impl Element for i16 {
    const DTYPE: DType = DType::I16;
}
impl Element for i32 {
    const DTYPE: DType = DType::I32;
}
impl Element for i64 {
    const DTYPE: DType = DType::I64;
}
impl Element for f64 {
    const DTYPE: DType = DType::F64;
}
impl Element for u32 {
    const DTYPE: DType = DType::U32;
}
impl Element for Code {
    const DTYPE: DType = DType::S16;
}

/// The value a cell without data reads as: an integer, or NaN.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Int(i64),
    Nan,
}

/// A type a grid can hold: a number with a fill value.
pub trait GridElement: Element + Copy {
    fn from_fill(fill: Fill) -> Self;
    /// True when the value is the fill (for f64: any NaN).
    fn is_fill(self, fill: Fill) -> bool;
    /// The value as an integer (ints) or a float (f64), for range checks.
    fn as_f64(self) -> f64;
}

macro_rules! int_grid {
    ($($t:ty),*) => {$(
        impl GridElement for $t {
            fn from_fill(fill: Fill) -> Self {
                match fill {
                    Fill::Int(v) => v as $t,
                    Fill::Nan => panic!("an integer grid has no NaN fill"),
                }
            }
            fn is_fill(self, fill: Fill) -> bool {
                matches!(fill, Fill::Int(v) if i64::from(self) == v)
            }
            fn as_f64(self) -> f64 {
                self as f64
            }
        }
    )*};
}
int_grid!(i8, i16, i32, i64);

impl GridElement for f64 {
    fn from_fill(fill: Fill) -> Self {
        match fill {
            Fill::Int(v) => v as f64,
            Fill::Nan => f64::NAN,
        }
    }
    fn is_fill(self, fill: Fill) -> bool {
        match fill {
            Fill::Nan => self.is_nan(),
            Fill::Int(v) => self == v as f64,
        }
    }
    fn as_f64(self) -> f64 {
        self
    }
}
