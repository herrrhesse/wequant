//! The request and result types of wequant/service/labels.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// Every label table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct LabelsRequest {}

/// The Chinese of every code: warnings, data issues, metrics, funnel, orders, delistings, anomalies, errors,
/// versions and jobs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Labels {
    pub warnings: Vec<WarningLabel>,
    pub issue_kinds: Vec<IssueKindLabel>,
    pub issue_actions: Vec<Label>,
    pub metrics: Vec<Label>,
    pub metric_reasons: Vec<Label>,
    pub units: Vec<Label>,
    pub funnel_kinds: Vec<Label>,
    pub order_statuses: Vec<Label>,
    pub order_reasons: Vec<Label>,
    pub sell_kinds: Vec<Label>,
    pub delisting_treatments: Vec<Label>,
    pub delisting_kinds: Vec<Label>,
    pub anomaly_classes: Vec<Label>,
    pub anomaly_levels: Vec<Label>,
    pub error_codes: Vec<Label>,
    pub exits: Vec<Label>,
    pub version_reasons: Vec<TemplateLabel>,
    pub job_kinds: Vec<Label>,
    pub job_states: Vec<Label>,
    pub job_stages: Vec<TemplateLabel>,
    /// data update's statuses; params: days (merged), last_day, waiting, proposed, unresolved.
    pub update_statuses: Vec<TemplateLabel>,
    /// Why an order was placed (OrderRow.cause), filled from its cause_params.
    pub order_causes: Vec<TemplateLabel>,
    /// What ended a trade (TradeRow.exit).
    pub trade_exits: Vec<Label>,
    /// Where a scheduled rebalance day comes from (ScheduledDay.source).
    pub day_sources: Vec<Label>,
    /// The scopes a strategy may have, the offered ones first in the order to show; legacy ones last.
    pub scopes: Vec<ScopeLabel>,
    /// The pool's items (strategy pool fields, funnel steps of kind pool): a short name and the page's sentence.
    pub pool_items: Vec<Label>,
    /// Why an item of a pasted list or file names no stock (UnparsedItem.reason).
    pub parse_reasons: Vec<Label>,
    /// The categories of expr indicators (Indicator.category).
    pub indicator_categories: Vec<Label>,
    /// The rules the user's own files are checked against (OwnProblem.rule).
    pub own_rules: Vec<Label>,
    /// What a first build or a backfill segment did (BuildResult.status).
    pub build_statuses: Vec<Label>,
    /// day, week, month: a name, and the words a step, a funnel row or a reject shows for a weekly or monthly value
    /// (param end: PeriodValue.end) (S4.8).
    pub periods: Vec<TemplateLabel>,
    /// formula check's warnings (FormulaIssue.code); each issue also carries its own Chinese hint (S4.1).
    pub formula_warnings: Vec<Label>,
    /// formula vocab's categories (FormulaFunction.category, FormulaField.category) (S4.1).
    pub formula_categories: Vec<Label>,
    /// strategy sell.mode (S4.2).
    pub sell_modes: Vec<Label>,
    /// The sell rules (S4.2): stop_loss, take_profit, trailing_stop, max_hold, sell_formula (also the order causes
    /// of their sales), keep_formula, min_hold, cooldown.
    pub sell_rules: Vec<Label>,
    /// strategy market.otherwise.
    pub market_actions: Vec<Label>,
    /// strategy code-check's own codes (CodeIssue.code, syntax, sanity and trial); the structure, rules and formulas
    /// layers use error_codes and formula_warnings (S4.9).
    pub code_issues: Vec<TemplateLabel>,
    /// A strategy's JSON fields by their place (filters[].expr: the expr of any filter; <formula>.text: the text of any
    /// formula object): a short name and what it is (S4.9).
    pub strategy_fields: Vec<Label>,
    /// strategy code-check's layers (LayerState.layer), in their order (S4.9).
    pub code_layers: Vec<Label>,
    /// strategy weighting (S4.9).
    pub weightings: Vec<Label>,
    /// a factor's prefer (S4.9).
    pub prefers: Vec<Label>,
    /// a group's mode (S4.9).
    pub group_modes: Vec<Label>,
    /// strategy period, when it rebalances (S4.9).
    pub rebalance_periods: Vec<Label>,
    /// pool boards (S4.9).
    pub boards: Vec<Label>,
}

/// A warning: template, plus optional clauses and repetition (fill shows how).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct WarningLabel {
    pub code: String,
    pub label: String,
    pub template: String,
    /// The keys template uses.
    pub params: Vec<String>,
    /// param -> clause appended when that param is not null.
    pub optional: IndexMap<String, String>,
    /// Not null: params repeat per item with suffixes _2, _3, ...; the filled templates are joined by this.
    pub repeat: Option<String>,
}

/// A data_issues kind, with what schema.py says of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct IssueKindLabel {
    pub code: String,
    /// Short, for tables and chips.
    pub label: String,
    /// One sentence, for tooltips.
    pub help: String,
    pub table: String,
    /// True: every merge or check recomputes it (it describes the data as it is); false: a record of one action.
    pub state: bool,
    /// Its anomaly class; null when it marks no cell a run reads.
    pub anomaly: Option<String>,
    pub level: Option<String>,
}

/// One code's Chinese name and sentence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct Label {
    pub code: String,
    /// Short, for tables and chips.
    pub label: String,
    /// One sentence, for tooltips.
    pub help: String,
}

/// A code whose sentence is filled from params: {name}, {name:.1%} (a fraction as a percent) or {name:,.2f}.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct TemplateLabel {
    pub code: String,
    pub label: String,
    pub template: String,
    /// The keys template uses.
    pub params: Vec<String>,
}

/// A scope a strategy may have: all stocks, an index's members, or a fixed list of stocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
pub struct ScopeLabel {
    pub code: String,
    /// Short, for tables and chips.
    pub label: String,
    /// One sentence, for tooltips.
    pub help: String,
    pub kind: ScopeKind,
    /// True: an older index option, still read in existing strategies, never offered for new ones.
    pub legacy: bool,
}
