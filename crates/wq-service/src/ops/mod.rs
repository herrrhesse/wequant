//! The operations the Rust version computes so far: those whose result is fixed content, read from no data, which
//! folder is the data root (folder_check, data_use_home, setup_status, setup_save), what data it holds (data_status,
//! data_calendar, data_index_bars, data_securities, data_bars, data_issues, data_delistings), which versions of it are
//! kept and what for (data_versions, data_version_change), the indicators it has days for (expr_indicators), what it
//! takes on disk (storage_usage, storage_cleanup) and its settings (settings_*), what a first build or more stocks
//! would take (data_build_estimate, data_extend_estimate, data_fill_estimate), the jobs that download data (data_build,
//! data_update, data_backfill, data_extend, data_fill, data_refetch), whether BaoStock can be used (source_check), the
//! user's own data (data_own_check, data_own_import), the queue jobs run in (jobs_*), the saved strategies and a
//! strategy's check against them, the stock pools and the data's scope (strategy_*), what a strategy picks on a day and
//! why (screen, explain), the stock pools themselves (pools_*), the archived backtests but running one again (runs_*),
//! and a list that stays empty while the App has nothing to put in it (data_resolve_list).

mod anomalies;
pub mod backfill;
pub mod backtest;
pub mod bars;
pub mod build;
pub mod calendar;
pub mod code;
pub mod code_reference;
pub mod data;
mod decision;
pub mod delistings;
pub mod explain;
mod exports;
pub mod expr;
pub mod extend;
pub mod fill;
pub mod folder_check;
pub mod formula;
pub mod formula_vocab;
mod holdings;
pub mod homes;
pub mod index_bars;
pub mod indicators;
pub mod issues;
pub mod jobs;
mod known_days;
pub mod labels;
pub(crate) mod listing;
mod market;
pub mod own;
pub(crate) mod panel;
pub mod pools;
pub mod rebuild;
pub mod refetch;
pub mod relocate;
pub mod resolutions;
pub mod runs;
pub mod schedule;
pub mod scopes;
pub mod screen;
pub mod securities;
pub(crate) mod segments;
pub(crate) mod source;
pub mod source_check;
pub mod status;
pub mod storage;
pub mod strategies;
pub mod strategy_export;
pub mod strategy_files;
pub mod templates;
pub mod trial;
pub mod update;
pub mod versions;

use crate::Context;
use crate::models::{ExecutionSpec, SchemaRequest, ServiceSchema, StrategySchema, StrategySchemaRequest, StrategySpec};
use crate::operations::Answer;

/// schema (contract.py): every operation's request and result model, and ErrorBody, as JSON Schema.
pub fn schema(_: SchemaRequest, _: &Context) -> Answer<ServiceSchema> {
    Ok(crate::schema::document())
}

/// strategy schema: JSON Schemas of the strategy and of the execution block, for editors and for constraining
/// generated strategies (StrategySpec.model_json_schema() and ExecutionSpec's).
pub fn strategy_schema(_: StrategySchemaRequest, _: &Context) -> Answer<StrategySchema> {
    Ok(StrategySchema {
        strategy: crate::schema::standalone::<StrategySpec>(),
        execution: crate::schema::standalone::<ExecutionSpec>(),
    })
}
