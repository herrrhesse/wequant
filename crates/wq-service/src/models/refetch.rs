//! The request and result of data_refetch, the App's own.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::choices::RefetchStatus;
use crate::types::{Code, Date};

/// Ask BaoStock for all days and the factors of one stock of the data again, whatever was downloaded before, and save
/// what is different as a new version. No other stock changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RefetchRequest {
    /// A stock of the data that the user did not import, such as 600000.SH.
    pub code: Code,
}

/// On how many days the stock is different now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RefetchDays {
    /// Open, high, low, close or previous close.
    pub price: i64,
    /// Volume, amount or turnover rate.
    pub volume: i64,
    /// Suspended or not, ST or not.
    pub status: i64,
}

/// The days BaoStock gave no row of this time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct KeptDays {
    pub days: i64,
    pub first: Date,
    pub last: Date,
}

/// What is different now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct RefetchResult {
    pub status: RefetchStatus,
    /// The outcome in Chinese.
    pub text: String,
    pub code: String,
    /// null where the data has no name of it.
    pub name: Option<String>,
    /// The current version afterwards: the new one when changed.
    pub data_version: i64,
    pub data_version_name: String,
    pub days: RefetchDays,
    /// Its adjustment factors are different.
    pub factors: bool,
    /// The first and the last of the days that are different; null when none is.
    pub first: Option<Date>,
    pub last: Option<Date>,
    /// The days that keep the row they had, for BaoStock gave none this time; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub kept: Option<KeptDays>,
    /// The factors are the ones it had, for BaoStock's lacked an event this time that the prices show.
    pub factors_kept: bool,
    /// Requests to BaoStock, the login included.
    pub requests: i64,
}
