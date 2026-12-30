//! The request and result types of wequant/service/specs.py, field for field.

#![allow(clippy::doc_markdown, clippy::doc_lazy_continuation)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::types::*;

/// How orders fill and what a run pays; outside the strategy, part of the run's inputs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct ExecutionSpec {
    /// The fill day's raw open (or close).
    #[serde(default = "ExecutionSpec::default_price")]
    pub price: FillPrice,
    #[serde(default = "ExecutionSpec::default_commission_rate")]
    #[schemars(range(min = 0), extend("exclusiveMaximum" = 1))]
    pub commission_rate: f64,
    /// Yuan per order, a whole number of fen.
    #[serde(default = "ExecutionSpec::default_min_commission")]
    #[schemars(range(min = 0))]
    pub min_commission: f64,
    /// Per side, a cost on the trade value; never moves the fill price or the limit checks.
    #[serde(default = "ExecutionSpec::default_slippage_bps")]
    #[schemars(range(min = 0), extend("exclusiveMaximum" = 10000))]
    pub slippage_bps: f64,
    /// auto: write down forced delistings, cash mergers at the last close, hold long suspensions; hold: as before.
    #[serde(default = "ExecutionSpec::default_delisting")]
    pub delisting: DelistingMode,
    /// Share of its last close a written-down holding returns as cash, for sensitivity checks.
    #[serde(default)]
    #[schemars(range(min = 0, max = 1))]
    pub failure_recovery: f64,
}

impl ExecutionSpec {
    pub(crate) fn default_price() -> FillPrice {
        FillPrice::Open
    }
    pub(crate) fn default_commission_rate() -> f64 {
        0.0003
    }
    pub(crate) fn default_min_commission() -> f64 {
        5.0
    }
    pub(crate) fn default_slippage_bps() -> f64 {
        10.0
    }
    pub(crate) fn default_delisting() -> DelistingMode {
        DelistingMode::Auto
    }
}

impl Default for ExecutionSpec {
    fn default() -> Self {
        ExecutionSpec {
            price: ExecutionSpec::default_price(),
            commission_rate: ExecutionSpec::default_commission_rate(),
            min_commission: ExecutionSpec::default_min_commission(),
            slippage_bps: ExecutionSpec::default_slippage_bps(),
            delisting: ExecutionSpec::default_delisting(),
            failure_recovery: Default::default(),
        }
    }
}

/// What a rebalance strategy holds and when; defaults are left out of its canonical form.
///
/// Cross-field rules (hold_rank > top_n, formula only with formula weighting, unique names) are checked by the core
/// and reported with codes by strategy validate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct StrategySpec {
    /// A condition expression: the scope, before the pool items.
    #[serde(default = "StrategySpec::default_universe")]
    pub universe: ExprForm,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub factors: Vec<FactorSpec>,
    /// Number of targets; null: every scored stock.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub top_n: Option<i64>,
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub backups: i64,
    #[serde(default = "StrategySpec::default_period")]
    pub period: Period,
    /// Rebalance every this many periods.
    #[serde(default = "StrategySpec::default_every")]
    #[schemars(range(min = 1))]
    pub every: i64,
    #[serde(default = "StrategySpec::default_weighting")]
    pub weighting: Weighting,
    /// The weight formula, with formula weighting only.
    #[serde(default)]
    pub formula: Option<ExprForm>,
    /// Resize a kept target only when its weight is off by more than this share of its target; null: never.
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub band: Option<f64>,
    /// The trading day expressions count from; null: the calendar's first day.
    #[serde(default)]
    #[schemars(extend("x-check" = "iso_date"))]
    pub anchor: Option<Date>,
    /// Keep a holding while it ranks within this many (> top_n); null: no buffer.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub hold_rank: Option<i64>,
    /// Cap on one target's weight; the excess goes to the other targets, cash only when none can take it.
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0), extend("exclusiveMaximum" = 1))]
    pub max_weight: Option<f64>,
    #[serde(default)]
    pub pool: PoolSpec,
    /// When holdings are sold (S4.2); all defaults sell at rebalances, as before.
    #[serde(default)]
    pub sell: SellSpec,
    /// A condition on an index that has to be met for it to buy; null: it buys whatever the market does.
    #[serde(default)]
    pub market: Option<MarketSpec>,
}

impl StrategySpec {
    pub(crate) fn default_universe() -> ExprForm {
        ExprForm::Form(vec![
            JsonValue::from(serde_json::json!("NOT")),
            JsonValue::from(serde_json::json!("exchange@BJ")),
        ])
    }
    pub(crate) fn default_period() -> Period {
        Period::Week
    }
    pub(crate) fn default_every() -> i64 {
        1
    }
    pub(crate) fn default_weighting() -> Weighting {
        Weighting::Equal
    }
}

impl Default for StrategySpec {
    fn default() -> Self {
        StrategySpec {
            universe: StrategySpec::default_universe(),
            filters: Default::default(),
            factors: Default::default(),
            top_n: Default::default(),
            backups: Default::default(),
            period: StrategySpec::default_period(),
            every: StrategySpec::default_every(),
            weighting: StrategySpec::default_weighting(),
            formula: Default::default(),
            band: Default::default(),
            anchor: Default::default(),
            hold_rank: Default::default(),
            max_weight: Default::default(),
            pool: Default::default(),
            sell: Default::default(),
            market: Default::default(),
        }
    }
}

/// A TDX-style formula (S4.1): the text the user wrote, kept as written, and the period its bars are; the backend
/// compiles the text, so a hash and a run's identity follow the compiled tree, never comments or variable names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct FormulaSpec {
    #[schemars(length(max = 20000))]
    pub text: String,
    #[serde(default = "FormulaSpec::default_period")]
    pub period: Period,
    /// The compiled tree, given back with a saved strategy; ignored in requests (the text is compiled anew).
    #[serde(default)]
    pub tree: JsonValue,
}

impl FormulaSpec {
    pub(crate) fn default_period() -> Period {
        Period::Day
    }
}

/// A condition every stock must pass at the decision day's close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct ConditionSpec {
    #[schemars(length(min = 1))]
    pub name: String,
    /// A condition (bool) expression; cross-sectional operators rank within the pool.
    pub expr: ExprForm,
    #[serde(default = "ConditionSpec::default_enabled")]
    pub enabled: bool,
}

impl ConditionSpec {
    pub(crate) fn default_enabled() -> bool {
        true
    }
}

/// Conditions combined: all of them, or any of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct GroupSpec {
    #[schemars(length(min = 1))]
    pub name: String,
    #[schemars(length(min = 1))]
    pub conditions: Vec<ConditionSpec>,
    #[serde(default = "GroupSpec::default_mode")]
    pub mode: GroupMode,
    #[serde(default = "GroupSpec::default_enabled")]
    pub enabled: bool,
}

impl GroupSpec {
    pub(crate) fn default_mode() -> GroupMode {
        GroupMode::All
    }
    pub(crate) fn default_enabled() -> bool {
        true
    }
}

/// A scoring factor: ranked as a percentile among the scored stocks, weighted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct FactorSpec {
    #[schemars(length(min = 1))]
    pub name: String,
    pub expr: ExprForm,
    #[serde(default = "FactorSpec::default_prefer")]
    pub prefer: Prefer,
    /// Relative weight; weights are normalised over the enabled factors.
    #[serde(default = "FactorSpec::default_weight")]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub weight: f64,
    #[serde(default = "FactorSpec::default_enabled")]
    pub enabled: bool,
}

impl FactorSpec {
    pub(crate) fn default_prefer() -> Prefer {
        Prefer::High
    }
    pub(crate) fn default_weight() -> f64 {
        1.0
    }
    pub(crate) fn default_enabled() -> bool {
        true
    }
}

/// Explicit pool items, ANDed with the universe; all defaults leave the pool as the universe.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct PoolSpec {
    /// Members of this index on the decision day; null: any. labels.scopes lists the ones offered; 000906.SH,
    /// 000852.SH and 000985.SH are older options that existing strategies still read.
    #[serde(default)]
    pub index: Option<PoolIndex>,
    /// Only these boards, no repeats; null: any board (the frontend writes null for all three).
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub boards: Option<Vec<PoolBoard>>,
    /// Leave out stocks that are ST on the decision day (ST is unknown on the seed store).
    #[serde(default)]
    pub exclude_st: bool,
    /// 剔除退市整理期股票: leave out a stock in its delisting period on the decision day (its final name carries 退:
    /// its last 15 trading days since 2020-12-31, 30 before). False when left out, so that saved strategies keep their
    /// results; new strategies and the templates set it.
    #[serde(default)]
    pub exclude_delisting: bool,
    /// Leave out stocks listed for fewer trading days; null: no limit.
    #[serde(default)]
    #[schemars(range(min = 2))]
    pub min_list_days: Option<i64>,
    /// Only the stocks on this fixed list (round 3); never together with index.
    #[serde(default)]
    pub stocks: Option<StocksSpec>,
}

/// A fixed list of stocks: the strategy keeps its own copy, so a later change to the stock pool leaves it as it
/// was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct StocksSpec {
    /// Codes such as 600000.SH, in the order shown.
    #[schemars(length(min = 1), extend("x-check" = "distinct"))]
    pub codes: Vec<Code>,
    /// The stock pool they were copied from (pools_list); shown only.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub pool_id: Option<String>,
    /// That pool's name when copied; shown only.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub pool_name: Option<String>,
}

/// When holdings are sold (S4.2). Every rule is checked at each close on the back-adjusted close; a holding a rule
/// marks is sold the next day, tried again until it is. All defaults: sold at rebalances when no longer chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct SellSpec {
    /// rebalance: a rebalance sells what is no longer chosen; rules: being chosen only decides buys, holdings are sold
    /// by the rules alone and free slots are filled at rebalances by rank (needs top_n and a rule that sells).
    #[serde(default = "SellSpec::default_mode")]
    pub mode: SellMode,
    /// Sell when the close falls this share below the holding's cost (its average fill price, back-adjusted).
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0), extend("exclusiveMaximum" = 1))]
    pub stop_loss: Option<f64>,
    /// Sell when the close rises this share above the holding's cost.
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub take_profit: Option<f64>,
    /// Sell when the close falls this share below its highest close since bought.
    #[serde(default)]
    #[schemars(extend("exclusiveMinimum" = 0), extend("exclusiveMaximum" = 1))]
    pub trailing_stop: Option<f64>,
    /// Sell once held this many trading days, the first fill's day counted as 1.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub max_hold_days: Option<i64>,
    /// Sell when this condition holds (a formula may have its period); its name is the sale's cause.
    #[serde(default)]
    pub sell_when: Option<ConditionSpec>,
    /// Do not sell while this holds: neither by the sell formula nor at a rebalance.
    #[serde(default)]
    pub keep_when: Option<ConditionSpec>,
    /// keep_when also holds back the stop loss, take profit, trailing stop and holding period.
    #[serde(default)]
    pub keep_over_stops: bool,
    /// A rebalance does not sell a holding held fewer trading days; the rules still do.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub min_hold_days: Option<i64>,
    /// A stock sold is not bought again for this many trading days after its sale.
    #[serde(default)]
    #[schemars(range(min = 0))]
    pub cooldown_days: i64,
}

impl SellSpec {
    pub(crate) fn default_mode() -> SellMode {
        SellMode::Rebalance
    }
}

impl Default for SellSpec {
    fn default() -> Self {
        SellSpec {
            mode: SellSpec::default_mode(),
            stop_loss: Default::default(),
            take_profit: Default::default(),
            trailing_stop: Default::default(),
            max_hold_days: Default::default(),
            sell_when: Default::default(),
            keep_when: Default::default(),
            keep_over_stops: Default::default(),
            min_hold_days: Default::default(),
            cooldown_days: Default::default(),
        }
    }
}

/// A saved strategy version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct StrategyRef {
    #[schemars(length(min = 1))]
    pub id: String,
    /// The version; null: the current one.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub n: Option<i64>,
}

/// How a run treats anomalous data; outside the strategy, part of the run's inputs.
///
/// Excluding is a robustness check, not a point-in-time rule: anomaly labels may rest on the next day's data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct DataSpec {
    /// flag: use and report; exclude_day: read error-level anomalous stock-days as missing.
    #[serde(default = "DataSpec::default_anomalies")]
    pub anomalies: AnomalyMode,
    /// Also exclude suspicious-level days (exclude_day only).
    #[serde(default)]
    pub exclude_suspicious: bool,
}

impl DataSpec {
    pub(crate) fn default_anomalies() -> AnomalyMode {
        AnomalyMode::Flag
    }
}

impl Default for DataSpec {
    fn default() -> Self {
        DataSpec {
            anomalies: DataSpec::default_anomalies(),
            exclude_suspicious: Default::default(),
        }
    }
}

/// The metric conventions of a run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = crate::schema::ordered::<Self>)]
#[schemars(extend("x-strict" = true))]
pub struct MetricSpecModel {
    #[serde(default = "MetricSpecModel::default_periods_per_year")]
    #[schemars(range(min = 1))]
    pub periods_per_year: i64,
    #[serde(default)]
    pub risk_free_rate: f64,
    #[serde(default = "MetricSpecModel::default_tail_fraction")]
    #[schemars(extend("exclusiveMinimum" = 0), extend("exclusiveMaximum" = 1))]
    pub tail_fraction: f64,
}

impl MetricSpecModel {
    pub(crate) fn default_periods_per_year() -> i64 {
        242
    }
    pub(crate) fn default_tail_fraction() -> f64 {
        0.05
    }
}

impl Default for MetricSpecModel {
    fn default() -> Self {
        MetricSpecModel {
            periods_per_year: MetricSpecModel::default_periods_per_year(),
            risk_free_rate: Default::default(),
            tail_fraction: MetricSpecModel::default_tail_fraction(),
        }
    }
}
