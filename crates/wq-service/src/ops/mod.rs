//! The operations the Rust version computes so far: those whose result is fixed content, read from no data, and which
//! folder is the data root (folder_check, data_use_home, setup_status, setup_save).

pub mod expr;
pub mod folder_check;
pub mod formula;
pub mod formula_vocab;
pub mod homes;
pub mod labels;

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
