//! The App's local data format (docs/app-format.md): one days × codes matrix per field, in year blocks, mapped
//! read-only; immutable content-addressed files; versions committed atomically, two kept, one writer at a time; and
//! the validator every writer's output must pass.
//!
//! Reading: [`Store::open`] → [`Store::field`] → [`Field::matrix`]. Writing: [`Writer::begin`] → `put_*` →
//! [`Writer::commit`]; [`rollback`] swaps the current and previous versions. Checking: [`validate`].

#[cfg(target_endian = "big")]
compile_error!("wq-store maps little-endian files as they are; big-endian targets are not supported");

pub mod date;
mod dtype;
mod encode;
mod error;
pub mod fields;
pub mod header;
mod lock;
mod mmap;
pub mod npy;
mod read;
mod validate;
pub mod version;
pub mod views;
mod write;

#[cfg(test)]
mod tests;

pub use dtype::{Code, DType, Element, Fill, GridElement, code_bytes, code_str};
pub use encode::{TableData, grid_bytes, sha256_hex};
pub use error::{Error, Result};
pub use read::{Block, Field, Matrix, SecuritiesDoc, Security, Store, Table, read_manifest, read_version};
pub use validate::{Level, Options, Problem, Report, validate, validate_with};
pub use write::{Collected, VersionMeta, Writer, gc, rollback, year_ranges};
