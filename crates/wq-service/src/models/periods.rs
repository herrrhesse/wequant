//! The request and result types of wequant/service/periods.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Which week or month a weekly or monthly value came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct PeriodValue {
    pub period: LongPeriod,
    /// The last trading day of that week or month; null: no ended one yet (for a stock: none it traded in).
    pub end: Option<Date>,
}
