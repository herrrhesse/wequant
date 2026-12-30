//! The request and result types of wequant/service/transfer.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// The file written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Exported {
    pub path: String,
    pub bytes: i64,
}

/// An archived run as one file, with its strategy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ExportRunRequest {
    #[schemars(length(min = 1))]
    pub id: String,
    /// Where to write it; null: <home>/exports/<id>.wqrun.
    #[serde(default)]
    pub path: Option<String>,
}

/// A file to import, as an export wrote it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ImportRequest {
    pub path: String,
}

/// The run the file held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RunImported {
    pub id: String,
    /// False: it was archived here already, with the same content.
    pub added: bool,
    /// The name it has here now: the one it had here, else the file's; null: neither has one.
    pub name: Option<String>,
}
