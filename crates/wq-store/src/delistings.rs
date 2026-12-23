//! How meta/securities classifies a code that left the market (wequant.data.delistings), and the user's overrides
//! file that corrects the rule: where it lives in a data directory and the digest a version records of it.

use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::At;
use crate::version::VersionDoc;
use crate::{Result, sha256_hex};

/// The overrides file under a data directory, kept by the user with evidence.
pub const OVERRIDES: &str = "overrides/delisting.toml";

/// The kinds of a delisting; an override gives one of the first three.
pub const KINDS: [&str; 4] = ["forced", "merger", "suspension", "unknown"];

/// What classified a delisting: the rule, or an entry of the overrides file.
pub const BY: [&str; 2] = ["rule", "override"];

/// The key of a version's derived record holding the sha256 of the overrides file it was derived with (null: none).
pub const DIGEST_KEY: &str = "overrides";

/// The classification of a delisted code; meta/securities holds null for a code that has not left the market.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delisting {
    /// One of KINDS.
    pub kind: String,
    /// One of BY.
    pub by: String,
    /// An override's evidence and where it comes from; null for the rule.
    pub evidence: Option<String>,
    pub source: Option<String>,
}

/// The overrides file's bytes under root, None without one; an error where the system does not let it be looked for.
pub fn overrides_bytes(root: &Path) -> Result<Option<Vec<u8>>> {
    let path = root.join(OVERRIDES);
    match std::fs::metadata(&path) {
        Ok(found) if found.is_file() => std::fs::read(&path).at(&path).map(Some),
        Err(error) if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Err(error).at(&path),
        _ => Ok(None),
    }
}

/// The digest a version records of the overrides file's bytes: their sha256, None without a file.
pub fn digest(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(sha256_hex)
}

/// The digest a version recorded; a derived record without one counts as derived without a file.
pub fn recorded(doc: &VersionDoc) -> Option<String> {
    match doc.derived.get(DIGEST_KEY) {
        Some(Value::String(sha)) => Some(sha.clone()),
        _ => None,
    }
}

/// Whether root's overrides file is not the one the version was derived with.
pub fn changed(root: &Path, doc: &VersionDoc) -> Result<bool> {
    Ok(digest(overrides_bytes(root)?.as_deref()) != recorded(doc))
}
