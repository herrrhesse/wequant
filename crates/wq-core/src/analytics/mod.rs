//! Run metrics, and the day and period views built from the same definitions (wequant/analytics): pure functions of a
//! run's records.

mod metric;
mod metrics;
mod records;
mod series;
mod spec;
mod views;

pub use metric::{Amount, METRICS_VERSION, Metric, Metrics, Reason, Unit, metrics_json};
pub use metrics::compute_metrics;
pub use records::{BadRecords, Records};
pub use spec::MetricSpec;
pub use views::{DayView, PeriodView, Span, daily_view, period_view};
