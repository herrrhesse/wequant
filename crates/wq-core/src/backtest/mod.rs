//! A backtest (wequant/backtest/backtest.py and data.py): a strategy, its window, cash, execution, benchmark, metric
//! conventions and data options, read from its form and checked.

pub mod anomalies;
pub mod book;
pub mod causes;
pub mod engine;
pub mod play;
pub mod result;
pub mod trades;
pub mod versions;
pub mod warnings;

use wq_store::pytext::repr_str;

use crate::account::execution::{Execution, check_cash, limit_cash};
use crate::analytics::MetricSpec;
use crate::canonical::canonical;
use crate::expr::Value;
use crate::strategy::errors::SpecError;
use crate::strategy::form::{
    AsRun, Date, Described, Fields, Read, choose, float, option, parse_form, read_bool, read_date, read_float,
    read_option, read_str, repr_tuple, text,
};
use crate::strategy::{FormError, Strategy};

pub const ANOMALY_MODES: &[&str] = &["flag", "exclude_day"];
pub const BENCHMARK: &str = "000300.SH";
/// The starting cash of a backtest that names none, in yuan.
pub const CASH: f64 = 1_000_000.0;

/// How a run reads anomalous data: flag uses every value and reports what it used; exclude_day reads the days of
/// error-level anomalies, and of suspicious ones too when exclude_suspicious, as missing data.
#[derive(Clone, Debug, PartialEq)]
pub struct DataOptions {
    pub anomalies: &'static str,
    /// Only with exclude_day.
    pub exclude_suspicious: bool,
}

impl Default for DataOptions {
    fn default() -> DataOptions {
        DataOptions {
            anomalies: "flag",
            exclude_suspicious: false,
        }
    }
}

impl DataOptions {
    /// The options a form describes.
    pub fn from_form(form: &Value) -> Result<DataOptions, FormError> {
        parse_form(form).map_err(|raised| raised.into_form_error())
    }

    /// The levels of anomalies whose days a run reads as missing.
    pub fn excluded(&self) -> &'static [&'static str] {
        match (self.anomalies, self.exclude_suspicious) {
            ("flag", _) => &[],
            (_, true) => &["error", "suspicious"],
            _ => &["error"],
        }
    }

    pub fn form(&self) -> Value {
        Value::Dict(vec![
            ("anomalies".into(), text(self.anomalies)),
            ("exclude_suspicious".into(), Value::Bool(self.exclude_suspicious)),
        ])
    }
}

#[derive(Default)]
pub(crate) struct DataForm {
    anomalies: Option<String>,
    exclude_suspicious: Option<bool>,
}

impl Described for DataOptions {
    const NAME: &'static str = "DataOptions";
    const FIELDS: &'static [(&'static str, bool)] = &[("anomalies", false), ("exclude_suspicious", false)];
    type Partial = DataForm;

    fn read(p: &mut DataForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "anomalies" => p.anomalies = Some(read_str(value)?),
            _ => p.exclude_suspicious = Some(read_bool(value)?),
        }
        Ok(())
    }

    fn build(p: DataForm) -> Read<DataOptions> {
        let anomalies = match p.anomalies {
            None => "flag",
            Some(given) => choose(ANOMALY_MODES, &Value::Str(given.clone())).ok_or_else(|| {
                let message = format!("{} is not one of {}", repr_str(&given), repr_tuple(ANOMALY_MODES));
                SpecError::at("not_a_choice", "anomalies", message)
            })?,
        };
        let exclude_suspicious = p.exclude_suspicious.unwrap_or(false);
        if exclude_suspicious && anomalies != "exclude_day" {
            return Err(SpecError::at(
                "requires",
                "exclude_suspicious",
                "applies to anomalies exclude_day only",
            )
            .into());
        }
        Ok(DataOptions {
            anomalies,
            exclude_suspicious,
        })
    }
}

/// A strategy traded from the close of start to end with cash, costs, data options, a benchmark and metric
/// conventions.
#[derive(Clone, Debug, PartialEq)]
pub struct Backtest {
    pub strategy: Strategy,
    /// Base day: the first trading day on or after it; None: the panel's first day.
    pub start: Option<Date>,
    /// Last day: the last trading day on or before it; None: the panel's last day.
    pub end: Option<Date>,
    /// Yuan, a positive whole number of fen.
    pub cash: f64,
    pub execution: Execution,
    /// An index_bars code; None: no benchmark column.
    pub benchmark: Option<String>,
    pub metrics: MetricSpec,
    pub data: DataOptions,
}

impl Backtest {
    /// The backtest a form describes.
    pub fn from_form(form: &Value) -> Result<Backtest, FormError> {
        parse_form(form).map_err(|raised| raised.into_form_error())
    }

    /// The backtest a record says was run, by Python's rules alone: to be shown, as the App may not be able to run it.
    pub fn as_run(form: &Value) -> Result<Backtest, FormError> {
        let read: Read<AsRun<Backtest>> = parse_form(form);
        read.map(|AsRun(backtest)| backtest)
            .map_err(|raised| raised.into_form_error())
    }

    /// The starting cash of the backtest a record says was run, which leaves the default out.
    pub fn cash_as_run(form: &Value) -> Option<f64> {
        match form.get("cash") {
            None => Some(CASH),
            Some(Value::Float(cash)) => Some(*cash),
            Some(Value::Int(cash)) => Some(*cash as f64),
            Some(_) => None,
        }
    }

    /// Its canonical form: defaults left out, but execution, metrics and data always in full.
    pub fn form(&self) -> Value {
        #[allow(clippy::float_cmp)] // a default is the very number
        let cash = self.cash == CASH;
        let day = |d: Option<Date>| option(d.map(|d| text(&d.iso())));
        Fields::default()
            .put("strategy", self.strategy.form())
            .unless(self.start.is_none(), "start", || day(self.start))
            .unless(self.end.is_none(), "end", || day(self.end))
            .unless(cash, "cash", || float(self.cash))
            .put("execution", self.execution.form())
            .unless(self.benchmark.as_deref() == Some(BENCHMARK), "benchmark", || {
                option(self.benchmark.as_deref().map(text))
            })
            .put("metrics", self.metrics.form())
            .put("data", self.data.form())
            .done()
    }

    /// canonical(self.form).
    pub fn key(&self) -> String {
        canonical(&self.form())
    }
}

#[derive(Default)]
pub(crate) struct BacktestForm {
    strategy: Option<Strategy>,
    start: Option<Option<Date>>,
    end: Option<Option<Date>>,
    cash: Option<f64>,
    execution: Option<Execution>,
    benchmark: Option<Option<String>>,
    metrics: Option<MetricSpec>,
    data: Option<DataOptions>,
}

impl Described for Backtest {
    const NAME: &'static str = "Backtest";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("strategy", true),
        ("start", false),
        ("end", false),
        ("cash", false),
        ("execution", false),
        ("benchmark", false),
        ("metrics", false),
        ("data", false),
    ];
    type Partial = BacktestForm;

    fn read(p: &mut BacktestForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "strategy" => p.strategy = Some(parse_form(value)?),
            "start" => p.start = Some(read_option(value, read_date)?),
            "end" => p.end = Some(read_option(value, read_date)?),
            "cash" => p.cash = Some(read_float(value)?),
            "execution" => p.execution = Some(parse_form(value)?),
            "benchmark" => p.benchmark = Some(read_option(value, read_str)?),
            "metrics" => p.metrics = Some(parse_form(value)?),
            _ => p.data = Some(parse_form(value)?),
        }
        Ok(())
    }

    fn build(p: BacktestForm) -> Read<Backtest> {
        let backtest = p.built()?;
        match limit_cash(backtest.cash) {
            Ok(()) => Ok(backtest),
            Err(message) => Err(SpecError::at("out_of_range", "cash", message).into()),
        }
    }
}

impl Described for AsRun<Backtest> {
    const NAME: &'static str = Backtest::NAME;
    const FIELDS: &'static [(&'static str, bool)] = Backtest::FIELDS;
    type Partial = BacktestForm;

    fn read(p: &mut BacktestForm, field: &str, value: &Value) -> Read<()> {
        if field != "execution" {
            return Backtest::read(p, field, value);
        }
        let AsRun(execution) = parse_form(value)?;
        p.execution = Some(execution);
        Ok(())
    }

    fn build(p: BacktestForm) -> Read<AsRun<Backtest>> {
        Ok(AsRun(p.built()?))
    }
}

impl BacktestForm {
    /// The window inside the strategy's anchor, cash a positive whole number of fen, a benchmark not empty.
    fn built(self) -> Result<Backtest, SpecError> {
        let backtest = Backtest {
            strategy: self.strategy.expect("a required field"),
            start: self.start.flatten(),
            end: self.end.flatten(),
            cash: self.cash.unwrap_or(CASH),
            execution: self.execution.unwrap_or_default(),
            benchmark: self.benchmark.unwrap_or_else(|| Some(BENCHMARK.into())),
            metrics: self.metrics.unwrap_or_default(),
            data: self.data.unwrap_or_default(),
        };
        let out = |field: &str, message: String| Err(SpecError::at("out_of_range", field, message));
        if let (Some(start), Some(end)) = (backtest.start, backtest.end)
            && start > end
        {
            return out("start", format!("{} is after end {}", start.iso(), end.iso()));
        }
        if let (Some(start), Some(anchor)) = (backtest.start, backtest.strategy.anchor)
            && start < anchor
        {
            return out(
                "start",
                format!("{} is before the strategy's anchor {}", start.iso(), anchor.iso()),
            );
        }
        if let Err(message) = check_cash(backtest.cash) {
            return out("cash", message);
        }
        if backtest.benchmark.as_deref() == Some("") {
            let message = "'' is neither None nor an index code".to_string();
            return Err(SpecError::at("wrong_type", "benchmark", message));
        }
        Ok(Backtest {
            cash: backtest.cash + 0.0,
            ..backtest
        })
    }
}
