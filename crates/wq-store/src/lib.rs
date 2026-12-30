//! The App's local data format (docs/app-format.md): one days × codes matrix per field, in year blocks, mapped
//! read-only; immutable content-addressed files; versions committed atomically, one writer at a time; at most four
//! kept (current, previous, candidate, reliable: [`roles`]); and the validator every writer's output must pass.
//!
//! Reading: [`Store::open`] → [`Store::field`] → [`Field::matrix`]. Writing: [`Writer::begin`] → `put_*` →
//! [`Writer::commit`]. Roles: [`advance`], and [`change`] for what the user changes. Checking: [`validate`], and
//! [`record_check`] for the check record a candidate needs.

#[cfg(target_endian = "big")]
compile_error!("wq-store maps little-endian files as they are; big-endian targets are not supported");

mod absent_rows;
mod change;
mod check;
mod clean;
pub mod date;
pub mod delistings;
mod dtype;
mod encode;
mod error;
pub mod fields;
mod first_build;
pub mod header;
pub mod issue_kinds;
mod lock;
mod mmap;
pub mod name;
pub mod npy;
pub mod preclose;
pub mod pytext;
pub mod pyunicode;
mod read;
mod rebuild;
mod record;
pub mod relocate;
pub mod roles;
pub mod scope;
#[cfg(feature = "test-clock")]
pub mod test_clock;
mod trading_days;
mod validate;
pub mod version;
pub mod views;
mod write;

#[cfg(test)]
mod tests;

pub use absent_rows::{ABSENT_ROWS, AbsentRows};
pub use change::{Action, Change, change};
pub use check::{CHECK_FORMAT, CheckRecord, read_check, record_check, record_check_until};
pub use clean::{Collected, Usage, gc, has_data_files, has_versions, is_blank, removable, usage};
pub use delistings::Delisting;
pub use dtype::{Code, DType, Element, Fill, GridElement, code_bytes, code_str};
pub use encode::{Digest, TableData, grid_bytes, sha256_hex};
pub use error::{Error, Refusal, Result};
pub use first_build::{BUILD, BuildPlan, Unfinished, finish_first, unfinished};
pub use lock::WriteLock;
pub use read::{
    Block, Field, Matrix, SecuritiesDoc, Security, Store, Table, read_manifest, read_version, version_digest,
};
pub use rebuild::{Found, Rebuilt, rebuild_manifest};
pub use record::{Part, PartTable, RECORD_FORMAT, RUNS, RecordFile, record_bytes, record_format};
pub use roles::{Advanced, Changed, advance};
pub use trading_days::{Published, TRADING_DAYS, TradingDays};
pub use validate::{Level, Options, Problem, Report, trouble, validate, validate_version, validate_with};
pub use write::{VersionMeta, Writer, issue_lines, year_ranges};
