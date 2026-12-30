//! One archived run as its answers read it: the parts of the record they share, checked.

use std::sync::OnceLock;

use serde::Deserialize;
use wq_core::account::{Ledger, Order, Status};
use wq_core::analytics::{BadRecords, Records, Span, daily_view, period_view};
use wq_core::backtest::Backtest;
use wq_core::backtest::anomalies::counted;
use wq_core::record::{Tables, Use};

use super::orders::Decided;
use super::trades::Traded;
use crate::models::{AnomalyUse, Channel, DailyRow, DataAnomaly, DelistedRow, OrderCounts, PeriodRow, Warning};
use crate::ops::anomalies::{self, Axes, anomaly_use, data_anomaly};
use crate::ops::strategies;
use crate::runs::{NotRead, Record, Summary};
use crate::types::Date;

/// How many uses of anomalous data an answer shows (S2.11).
const SAMPLE: usize = 20;

/// An archived run; what an answer makes of it fails as damage where the record holds what no run has.
pub struct Opened {
    pub summary: Summary,
    pub backtest: Backtest,
    pub ledger: Ledger,
    /// The engine's warnings, then the service's.
    pub warnings: Vec<Warning>,
    /// The days something was decided on, as rows of dates.
    pub decision_days: Vec<usize>,
    pub dates: Vec<i32>,
    pub codes: Vec<String>,
    record: Record,
    benchmark: Option<Vec<f64>>,
    uses: Vec<Use>,
    decided: OnceLock<Decided>,
    traded: OnceLock<Traded>,
}

impl Opened {
    pub fn of(record: Record) -> Result<Opened, NotRead> {
        let summary = record.summary.clone();
        let description = record.inputs.get("description");
        let backtest = Backtest::as_run(description.expect("a run's strategy is in it"));
        let backtest = backtest.map_err(|error| record.damaged(strategies::refused(error, &[]).message))?;
        let mut warnings = record.warnings()?;
        warnings.extend(summary.made.warnings.iter().cloned());
        let tables = record.tables()?;
        let refused = |error| record.not_read(error);
        let mut days: Vec<usize> = tables.funnel().map_err(refused)?.iter().map(|step| step.row).collect();
        days.dedup();
        let run = Opened {
            ledger: tables.ledger().map_err(refused)?,
            benchmark: tables.benchmark().map_err(refused)?,
            uses: tables.anomalies().map_err(refused)?,
            decision_days: days,
            dates: tables.dates,
            codes: tables.codes,
            summary,
            backtest,
            warnings,
            record,
            decided: OnceLock::new(),
            traded: OnceLock::new(),
        };
        match run.records().check() {
            Ok(()) => Ok(run),
            Err(why) => Err(run.record.damaged(why)),
        }
    }

    /// What it decided, read from the record the first time it is asked for.
    pub fn decided(&self) -> Result<&Decided, NotRead> {
        if let Some(decided) = self.decided.get() {
            return Ok(decided);
        }
        let decided = Decided::of(self)?;
        Ok(self.decided.get_or_init(|| decided))
    }

    /// Its trades, computed the first time they are asked for.
    pub fn traded(&self) -> Result<&Traded, NotRead> {
        if let Some(traded) = self.traded.get() {
            return Ok(traded);
        }
        let traded = Traded::of(self)?;
        Ok(self.traded.get_or_init(|| traded))
    }

    pub fn delisted(&self) -> Result<Vec<DelistedRow>, NotRead> {
        let row = |held: &wq_core::account::Cleared| {
            Ok(DelistedRow {
                date: self.date(self.dates[held.row])?,
                code: self.codes[held.col].clone(),
                treatment: self.choice(held.treatment.name())?,
                shares: held.shares,
                value: held.value,
                cash: held.cash,
            })
        };
        self.ledger.delisted.iter().map(row).collect()
    }

    /// What the run used of anomalous data; None without a use.
    pub fn anomalies(&self) -> Result<Option<DataAnomaly>, NotRead> {
        let found = data_anomaly(&self.uses, self.backtest.data.excluded(), self.axes(), SAMPLE);
        found.map_err(|why| self.record.damaged(why))
    }

    pub fn anomaly_use(&self, used: &Use) -> Result<AnomalyUse, NotRead> {
        anomaly_use(used, self.axes()).map_err(|why| self.record.damaged(why))
    }

    fn axes(&self) -> Axes<'_> {
        Axes {
            dates: &self.dates,
            codes: &self.codes,
        }
    }

    pub fn daily(&self) -> Result<Vec<DailyRow>, NotRead> {
        let days = daily_view(&self.records()).map_err(|why: BadRecords| self.record.damaged(why))?;
        let row = |day: wq_core::analytics::DayView| {
            Ok(DailyRow {
                date: self.date(day.date)?,
                equity: day.equity,
                cash: day.cash,
                bought: day.bought,
                sold: day.sold,
                benchmark: day.benchmark,
                positions: day.positions as i64,
                invested: day.invested,
                nav: day.nav,
                benchmark_nav: day.benchmark_nav,
                excess: day.excess,
                drawdown: day.drawdown,
                exposure: day.exposure,
            })
        };
        days.into_iter().map(row).collect()
    }

    pub fn periods(&self, span: Span) -> Result<Vec<PeriodRow>, NotRead> {
        let periods = period_view(&self.records(), span).map_err(|why| self.record.damaged(why))?;
        let row = |period: wq_core::analytics::PeriodView| PeriodRow {
            period: period.period,
            return_: period.growth,
            benchmark_return: period.benchmark_growth,
            excess: period.excess,
            max_drawdown: period.max_drawdown,
        };
        Ok(periods.into_iter().map(row).collect())
    }

    /// The uses of anomalous data the filters let through, in the record's order.
    pub fn uses(&self, channel: Option<Channel>, code: Option<&str>) -> Vec<&Use> {
        let channel = channel.map(Channel::as_str);
        let found = self.uses.iter().filter(|used| {
            channel.is_none_or(|channel| *used.channel == *channel)
                && code.is_none_or(|code| self.codes[used.col] == code)
        });
        found.collect()
    }

    pub fn record(&self) -> &Record {
        &self.record
    }

    pub fn tables(&self) -> Result<Tables<'_>, NotRead> {
        self.record.tables()
    }

    /// Why a table does not read.
    pub fn not_read(&self, error: wq_store::Error) -> NotRead {
        self.record.not_read(error)
    }

    pub fn damaged(&self, why: String) -> NotRead {
        self.record.damaged(why)
    }

    fn records(&self) -> Records<'_> {
        Records {
            dates: &self.dates,
            ledger: &self.ledger,
            benchmark: self.benchmark.as_deref(),
        }
    }

    pub fn date(&self, days: i32) -> Result<Date, NotRead> {
        anomalies::date(days).map_err(|why| self.record.damaged(why))
    }

    /// The choice a name of the record stands for.
    pub fn choice<'de, T: Deserialize<'de>>(&self, name: &'de str) -> Result<T, NotRead> {
        anomalies::choice(name).map_err(|why| self.record.damaged(why))
    }
}

/// The rebalance orders by status and rejection reason; the forced ones of delisted holdings apart.
pub fn order_counts(orders: &[Order]) -> OrderCounts {
    let (forced, trades): (Vec<&Order>, Vec<&Order>) = orders.iter().partition(|order| order.forced());
    let of = |status: Status| trades.iter().filter(move |order| order.status == status);
    let reasons = |orders: &mut dyn Iterator<Item = &&Order>| {
        let names = orders.filter_map(|order| order.reason.map(wq_core::account::Reason::name));
        counted(names)
            .into_iter()
            .map(|(name, n)| (name.to_string(), n as i64))
            .collect()
    };
    OrderCounts {
        total: trades.len() as i64,
        filled: of(Status::Filled).count() as i64,
        partial: of(Status::Partial).count() as i64,
        rejected: of(Status::Rejected).count() as i64,
        rejected_by_reason: reasons(&mut of(Status::Rejected)),
        forced: reasons(&mut forced.iter()),
    }
}
