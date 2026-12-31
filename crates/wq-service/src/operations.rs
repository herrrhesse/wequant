//! The operations of the Rust version: each one's name, request and result type, and its function once it is
//! ported. The order is the Python contract's (contract.OPERATIONS), so `schema` lists them the same way.
//!
//! Only the operations the plan keeps for certain are here: "迁移：计算和产品功能" and "迁移：读数据", plus the
//! strategy operations added since (strategy_import_preview, strategy_code_check, strategy_code_reference).

use std::borrow::Cow;

use schemars::{JsonSchema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::json::JsonValue;
use crate::models::*;
use crate::types::{Exit, JobOutput};
use crate::{Context, ops};

/// One operation.
pub struct Operation {
    pub name: &'static str,
    /// The request model's schema name.
    pub request: fn() -> Cow<'static, str>,
    /// The result model's schema name.
    pub result: fn() -> Cow<'static, str>,
    /// Adds the request and result models to a generator.
    pub(crate) schemas: fn(&mut SchemaGenerator),
    /// The operation on a validated request: its result's JSON, or the ErrorBody of its failure.
    pub(crate) run: fn(JsonValue, &Context) -> Result<String, ErrorBody>,
    /// Whether the Rust version computes it yet; not: a valid request fails with not_ported.
    pub ported: bool,
}

/// The result of a ported operation, or its failure.
pub type Answer<R> = Result<R, ErrorBody>;

/// An operation on a validated request, its result as JSON.
fn run<Q: DeserializeOwned, R: Serialize>(
    value: JsonValue,
    context: &Context,
    operation: fn(Q, &Context) -> Answer<R>,
) -> Result<String, ErrorBody> {
    let result = run_text(value, context, operation)?;
    Ok(serde_json::to_string(&result).expect("a result serializes"))
}

/// An operation on a validated request that gives its result's JSON itself.
fn run_text<Q: DeserializeOwned, R>(
    value: JsonValue,
    context: &Context,
    operation: fn(Q, &Context) -> Answer<R>,
) -> Result<R, ErrorBody> {
    // The validator accepted the value, so it reads; a failure here is a bug of the validator.
    let request = Q::deserialize(value).map_err(|e| {
        ErrorBody::new(
            Exit::Internal,
            format!("ValueError: request does not read: {e}"),
            vec![],
            true,
        )
    })?;
    operation(request, context)
}

/// The failure of an operation the Rust version does not compute yet, as wq op reports it (crates/wq-cli).
pub fn not_ported(name: &str) -> ErrorBody {
    let message = format!("operation {name} is not in the Rust version yet");
    let mut body = ErrorBody::one(Exit::Usage, "not_ported", message);
    body.detail[0].hint = Some(NOT_PORTED_HINT.to_string());
    body
}

pub const NOT_PORTED_HINT: &str = "桌面版还没有这个功能";

macro_rules! operations {
    ($($name:ident: $request:ty => $result:ty $(= $operation:path $(as $text:ident)?)?;)*) => {
        pub const OPERATIONS: &[Operation] = &[$(
            Operation {
                name: stringify!($name),
                request: <$request as JsonSchema>::schema_name,
                result: <$result as JsonSchema>::schema_name,
                schemas: |generator| {
                    generator.subschema_for::<$request>();
                    generator.subschema_for::<$result>();
                },
                run: operations!(@run $name, $request, $result $(, $operation $(, $text)?)?),
                ported: operations!(@ported $($operation)?),
            },
        )*];
    };
    (@run $name:ident, $request:ty, $result:ty, $operation:path, text) => {
        |value, context| run_text::<$request, String>(value, context, $operation)
    };
    (@run $name:ident, $request:ty, $result:ty, $operation:path) => {
        |value, context| run::<$request, $result>(value, context, $operation)
    };
    (@run $name:ident, $request:ty, $result:ty) => {
        |_, _| Err(not_ported(stringify!($name)))
    };
    (@ported $operation:path) => { true };
    (@ported) => { false };
}

operations! {
    data_status: StatusRequest => DataStatus = ops::status::data_status;
    data_calendar: CalendarRequest => Calendar = ops::calendar::data_calendar;
    data_securities: SecuritiesRequest => Securities = ops::securities::data_securities;
    data_bars: BarsRequest => Bars = ops::bars::data_bars;
    data_issues: IssuesRequest => Issues = ops::issues::data_issues;
    data_delistings: DelistingsRequest => Delistings = ops::delistings::data_delistings;
    data_index_bars: IndexBarsRequest => IndexBars = ops::index_bars::data_index_bars;
    data_update: UpdateRequest => UpdateResult = ops::update::data_update;
    data_use_home: UseHomeRequest => HomeSwitched = ops::homes::data_use_home;
    data_relocate: RelocateRequest => Relocated = ops::relocate::data_relocate;
    setup_status: SetupStatusRequest => SetupStatus = ops::homes::setup_status;
    setup_save: SetupSaveRequest => SetupStatus = ops::homes::setup_save;
    data_build_estimate: BuildEstimateRequest => BuildEstimate = ops::build::data_build_estimate;
    data_build: BuildRequest => BuildResult = ops::build::data_build;
    data_backfill: BackfillRequest => BackfillResult = ops::backfill::data_backfill;
    data_extend_estimate: ExtendEstimateRequest => ExtendEstimate = ops::extend::data_extend_estimate;
    data_extend: ExtendRequest => ExtendResult = ops::extend::data_extend;
    data_fill_estimate: FillEstimateRequest => FillEstimate = ops::fill::data_fill_estimate;
    data_fill: FillRequest => FillResult = ops::fill::data_fill;
    data_refetch: RefetchRequest => RefetchResult = ops::refetch::data_refetch;
    data_own_check: OwnRequest => OwnCheck = ops::own::data_own_check;
    data_own_import: OwnRequest => OwnImported = ops::own::data_own_import;
    data_resolve_list: ResolveListRequest => ResolvePage = ops::resolutions::data_resolve_list;
    expr_check: ExprRequest => ExprCheck = ops::expr::expr_check;
    expr_eval: EvalRequest => EvalResult = ops::expr::expr_eval;
    expr_indicators: IndicatorsRequest => Indicators = ops::indicators::expr_indicators;
    formula_check: FormulaRequest => FormulaCheck = ops::formula::formula_check;
    formula_trial: TrialRequest => Trial = ops::trial::formula_trial;
    formula_format: FormatRequest => Formatted = ops::formula::formula_format;
    formula_vocab: VocabRequest => Vocab = ops::formula_vocab::formula_vocab;
    strategy_validate: StrategyRequest => StrategyCheck = ops::strategies::strategy_validate;
    strategy_summary: StrategyRequest => StrategySummary = ops::strategies::strategy_summary;
    strategy_numbers: StrategyRequest => StrategyNumbers = ops::backtest::strategy_numbers;
    strategy_schema: StrategySchemaRequest => StrategySchema = ops::strategy_schema;
    strategy_save: SaveRequest => SavedVersion = ops::strategies::strategy_save;
    strategy_list: StrategyListRequest => StrategyList = ops::strategies::strategy_list;
    strategy_versions: VersionsRequest => StrategyVersions = ops::strategies::strategy_versions;
    strategy_show: ShowRequest => SavedStrategy = ops::strategies::strategy_show;
    strategy_archive: ArchiveRequest => StrategyInfo = ops::strategies::strategy_archive;
    strategy_export: ExportStrategyRequest => Exported = ops::strategy_export::strategy_export;
    strategy_import_preview: StrategyFileText => ImportPreview = ops::strategy_files::strategy_import_preview;
    strategy_import: StrategyImportRequest => StrategiesImported = ops::strategy_files::strategy_import;
    strategy_schedule: ScheduleRequest => Schedule = ops::schedule::strategy_schedule;
    strategy_templates: TemplatesRequest => Templates = ops::templates::strategy_templates;
    strategy_code_check: CodeCheckRequest => CodeCheck = ops::code::strategy_code_check;
    strategy_code_reference: CodeReferenceRequest => CodeReference = ops::code_reference::strategy_code_reference;
    pools_list: PoolsListRequest => PoolList = ops::pools::pools_list;
    pools_show: PoolRequest => PoolOut = ops::pools::pools_show;
    pools_save: PoolSaveRequest => PoolOut = ops::pools::pools_save;
    pools_delete: PoolRequest => PoolOut = ops::pools::pools_delete;
    pools_parse: ParseRequest => ParsedStocks = ops::pools::pools_parse;
    pools_from_index: IndexPoolRequest => IndexPool = ops::pools::pools_from_index;
    pools_export: PoolRequest => PoolCsv = ops::pools::pools_export;
    pools_import: PoolImportRequest => PoolImported = ops::pools::pools_import;
    screen: ScreenRequest => ScreenResult = ops::screen::screen;
    backtest: BacktestRequest => BacktestResult = ops::backtest::backtest;
    runs_list: RunsListRequest => RunsPage = ops::runs::runs_list;
    runs_show: RunRequest => RunDetail = ops::runs::runs_show;
    runs_report: RunRequest => RunReport = ops::runs::runs_report;
    runs_rerun: RunRequest => RunComparison = ops::runs::runs_rerun;
    runs_diff: RunDiffRequest => RunDiff = ops::runs::runs_diff;
    runs_orders: OrdersRequest => OrdersPage = ops::runs::runs_orders;
    runs_day: RunDayRequest => RunDay = ops::runs::runs_day;
    runs_anomalies: AnomaliesRequest => AnomaliesPage = ops::runs::runs_anomalies;
    runs_pin: PinRunRequest => SettingsOut = ops::runs::runs_pin;
    runs_rename: RenameRunRequest => RunRenamed = ops::runs::runs_rename;
    runs_delete: DeleteRunRequest => RunDeleted = ops::runs::runs_delete;
    runs_export: ExportRunRequest => Exported = ops::runs::runs_export;
    runs_import: ImportRequest => RunImported = ops::runs::runs_import;
    explain: ExplainRequest => Explain = ops::explain::explain;
    jobs_start: JobStartRequest => JobInfo = ops::jobs::jobs_start;
    jobs_list: JobsListRequest => JobList = ops::jobs::jobs_list;
    jobs_show: JobRef => JobInfo = ops::jobs::jobs_show;
    jobs_cancel: JobRef => JobInfo = ops::jobs::jobs_cancel;
    jobs_try_now: JobRef => JobInfo = ops::jobs::jobs_try_now;
    jobs_result: JobRef => JobOutput = ops::jobs::jobs_result as text;
    storage_usage: UsageRequest => StorageUsage = ops::storage::storage_usage;
    storage_cleanup: CleanupRequest => Cleanup = ops::storage::storage_cleanup;
    settings_show: SettingsRequest => SettingsOut = ops::storage::settings_show;
    settings_update: SettingsUpdate => SettingsOut = ops::storage::settings_update;
    labels: LabelsRequest => Labels = ops::labels::labels;
    schema: SchemaRequest => ServiceSchema = ops::schema;
    folder_check: FolderCheckRequest => FolderCheck = ops::folder_check::folder_check;
    data_versions: KeptVersionsRequest => KeptVersions = ops::versions::data_versions;
    data_version_change: VersionChangeRequest => VersionChanged = ops::versions::data_version_change;
    data_rebuild_manifest: RebuildRequest => Rebuild = ops::rebuild::data_rebuild_manifest;
    runs_table_export: RunTableRequest => RunTableWritten = ops::runs::runs_table_export;
    runs_trades: TradesRequest => TradesPage = ops::runs::runs_trades;
    backtest_sweep: SweepRequest => SweepResult = ops::backtest::backtest_sweep;
    source_check: SourceCheckRequest => SourceCheck = ops::source_check::source_check;
}

/// Every operation of the contract, the App's own included, by name, with whether the Rust version computes it.
pub fn listed() -> Vec<(&'static str, bool)> {
    let typed = OPERATIONS.iter().map(|o| (o.name, o.ported));
    let mut all: Vec<_> = typed.chain(UNTYPED.iter().map(|name| (*name, false))).collect();
    all.sort_unstable();
    all
}

/// The operation called name.
pub fn find(name: &str) -> Option<&'static Operation> {
    OPERATIONS.iter().find(|o| o.name == name)
}

/// The operation called name, if the Rust version computes it.
pub fn ported(name: &str) -> Option<&'static Operation> {
    find(name).filter(|operation| operation.ported)
}

/// The contract's other operations, in its order: building and updating the store, data roots, the expert pipeline
/// (plan: "迁移：建库更新", "简化", "删除", "只留专家管线"), not typed here until the plan settles what of them the Rust
/// version keeps. Any request to them fails with not_ported, unchecked.
pub const UNTYPED: &[&str] = &[
    "data_check",
    "data_index_check",
    "data_names",
    "data_use_version",
    "data_pin_version",
    "data_export",
    "data_import",
    "fs_places",
    "fs_list",
    "fs_mkdir",
    "data_verify_submit",
    "data_verify_list",
    "data_resolve_approve",
    "data_resolve_reject",
];
