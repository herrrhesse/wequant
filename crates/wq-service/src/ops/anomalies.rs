//! What a run or a screen used of anomalous data, as answers have it.

use serde::Deserialize;
use serde::de::value::Error as Mismatch;
use serde::de::{Error, IntoDeserializer};
use wq_core::backtest::anomalies::used;
use wq_core::record::{Name, Use};
use wq_store::date::iso;

use crate::models::{AnomalyUse, DataAnomaly, LevelCounts};
use crate::types::Date;

/// The days and stocks the uses' rows and columns stand for.
#[derive(Clone, Copy)]
pub struct Axes<'a> {
    pub dates: &'a [i32],
    pub codes: &'a [String],
}

/// What the uses come to, the first of them shown up to sample; None without one. Refused where they hold what no use
/// does, which only a damaged record's can.
pub fn data_anomaly(
    uses: &[Use],
    excluded: &[&str],
    axes: Axes,
    sample: usize,
) -> Result<Option<DataAnomaly>, Mismatch> {
    if uses.is_empty() {
        return Ok(None);
    }
    let found = used(uses, excluded);
    let level = |name: &str| found.levels.get(name).map_or(0, |&n| n as i64);
    let kinds = found.kinds.iter().map(|(kind, &n)| ((*kind).to_string(), n as i64));
    let shown = uses.iter().take(sample).map(|used| anomaly_use(used, axes));
    Ok(Some(DataAnomaly {
        codes: found.codes as i64,
        cells: found.cells as i64,
        levels: LevelCounts {
            error: level("error"),
            suspicious: level("suspicious"),
            notice: level("notice"),
        },
        kinds: kinds.collect(),
        decisions: found.decisions as i64,
        fills: found.fills as i64,
        max_share: found.largest.map_or(0.0, |(share, _)| share),
        max_share_day: found.largest.map(|(_, row)| date(axes.dates[row])).transpose()?,
        unavoidable: found.unavoidable as i64,
        sample: shown.collect::<Result<_, _>>()?,
    }))
}

pub fn anomaly_use(used: &Use, axes: Axes) -> Result<AnomalyUse, Mismatch> {
    let text = |name: &Option<Name>| name.as_ref().map(ToString::to_string);
    Ok(AnomalyUse {
        date: date(axes.dates[used.row])?,
        code: axes.codes[used.col].clone(),
        channel: choice(&used.channel)?,
        anomaly_date: date(used.anomaly_date)?,
        kind: used.kind.to_string(),
        anomaly_class: choice(&used.class)?,
        level: choice(&used.level)?,
        root: text(&used.root),
        full_history: used.full_history,
        decision: used.decision.as_ref().map(|name| choice(name)).transpose()?,
        order_status: text(&used.order_status),
        value: used.value,
        share: used.share,
        seq: i64::from(used.seq),
    })
}

pub fn date(days: i32) -> Result<Date, Mismatch> {
    Date::parse(&iso(days)).ok_or_else(|| Mismatch::custom(format!("its day {days} is no date")))
}

/// The choice of a model a name stands for.
pub fn choice<'de, T: Deserialize<'de>>(name: &'de str) -> Result<T, Mismatch> {
    T::deserialize(name.into_deserializer())
}
