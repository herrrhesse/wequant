//! The request and result types of wequant/service/schedule.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// A strategy's next rebalance days.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-after" = "strategy_or_saved"))]
pub struct ScheduleRequest {
    /// Store version to read (default: the current one).
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub data_version: Option<i64>,
    #[serde(default)]
    pub strategy: Option<StrategySpec>,
    #[serde(default)]
    pub saved: Option<StrategyRef>,
    #[serde(default = "ScheduleRequest::default_count")]
    #[schemars(range(min = 1, max = 20))]
    pub count: i64,
}

impl ScheduleRequest {
    pub(crate) fn default_count() -> i64 {
        3
    }
}

impl Default for ScheduleRequest {
    fn default() -> Self {
        ScheduleRequest {
            data_version: Default::default(),
            strategy: Default::default(),
            saved: Default::default(),
            count: ScheduleRequest::default_count(),
        }
    }
}

/// The next count rebalance days on or after the store's last trading day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Schedule {
    pub data_version: i64,
    pub data_version_name: String,
    pub period: String,
    pub every: i64,
    pub days: Vec<ScheduledDay>,
    /// The last day BaoStock's published calendar covers; null without it in the raw layer.
    pub calendar_until: Option<Date>,
}

/// One rebalance day: its close decides, the next trading day trades.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScheduledDay {
    pub date: Date,
    /// stored: a trading day of the store; calendar: BaoStock's published calendar; estimated: a weekday after it,
    /// which a holiday may move (labels.day_sources).
    pub source: DaySource,
}
