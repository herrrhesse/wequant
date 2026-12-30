//! The request and result of data_fill, the App's own.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::choices::FillStatus;
use super::source::Missing;

/// Look for the days on which the data lacks the bar of a listed stock; asks BaoStock for nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FillEstimateRequest {}

/// What data_fill would ask for, by the list of stocks downloaded last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FillEstimate {
    /// The stocks that lack days BaoStock may have; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
    /// How many days they lack, all stocks' together.
    pub days: i64,
    /// The stocks that lack days BaoStock did not have when data_fill last asked; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub absent: Option<Missing>,
    /// What it takes to ask for both.
    pub requests: i64,
    pub seconds: i64,
    /// The days it takes at as many requests a day as BaoStock allows, today's so far taken off: mostly 1.
    pub calendar_days: i64,
}

/// Look for the days on which the data lacks the bar of a listed stock, ask BaoStock for those, and save what comes as
/// a new version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FillRequest {}

/// What was missing, and what came of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct FillResult {
    pub status: FillStatus,
    /// The outcome in Chinese.
    pub text: String,
    /// The current version afterwards: the new one when filled.
    pub data_version: i64,
    pub data_version_name: String,
    /// The stocks that got days, with the first and last of those; left out when none did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub filled: Option<Missing>,
    /// How many days they got, all stocks' together.
    pub days: i64,
    /// The stocks BaoStock gave no answer about, for a fill later on; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
    /// The stocks BaoStock does not have the days of: no update asks for them again; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub absent: Option<Missing>,
    /// Requests to BaoStock, the login included.
    pub requests: i64,
}
