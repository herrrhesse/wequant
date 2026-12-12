//! The one place wq-store uses unsafe code: mapping a data file read-only.
//!
//! memmap2::Mmap::map is unsafe because the mapped bytes change, or the process faults, if another process modifies
//! or truncates the file while it is mapped. The data files of this format are content-addressed and immutable: a
//! writer creates each one under a temporary name, fsyncs it and renames it to <name>.<sha256>.bin; nothing opens an
//! existing data file for writing, and garbage collection deletes a file only after the versions that use it are gone
//! and no reader holds them (readers/<id>.lock). Deleting a mapped file leaves the mapping valid on Linux and fails on
//! Windows, so neither changes the bytes under a reader. A process that ignores the format and edits a data file in
//! place is outside what this module can defend against; the validator's sha256 check finds such files.
#![allow(unsafe_code)]

use std::fs::File;
use std::path::Path;

use memmap2::Mmap;

use crate::error::{At, Result};

/// Map the whole file read-only.
pub(crate) fn map(path: &Path) -> Result<Mmap> {
    let file = File::open(path).at(path)?;
    // SAFETY: data files are immutable once renamed into place (see the module documentation), so the mapping's
    // bytes stay what they were when mapped for as long as it lives.
    unsafe { Mmap::map(&file) }.at(path)
}
