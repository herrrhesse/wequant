//! What a job says of BaoStock while it waits for it or once it stopped, which stocks it did not get, and whether
//! BaoStock can be used now.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::JobInfo;
use crate::types::Date;

/// What is wrong with BaoStock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SourceKind {
    // The name lookup fails: most likely this computer is not online.
    NoNetwork,
    // The address is known, but the server takes no connection.
    NoConnection,
    // It takes one and does not answer, or cuts it off halfway.
    NoAnswer,
    // Its answer does not read.
    Garbled,
    // It says itself that something is wrong on its side.
    ServerError,
    // It put this computer's address on its blacklist.
    Blocked,
    // It has as many logins as it takes.
    LoginFull,
    LoginRefused,
    // It wants a newer WeQuant.
    Outdated,
    // Another program logs in again and again.
    TakenOver,
    // WeQuant logged in 10 times within 10 minutes and rests; only while a job waits, and jobs_try_now ends no such
    // wait.
    ManyLogins,
    // Nearly as many requests as BaoStock allows a day were sent today.
    DayLimit,
    // More stocks are missing than a build goes on without.
    TooManyMissing,
    // It does not take a request that is of no single stock.
    BadRequest,
}

/// Why a job waits for BaoStock, or stopped. For some seconds it waits at the stage it is at, longer at source_wait.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SourceState {
    pub kind: SourceKind,
    /// BaoStock's own error code, such as 10001011; null when it gave none.
    pub number: Option<String>,
    /// When it is tried next, while the job waits, or was tried again without an answer yet; when it may be tried
    /// again, for one that day_limit stopped; null otherwise.
    pub next_at: Option<String>,
    /// Until when the job goes on trying; null before the stage source_wait, and once it stopped.
    pub until: Option<String>,
    /// How often in a row it failed so far.
    pub tries: i64,
    /// The stocks missing, for too_many_missing alone; kept says of how many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-optional" = true))]
    pub missing: Option<Missing>,
}

/// What a job that waits, failed or was cancelled leaves for the next time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Kept {
    /// The stocks downloaded, of those the job downloads now; both null for one that asks for whole days, and before
    /// the first.
    pub stocks: Option<i64>,
    pub of: Option<i64>,
    /// The first and last day of the data as it is; null without data.
    pub first_day: Option<Date>,
    pub last_day: Option<Date>,
}

/// Stocks, each with the days that are meant: those that are missing, or that came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Missing {
    /// At most 50 of them, by code.
    pub stocks: Vec<MissingStock>,
    /// How many there are.
    pub count: i64,
}

/// A stock and its days.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct MissingStock {
    pub code: String,
    /// Null for one the data does not have at all.
    pub name: Option<String>,
    /// The first and last of the days; there may be some in between.
    pub first: Date,
    pub last: Date,
}

/// What stopped a job that has done its main part: the rest is left to the next one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct StoppedShort {
    pub source: SourceState,
    pub kept: Kept,
}

/// Look whether BaoStock can be used from this computer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SourceCheckRequest {}

/// How far the way to BaoStock leads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SourceCheck {
    /// Up to the first that fails, all four where BaoStock can be used; empty while a job is there.
    pub steps: Vec<SourceStep>,
    /// The job that runs or is the next to, because of which nothing was asked; null otherwise.
    pub busy: Option<JobInfo>,
}

/// A part of the way to BaoStock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SourcePart {
    // The server's name is looked up.
    Name,
    // It takes a connection.
    Port,
    Login,
    // It answers a small request.
    Request,
}

/// What came of a part of the way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct SourceStep {
    pub step: SourcePart,
    pub ok: bool,
    /// How long it took.
    pub seconds: f64,
    /// What is wrong, BaoStock's own error code if it gave one, and a sentence on what the user does; null where ok.
    pub kind: Option<SourceKind>,
    pub number: Option<String>,
    pub hint: Option<String>,
}
