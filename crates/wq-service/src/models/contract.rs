//! The request and result types of wequant/service/contract.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// The JSON Schema of every service model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SchemaRequest {}

/// A JSON Schema document: $defs holds every service model by name, in alphabetical order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ServiceSchema {
    #[serde(rename = "$schema", default = "ServiceSchema::default_dialect")]
    pub dialect: String,
    #[serde(default = "ServiceSchema::default_title")]
    pub title: String,
    #[serde(default = "ServiceSchema::default_description")]
    pub description: String,
    /// Each operation's request and result model, in the order of the commands.
    pub operations: Vec<OperationModels>,
    /// Each model's JSON Schema by name.
    #[serde(rename = "$defs")]
    pub defs: IndexMap<String, JsonValue>,
}

impl ServiceSchema {
    pub(crate) fn default_dialect() -> String {
        "https://json-schema.org/draft/2020-12/schema".to_string()
    }
    pub(crate) fn default_title() -> String {
        "WeQuant service models".to_string()
    }
    pub(crate) fn default_description() -> String {
        "Each operation's request and result, and ErrorBody, the body of a failed one. From: uv run wequant schema --json > frontend/contract/service-models.schema.json".to_string()
    }
}

/// One operation, the names of its request and result models, and its HTTP route.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct OperationModels {
    /// The function in wequant.service, e.g. data_bars for wequant data bars.
    pub operation: String,
    pub request: String,
    pub result: String,
    /// False: its models are fixed and its command is still to come.
    pub available: bool,
    /// HTTP method of its route under wequant serve: always POST, the request model as the JSON body.
    pub method: String,
    /// Its route: /api/ and the operation's name, e.g. /api/data_bars.
    pub path: String,
}
