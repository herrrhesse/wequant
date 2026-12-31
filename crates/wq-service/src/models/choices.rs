//! The fixed choices of the models' fields: each pydantic Literal, a Rust enum serialized as its value.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub enum Action {
    #[serde(rename = "buy")]
    Buy,
    #[serde(rename = "keep")]
    Keep,
    #[serde(rename = "sell")]
    Sell,
    #[serde(rename = "wait")]
    Wait,
    #[serde(rename = "none")]
    Nothing,
}

impl Action {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Buy => "buy",
            Action::Keep => "keep",
            Action::Sell => "sell",
            Action::Wait => "wait",
            Action::Nothing => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum AnomalyClass {
    Price,
    Volume,
    Bar,
    Gap,
    Limits,
    Status,
    Adjustment,
}

impl AnomalyClass {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            AnomalyClass::Price => "price",
            AnomalyClass::Volume => "volume",
            AnomalyClass::Bar => "bar",
            AnomalyClass::Gap => "gap",
            AnomalyClass::Limits => "limits",
            AnomalyClass::Status => "status",
            AnomalyClass::Adjustment => "adjustment",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum AnomalyDecision {
    Buy,
    Keep,
    Sell,
    Target,
    Backup,
    Candidate,
}

impl AnomalyDecision {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            AnomalyDecision::Buy => "buy",
            AnomalyDecision::Keep => "keep",
            AnomalyDecision::Sell => "sell",
            AnomalyDecision::Target => "target",
            AnomalyDecision::Backup => "backup",
            AnomalyDecision::Candidate => "candidate",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum AnomalyLevel {
    Error,
    Suspicious,
    Notice,
}

impl AnomalyLevel {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            AnomalyLevel::Error => "error",
            AnomalyLevel::Suspicious => "suspicious",
            AnomalyLevel::Notice => "notice",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum AnomalyMode {
    Flag,
    ExcludeDay,
}

impl AnomalyMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            AnomalyMode::Flag => "flag",
            AnomalyMode::ExcludeDay => "exclude_day",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum BarField {
    Open,
    High,
    Low,
    Close,
    Preclose,
    Volume,
    Amount,
    AdjOpen,
    AdjHigh,
    AdjLow,
    AdjClose,
    AdjPreclose,
    Factor,
    LimitUpPrice,
    LimitDownPrice,
    LimitUp,
    LimitDown,
    LimitLocked,
    LimitKnown,
    St,
    StKnown,
    ListDays,
    Delisting,
}

impl BarField {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            BarField::Open => "open",
            BarField::High => "high",
            BarField::Low => "low",
            BarField::Close => "close",
            BarField::Preclose => "preclose",
            BarField::Volume => "volume",
            BarField::Amount => "amount",
            BarField::AdjOpen => "adj_open",
            BarField::AdjHigh => "adj_high",
            BarField::AdjLow => "adj_low",
            BarField::AdjClose => "adj_close",
            BarField::AdjPreclose => "adj_preclose",
            BarField::Factor => "factor",
            BarField::LimitUpPrice => "limit_up_price",
            BarField::LimitDownPrice => "limit_down_price",
            BarField::LimitUp => "limit_up",
            BarField::LimitDown => "limit_down",
            BarField::LimitLocked => "limit_locked",
            BarField::LimitKnown => "limit_known",
            BarField::St => "st",
            BarField::StKnown => "st_known",
            BarField::ListDays => "list_days",
            BarField::Delisting => "delisting",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum BuildStatus {
    Built,
    Exists,
    Complete,
    NotPublished,
}

impl BuildStatus {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            BuildStatus::Built => "built",
            BuildStatus::Exists => "exists",
            BuildStatus::Complete => "complete",
            BuildStatus::NotPublished => "not_published",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Channel {
    Signal,
    Fill,
    Valuation,
}

impl Channel {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Signal => "signal",
            Channel::Fill => "fill",
            Channel::Valuation => "valuation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ClassifiedBy {
    Rule,
    Override,
}

impl ClassifiedBy {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            ClassifiedBy::Rule => "rule",
            ClassifiedBy::Override => "override",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CodeIssueLayer {
    File,
    Syntax,
    Structure,
    Rules,
    Formulas,
    Sanity,
    Trial,
}

impl CodeIssueLayer {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            CodeIssueLayer::File => "file",
            CodeIssueLayer::Syntax => "syntax",
            CodeIssueLayer::Structure => "structure",
            CodeIssueLayer::Rules => "rules",
            CodeIssueLayer::Formulas => "formulas",
            CodeIssueLayer::Sanity => "sanity",
            CodeIssueLayer::Trial => "trial",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CodeLayer {
    Syntax,
    Structure,
    Rules,
    Formulas,
    Sanity,
    Trial,
}

impl CodeLayer {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            CodeLayer::Syntax => "syntax",
            CodeLayer::Structure => "structure",
            CodeLayer::Rules => "rules",
            CodeLayer::Formulas => "formulas",
            CodeLayer::Sanity => "sanity",
            CodeLayer::Trial => "trial",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Complete {
    Complete,
}

impl Complete {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Complete::Complete => "complete",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum DaySource {
    Stored,
    Calendar,
    Estimated,
}

impl DaySource {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            DaySource::Stored => "stored",
            DaySource::Calendar => "calendar",
            DaySource::Estimated => "estimated",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum DelistedTreatment {
    WriteDown,
    Exit,
}

impl DelistedTreatment {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            DelistedTreatment::WriteDown => "write_down",
            DelistedTreatment::Exit => "exit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum DelistingKind {
    Forced,
    Merger,
    Suspension,
    Unknown,
}

impl DelistingKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            DelistingKind::Forced => "forced",
            DelistingKind::Merger => "merger",
            DelistingKind::Suspension => "suspension",
            DelistingKind::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum DelistingMode {
    Auto,
    WriteDown,
    SellAtLastClose,
    Hold,
}

impl DelistingMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            DelistingMode::Auto => "auto",
            DelistingMode::WriteDown => "write_down",
            DelistingMode::SellAtLastClose => "sell_at_last_close",
            DelistingMode::Hold => "hold",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum DelistingTreatment {
    WriteDown,
    Exit,
    Hold,
}

impl DelistingTreatment {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            DelistingTreatment::WriteDown => "write_down",
            DelistingTreatment::Exit => "exit",
            DelistingTreatment::Hold => "hold",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ExprKind {
    Num,
    Bool,
}

impl ExprKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            ExprKind::Num => "num",
            ExprKind::Bool => "bool",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ExtendStatus {
    Built,
    Covered,
}

impl ExtendStatus {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            ExtendStatus::Built => "built",
            ExtendStatus::Covered => "covered",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FeeBasis {
    Amount,
    Par,
}

impl FeeBasis {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FeeBasis::Amount => "amount",
            FeeBasis::Par => "par",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FeeTable {
    StampTax,
    TransferFee,
}

impl FeeTable {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FeeTable::StampTax => "stamp_tax",
            FeeTable::TransferFee => "transfer_fee",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FieldType {
    Integer,
    Number,
    Boolean,
    String,
    Date,
    Object,
    List,
    Expression,
}

impl FieldType {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FieldType::Integer => "integer",
            FieldType::Number => "number",
            FieldType::Boolean => "boolean",
            FieldType::String => "string",
            FieldType::Date => "date",
            FieldType::Object => "object",
            FieldType::List => "list",
            FieldType::Expression => "expression",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FieldUnit {
    Yuan,
    Lots,
    Shares,
    Percent,
    Ratio,
    Bool,
    TradingDays,
}

impl FieldUnit {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FieldUnit::Yuan => "yuan",
            FieldUnit::Lots => "lots",
            FieldUnit::Shares => "shares",
            FieldUnit::Percent => "percent",
            FieldUnit::Ratio => "ratio",
            FieldUnit::Bool => "bool",
            FieldUnit::TradingDays => "trading_days",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FileKind {
    Strategy,
    List,
    Legacy,
}

impl FileKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Strategy => "strategy",
            FileKind::List => "list",
            FileKind::Legacy => "legacy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FillPrice {
    Open,
    Close,
}

impl FillPrice {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FillPrice::Open => "open",
            FillPrice::Close => "close",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FormulaCategory {
    Price,
    Volume,
    Status,
    Membership,
    Reference,
    Average,
    Statistics,
    Logic,
    Math,
    CrossSection,
    Period,
}

impl FormulaCategory {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FormulaCategory::Price => "price",
            FormulaCategory::Volume => "volume",
            FormulaCategory::Status => "status",
            FormulaCategory::Membership => "membership",
            FormulaCategory::Reference => "reference",
            FormulaCategory::Average => "average",
            FormulaCategory::Statistics => "statistics",
            FormulaCategory::Logic => "logic",
            FormulaCategory::Math => "math",
            FormulaCategory::CrossSection => "cross_section",
            FormulaCategory::Period => "period",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FormulaRole {
    Condition,
    Factor,
    Universe,
    Formula,
    Sell,
    Keep,
    Market,
}

impl FormulaRole {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FormulaRole::Condition => "condition",
            FormulaRole::Factor => "factor",
            FormulaRole::Universe => "universe",
            FormulaRole::Formula => "formula",
            FormulaRole::Sell => "sell",
            FormulaRole::Keep => "keep",
            FormulaRole::Market => "market",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FunnelKind {
    Listed,
    Bar,
    Universe,
    Pool,
    Condition,
    Group,
    Scored,
    Targets,
    Backups,
}

impl FunnelKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            FunnelKind::Listed => "listed",
            FunnelKind::Bar => "bar",
            FunnelKind::Universe => "universe",
            FunnelKind::Pool => "pool",
            FunnelKind::Condition => "condition",
            FunnelKind::Group => "group",
            FunnelKind::Scored => "scored",
            FunnelKind::Targets => "targets",
            FunnelKind::Backups => "backups",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum GroupMode {
    All,
    Any,
}

impl GroupMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            GroupMode::All => "all",
            GroupMode::Any => "any",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum HoldingAction {
    Sell,
    Keep,
}

impl HoldingAction {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            HoldingAction::Sell => "sell",
            HoldingAction::Keep => "keep",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum IndicatorCategory {
    Price,
    AdjustedPrice,
    Volume,
    Momentum,
    Volatility,
    Trend,
    Limit,
    Status,
    Classification,
    Membership,
    Listing,
}

impl IndicatorCategory {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            IndicatorCategory::Price => "price",
            IndicatorCategory::AdjustedPrice => "adjusted_price",
            IndicatorCategory::Volume => "volume",
            IndicatorCategory::Momentum => "momentum",
            IndicatorCategory::Volatility => "volatility",
            IndicatorCategory::Trend => "trend",
            IndicatorCategory::Limit => "limit",
            IndicatorCategory::Status => "status",
            IndicatorCategory::Classification => "classification",
            IndicatorCategory::Membership => "membership",
            IndicatorCategory::Listing => "listing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum IndicatorUnit {
    Yuan,
    Shares,
    Fraction,
    Percent,
    Ratio,
    TradingDays,
    Bool,
}

impl IndicatorUnit {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            IndicatorUnit::Yuan => "yuan",
            IndicatorUnit::Shares => "shares",
            IndicatorUnit::Fraction => "fraction",
            IndicatorUnit::Percent => "percent",
            IndicatorUnit::Ratio => "ratio",
            IndicatorUnit::TradingDays => "trading_days",
            IndicatorUnit::Bool => "bool",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum IssueLevel {
    Error,
    Warning,
}

impl IssueLevel {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            IssueLevel::Error => "error",
            IssueLevel::Warning => "warning",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum JobKind {
    Backtest,
    BacktestSweep,
    RunsRerun,
    DataUpdate,
    DataRelocate,
    DataBuild,
    DataBackfill,
    DataOwnImport,
    DataExtend,
    DataFill,
    DataRefetch,
}

impl JobKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            JobKind::Backtest => "backtest",
            JobKind::BacktestSweep => "backtest_sweep",
            JobKind::RunsRerun => "runs_rerun",
            JobKind::DataUpdate => "data_update",
            JobKind::DataRelocate => "data_relocate",
            JobKind::DataBuild => "data_build",
            JobKind::DataBackfill => "data_backfill",
            JobKind::DataOwnImport => "data_own_import",
            JobKind::DataExtend => "data_extend",
            JobKind::DataFill => "data_fill",
            JobKind::DataRefetch => "data_refetch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobState {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Succeeded => "succeeded",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Keep {
    Keep,
}

impl Keep {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Keep::Keep => "keep",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum LayerOutcome {
    Ok,
    Errors,
    Warnings,
    Skipped,
}

impl LayerOutcome {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            LayerOutcome::Ok => "ok",
            LayerOutcome::Errors => "errors",
            LayerOutcome::Warnings => "warnings",
            LayerOutcome::Skipped => "skipped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum LongPeriod {
    Week,
    Month,
}

impl LongPeriod {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            LongPeriod::Week => "week",
            LongPeriod::Month => "month",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub enum OfferedIndex {
    #[serde(rename = "000300.SH")]
    Csi300,
    #[serde(rename = "000905.SH")]
    Csi500,
}

impl OfferedIndex {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            OfferedIndex::Csi300 => "000300.SH",
            OfferedIndex::Csi500 => "000905.SH",
        }
    }

    /// The index of a code, if it is an offered one.
    pub fn parse(code: &str) -> Option<OfferedIndex> {
        [OfferedIndex::Csi300, OfferedIndex::Csi500]
            .into_iter()
            .find(|index| index.as_str() == code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Op {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Between,
}

impl Op {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Gt => "gt",
            Op::Ge => "ge",
            Op::Lt => "lt",
            Op::Le => "le",
            Op::Eq => "eq",
            Op::Between => "between",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OrderCause {
    Enter,
    Backup,
    Rebalance,
    ExitPool,
    ExitFilter,
    ExitNoScore,
    ExitRank,
    ExitSlots,
    Delisting,
    StopLoss,
    TakeProfit,
    TrailingStop,
    MaxHold,
    SellFormula,
    Market,
    Unrecorded,
}

impl OrderCause {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            OrderCause::Enter => "enter",
            OrderCause::Backup => "backup",
            OrderCause::Rebalance => "rebalance",
            OrderCause::ExitPool => "exit_pool",
            OrderCause::ExitFilter => "exit_filter",
            OrderCause::ExitNoScore => "exit_no_score",
            OrderCause::ExitRank => "exit_rank",
            OrderCause::ExitSlots => "exit_slots",
            OrderCause::Delisting => "delisting",
            OrderCause::StopLoss => "stop_loss",
            OrderCause::TakeProfit => "take_profit",
            OrderCause::TrailingStop => "trailing_stop",
            OrderCause::MaxHold => "max_hold",
            OrderCause::SellFormula => "sell_formula",
            OrderCause::Market => "market",
            OrderCause::Unrecorded => "unrecorded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OrderReason {
    NoPosition,
    NoBar,
    LimitUnknown,
    LimitUp,
    LimitDown,
    T1,
    Lot,
    Cash,
    DelistWriteDown,
    DelistExit,
}

impl OrderReason {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            OrderReason::NoPosition => "no_position",
            OrderReason::NoBar => "no_bar",
            OrderReason::LimitUnknown => "limit_unknown",
            OrderReason::LimitUp => "limit_up",
            OrderReason::LimitDown => "limit_down",
            OrderReason::T1 => "t1",
            OrderReason::Lot => "lot",
            OrderReason::Cash => "cash",
            OrderReason::DelistWriteDown => "delist_write_down",
            OrderReason::DelistExit => "delist_exit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OrderStatus {
    Filled,
    Partial,
    Rejected,
}

impl OrderStatus {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            OrderStatus::Filled => "filled",
            OrderStatus::Partial => "partial",
            OrderStatus::Rejected => "rejected",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ParseReason {
    NotFound,
    Ambiguous,
    Beijing,
    NotAStock,
    Header,
}

impl ParseReason {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            ParseReason::NotFound => "not_found",
            ParseReason::Ambiguous => "ambiguous",
            ParseReason::Beijing => "beijing",
            ParseReason::NotAStock => "not_a_stock",
            ParseReason::Header => "header",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Week => "week",
            Period::Month => "month",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum PoolBoard {
    Main,
    Chinext,
    Star,
}

impl PoolBoard {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            PoolBoard::Main => "main",
            PoolBoard::Chinext => "chinext",
            PoolBoard::Star => "star",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub enum PoolIndex {
    #[serde(rename = "000300.SH")]
    Csi300,
    #[serde(rename = "000905.SH")]
    Csi500,
    #[serde(rename = "000906.SH")]
    Csi800,
    #[serde(rename = "000852.SH")]
    Csi1000,
    #[serde(rename = "000985.SH")]
    CsiAll,
}

impl PoolIndex {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            PoolIndex::Csi300 => "000300.SH",
            PoolIndex::Csi500 => "000905.SH",
            PoolIndex::Csi800 => "000906.SH",
            PoolIndex::Csi1000 => "000852.SH",
            PoolIndex::CsiAll => "000985.SH",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Prefer {
    High,
    Low,
}

impl Prefer {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Prefer::High => "high",
            Prefer::Low => "low",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RefusedCode {
    FutureFunction,
    FormulaNoData,
    FormulaUnsupported,
}

impl RefusedCode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RefusedCode::FutureFunction => "future_function",
            RefusedCode::FormulaNoData => "formula_no_data",
            RefusedCode::FormulaUnsupported => "formula_unsupported",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RelocateMode {
    Move,
    Copy,
}

impl RelocateMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RelocateMode::Move => "move",
            RelocateMode::Copy => "copy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Returns {
    Num,
    Bool,
    Same,
}

impl Returns {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Returns::Num => "num",
            Returns::Bool => "bool",
            Returns::Same => "same",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub enum Role {
    #[serde(rename = "target")]
    Target,
    #[serde(rename = "backup")]
    Backup,
    #[serde(rename = "none")]
    Nothing,
}

impl Role {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Target => "target",
            Role::Backup => "backup",
            Role::Nothing => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RowStatus {
    NotListed,
    Traded,
    Suspended,
    Missing,
}

impl RowStatus {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RowStatus::NotListed => "not_listed",
            RowStatus::Traded => "traded",
            RowStatus::Suspended => "suspended",
            RowStatus::Missing => "missing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ScopeKind {
    All,
    Index,
    Stocks,
}

impl ScopeKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeKind::All => "all",
            ScopeKind::Index => "index",
            ScopeKind::Stocks => "stocks",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SellMode {
    Rebalance,
    Rules,
}

impl SellMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            SellMode::Rebalance => "rebalance",
            SellMode::Rules => "rules",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SellReasonKind {
    Universe,
    Filter,
    NoScore,
    Rank,
    Slots,
}

impl SellReasonKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            SellReasonKind::Universe => "universe",
            SellReasonKind::Filter => "filter",
            SellReasonKind::NoScore => "no_score",
            SellReasonKind::Rank => "rank",
            SellReasonKind::Slots => "slots",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SellRule {
    StopLoss,
    TakeProfit,
    TrailingStop,
    MaxHold,
    SellFormula,
    KeepFormula,
    MinHold,
}

impl SellRule {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            SellRule::StopLoss => "stop_loss",
            SellRule::TakeProfit => "take_profit",
            SellRule::TrailingStop => "trailing_stop",
            SellRule::MaxHold => "max_hold",
            SellRule::SellFormula => "sell_formula",
            SellRule::KeepFormula => "keep_formula",
            SellRule::MinHold => "min_hold",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Buy => "buy",
            Side::Sell => "sell",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum StepKind {
    Condition,
    Group,
}

impl StepKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            StepKind::Condition => "condition",
            StepKind::Group => "group",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum StrategyMode {
    Form,
    Code,
}

impl StrategyMode {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            StrategyMode::Form => "form",
            StrategyMode::Code => "code",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum FillStatus {
    // some days came
    Filled,
    // nothing was missing
    Whole,
    // days are missing, and none of them came
    NothingCame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum RefetchStatus {
    // something is different, and saved as a new version
    Changed,
    // BaoStock gives what the data has, or less
    Same,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum UpdateStatus {
    Updated,
    UpToDate,
    NotPublished,
    Conflicts,
    Rejected,
}

impl UpdateStatus {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateStatus::Updated => "updated",
            UpdateStatus::UpToDate => "up_to_date",
            UpdateStatus::NotPublished => "not_published",
            UpdateStatus::Conflicts => "conflicts",
            UpdateStatus::Rejected => "rejected",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum VariableKind {
    Num,
    Bool,
    Const,
}

impl VariableKind {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            VariableKind::Num => "num",
            VariableKind::Bool => "bool",
            VariableKind::Const => "const",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Weighting {
    Equal,
    Score,
    Formula,
}

impl Weighting {
    /// The value as the JSON has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Weighting::Equal => "equal",
            Weighting::Score => "score",
            Weighting::Formula => "formula",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum HomeSource {
    Argument,
    Environment,
    Config,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum SetupSource {
    Baostock,
    Import,
    Existing,
}

/// Years of history a build starts with: Literal[1, 3, 5], written as the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Years {
    One,
    Three,
    Five,
}

impl Years {
    pub fn count(self) -> i64 {
        match self {
            Years::One => 1,
            Years::Three => 3,
            Years::Five => 5,
        }
    }

    pub fn of(count: i64) -> Option<Years> {
        [Years::One, Years::Three, Years::Five]
            .into_iter()
            .find(|years| years.count() == count)
    }
}

impl Serialize for Years {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_i64(self.count())
    }
}

impl<'de> Deserialize<'de> for Years {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let count = i64::deserialize(from)?;
        Years::of(count).ok_or_else(|| serde::de::Error::custom(format!("{count} is not 1, 3 or 5")))
    }
}

impl JsonSchema for Years {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Years".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"enum": [1, 3, 5], "type": "integer"})
    }
}

/// What a market condition does while it is not met.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum MarketAction {
    NoBuys,
    SellAll,
}

/// Why a market condition has no value: the index has no bar that day, too few before it, or the formula has none, as a
/// division by 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum MarketUnknown {
    NoBar,
    TooFewBars,
    NoValue,
}
