//! The types the models share that are no plain struct: codes, dates, free JSON, the exit codes, and the unions of
//! several types. Each JSON Schema is the one pydantic writes for the Python type (schema::pydantic finishes it).

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use crate::models::{
    BackfillResult, BacktestResult, BuildResult, ConditionSpec, ExtendResult, FillResult, FormulaSpec, GroupSpec,
    OwnImported, RefetchResult, Relocated, UpdateResult,
};

/// A well-formed wequant code such as 600000.SH (base.Code): six digits, a dot and SH, SZ or BJ.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Code(pub String);

impl Code {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl JsonSchema for Code {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Code".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "x-check": "code"})
    }
}

/// A calendar day, written YYYY-MM-DD as Python's date.isoformat() writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// The day, if it is one of Python's dates (years 1 to 9999).
    pub fn new(year: u16, month: u8, day: u8) -> Option<Date> {
        let valid = (1..=9999).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= days_in(year, month);
        valid.then_some(Date { year, month, day })
    }

    /// The day of a YYYY-MM-DD text; None for anything else.
    pub fn parse(text: &str) -> Option<Date> {
        let b = text.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let digits = |r: std::ops::Range<usize>| -> Option<u16> {
            b[r].iter()
                .try_fold(0u16, |n, c| c.is_ascii_digit().then(|| n * 10 + u16::from(c - b'0')))
        };
        Date::new(
            digits(0..4)?,
            u8::try_from(digits(5..7)?).ok()?,
            u8::try_from(digits(8..10)?).ok()?,
        )
    }

    /// The day so many days after 1970-01-01 (before it when negative); None outside Python's years.
    pub fn from_epoch_days(days: i64) -> Option<Date> {
        // Howard Hinnant's civil_from_days.
        let z = days.checked_add(719_468)?;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        Date::new(
            u16::try_from(year).ok()?,
            u8::try_from(month).ok()?,
            u8::try_from(day).ok()?,
        )
    }

    pub fn year(self) -> u16 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }
}

/// Days of a month, February of a leap year 29.
pub fn days_in(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => 0,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<str>::deserialize(deserializer)?;
        Date::parse(&text).ok_or_else(|| de::Error::custom(format!("not a date YYYY-MM-DD: {text}")))
    }
}

impl JsonSchema for Date {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Date".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": "date"})
    }
}

pub use crate::json::JsonValue;

/// The exit codes of the wequant command (errors.Exit), written as their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exit {
    Ok = 0,
    /// A check ran and found something to act on.
    Problems = 1,
    /// Bad arguments or input, a refused expression included.
    Usage = 2,
    /// No store, store version, code or trading day.
    NotFound = 3,
    /// A data source cannot be reached.
    Unreachable = 4,
    /// Another writer holds the store lock.
    Locked = 5,
    /// A bug (sysexits EX_SOFTWARE).
    Internal = 70,
    /// Ctrl-C (128 + SIGINT).
    Interrupted = 130,
}

impl Exit {
    pub const ALL: [Exit; 8] = [
        Exit::Ok,
        Exit::Problems,
        Exit::Usage,
        Exit::NotFound,
        Exit::Unreachable,
        Exit::Locked,
        Exit::Internal,
        Exit::Interrupted,
    ];

    /// The number the command exits with.
    pub fn code(self) -> u8 {
        self as u8
    }

    /// The Python member's name, e.g. USAGE.
    pub fn name(self) -> &'static str {
        match self {
            Exit::Ok => "OK",
            Exit::Problems => "PROBLEMS",
            Exit::Usage => "USAGE",
            Exit::NotFound => "NOT_FOUND",
            Exit::Unreachable => "UNREACHABLE",
            Exit::Locked => "LOCKED",
            Exit::Internal => "INTERNAL",
            Exit::Interrupted => "INTERRUPTED",
        }
    }
}

impl Serialize for Exit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.code())
    }
}

impl<'de> Deserialize<'de> for Exit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = u8::deserialize(deserializer)?;
        Exit::ALL
            .into_iter()
            .find(|e| e.code() == code)
            .ok_or_else(|| de::Error::custom(format!("no exit code {code}")))
    }
}

impl JsonSchema for Exit {
    fn schema_name() -> Cow<'static, str> {
        "Exit".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Exit codes of the wequant command; README.md lists the same table.",
            "enum": [0, 1, 2, 3, 4, 5, 70, 130],
            "title": "Exit",
            "type": "integer",
        })
    }
}

// One value of a params map (outputs.Params): int, float or str; null is the map's Option. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, JsonSchema)]
#[schemars(inline, untagged)]
pub enum Param {
    Int(i64),
    // An int beyond i64, as its digits.
    #[schemars(skip)]
    Big(String),
    Float(f64),
    Str(String),
}

/// The names and numbers of a sentence, in the order Python gives them.
pub type Params = indexmap::IndexMap<String, Option<Param>>;

impl Serialize for Param {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Param::Int(n) => serializer.serialize_i64(*n),
            // beyond 128 bits, which serde_json cannot write: its float
            Param::Big(digits) => match digits.parse::<i128>() {
                Ok(n) => serializer.serialize_i128(n),
                Err(_) => serializer.serialize_f64(digits.parse().expect("an int's digits")),
            },
            Param::Float(x) => serializer.serialize_f64(*x),
            Param::Str(text) => serializer.serialize_str(text),
        }
    }
}

impl Param {
    /// The number as a float; None for a text.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Param::Int(n) => Some(*n as f64),
            Param::Big(digits) => digits.parse().ok(),
            Param::Float(x) => Some(*x),
            Param::Str(_) => None,
        }
    }
}

/// Python's str() of it.
impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Param::Int(n) => write!(f, "{n}"),
            Param::Big(text) | Param::Str(text) => f.write_str(text),
            Param::Float(x) => f.write_str(&crate::pyfmt::repr_float(*x)),
        }
    }
}

impl From<wq_core::strategy::summary::Number> for Param {
    fn from(number: wq_core::strategy::summary::Number) -> Param {
        use wq_core::strategy::{Int, summary::Number};
        match number {
            Number::Int(Int::Small(n)) => Param::Int(n),
            Number::Int(Int::Big(digits)) => Param::Big(digits),
            Number::Float(x) => Param::Float(x),
            Number::Text(text) => Param::Str(text),
        }
    }
}

impl From<&str> for Param {
    fn from(text: &str) -> Param {
        Param::Str(text.to_string())
    }
}

impl From<String> for Param {
    fn from(text: String) -> Param {
        Param::Str(text)
    }
}

impl From<usize> for Param {
    fn from(n: usize) -> Param {
        Param::Int(i64::try_from(n).unwrap_or(i64::MAX))
    }
}

// A resolution's value in store units (resolutions.Resolution.values): int or float; null is the map's Option. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum IntOrFloat {
    Int(i64),
    Float(f64),
}

// A metric's value (outputs.MetricOut.value): float, int or date. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum MetricValue {
    Float(f64),
    Int(i64),
    Date(Date),
}

// One step of an error's loc (base.ErrorDetail.loc): a field name or a list index. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum Loc {
    Key(String),
    Index(i64),
}

impl From<&str> for Loc {
    fn from(key: &str) -> Self {
        Loc::Key(key.to_string())
    }
}

impl From<&wq_core::strategy::Key> for Loc {
    fn from(key: &wq_core::strategy::Key) -> Self {
        match key {
            wq_core::strategy::Key::Name(name) => Loc::from(name.as_str()),
            wq_core::strategy::Key::Index(i) => Loc::from(*i),
        }
    }
}

impl From<usize> for Loc {
    fn from(index: usize) -> Self {
        Loc::Index(i64::try_from(index).unwrap_or(i64::MAX))
    }
}

impl fmt::Display for Loc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Loc::Key(key) => f.write_str(key),
            Loc::Index(index) => write!(f, "{index}"),
        }
    }
}

// An indicator's form (indicators.Indicator.form): a field's name, or an expression tree. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum IndicatorForm {
    Name(String),
    // a bare list in Python (items: {}), not list[JsonValue]
    Form(#[schemars(with = "Vec<serde_json::Value>")] Vec<JsonValue>),
}

// The value of a pool step (explain.PoolCheck.value): float, bool or str. (No doc comment: schemars would make it the schema's description.)
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum PoolCheckValue {
    Float(f64),
    Bool(bool),
    Str(String),
}

/// An expression (specs.ExprForm): a field name, [operator, arguments...] or a formula {text, period}.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExprForm {
    Name(String),
    Form(Vec<JsonValue>),
    Formula(FormulaSpec),
}

impl JsonSchema for ExprForm {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "ExprForm".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let form = generator.subschema_for::<Vec<JsonValue>>();
        let formula = generator.subschema_for::<FormulaSpec>();
        json_schema!({"anyOf": [{"type": "string"}, form, formula], "x-check": "expr_form"})
    }
}

/// A filter (specs.Filter): a group when it has conditions, else a condition.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Filter {
    Condition(ConditionSpec),
    Group(GroupSpec),
}

impl<'de> Deserialize<'de> for Filter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // read on from the value: serde_json's text reader stops at 128 levels
        let value = JsonValue::deserialize(deserializer)?;
        let found = if value.get("conditions").is_some() {
            GroupSpec::deserialize(value).map(Filter::Group)
        } else {
            ConditionSpec::deserialize(value).map(Filter::Condition)
        };
        found.map_err(de::Error::custom)
    }
}

impl JsonSchema for Filter {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Filter".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let condition = generator.subschema_for::<ConditionSpec>();
        let group = generator.subschema_for::<GroupSpec>();
        json_schema!({"anyOf": [condition, group], "x-check": "filter"})
    }
}

/// Literal[False]: a value that is false or absent (screen.Reject.passed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FalseOnly;

impl Serialize for FalseOnly {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(false)
    }
}

impl<'de> Deserialize<'de> for FalseOnly {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match bool::deserialize(deserializer)? {
            false => Ok(FalseOnly),
            true => Err(de::Error::custom("expected false")),
        }
    }
}

impl JsonSchema for FalseOnly {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "FalseOnly".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"const": false, "type": "boolean"})
    }
}

/// A succeeded job's result: what its operation run directly returns (backtest: BacktestResult, data_update:
/// UpdateResult).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(title = "JobOutput")]
pub enum JobOutput {
    Backtest(Box<BacktestResult>),
    Update(UpdateResult),
    Relocated(Relocated),
    Build(BuildResult),
    Backfill(BackfillResult),
    Extend(ExtendResult),
    Fill(FillResult),
    Refetch(RefetchResult),
    OwnImported(OwnImported),
}

impl<'de> Deserialize<'de> for Param {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(s) => Ok(Param::Str(s)),
            serde_json::Value::Number(n) => Ok(match n.as_i64() {
                Some(i) => Param::Int(i),
                None => Param::Float(n.as_f64().unwrap_or(f64::NAN)),
            }),
            other => Err(de::Error::custom(format!("not an int, float or str: {other}"))),
        }
    }
}

impl<'de> Deserialize<'de> for MetricValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(s) => Date::parse(&s)
                .map(MetricValue::Date)
                .ok_or_else(|| de::Error::custom("not a date")),
            serde_json::Value::Number(n) => Ok(match n.as_i64() {
                Some(i) => MetricValue::Int(i),
                None => MetricValue::Float(n.as_f64().unwrap_or(f64::NAN)),
            }),
            other => Err(de::Error::custom(format!("not a float, int or date: {other}"))),
        }
    }
}

impl<'de> Deserialize<'de> for PoolCheckValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(s) => Ok(PoolCheckValue::Str(s)),
            serde_json::Value::Bool(b) => Ok(PoolCheckValue::Bool(b)),
            serde_json::Value::Number(n) => Ok(PoolCheckValue::Float(
                deserializer_number(n).map_err(de::Error::custom)?,
            )),
            other => Err(de::Error::custom(format!("not a float, bool or str: {other}"))),
        }
    }
}

impl<'de> Deserialize<'de> for JobOutput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = JsonValue::deserialize(deserializer)?.to_json();
        let tries: [fn(&str) -> Option<JobOutput>; 9] = [
            |v| serde_json::from_str(v).ok().map(|r| JobOutput::Backtest(Box::new(r))),
            |v| serde_json::from_str(v).ok().map(JobOutput::Update),
            |v| serde_json::from_str(v).ok().map(JobOutput::Relocated),
            |v| serde_json::from_str(v).ok().map(JobOutput::Build),
            |v| serde_json::from_str(v).ok().map(JobOutput::Backfill),
            |v| serde_json::from_str(v).ok().map(JobOutput::Extend),
            |v| serde_json::from_str(v).ok().map(JobOutput::Fill),
            |v| serde_json::from_str(v).ok().map(JobOutput::Refetch),
            |v| serde_json::from_str(v).ok().map(JobOutput::OwnImported),
        ];
        tries
            .iter()
            .find_map(|t| t(&text))
            .ok_or_else(|| de::Error::custom("not the result of a job"))
    }
}

fn deserializer_number(n: serde_json::Number) -> Result<f64, String> {
    n.as_f64().ok_or_else(|| format!("not a number: {n}"))
}
