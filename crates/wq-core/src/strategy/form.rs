//! Canonical forms of descriptions (wequant/strategy/form.py): plain JSON with defaults left out, and back. Python reads
//! a form by each dataclass's annotations; here each description lists its fields and reads them (Described).

use std::cmp::Ordering;
use std::fmt;

use wq_store::date::{civil_from_days, days_from_civil, iso};
use wq_store::pytext::repr_str;

use crate::expr::{Expr, Value, from_form};
use crate::formula::{CompileError, PERIODS, compile_formula};
use crate::strategy::errors::{Collector, FormError, Key, Position, Raised, SpecError};

/// A formula object's keys (S4.1).
pub const FORMULA: [&str; 3] = ["text", "period", "tree"];

pub(crate) type Read<T> = Result<T, Raised>;

/// A Python int: most fit i64, and a form may give one of any size, kept as its digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Int {
    Small(i64),
    /// Beyond i64: a sign, then digits without a leading zero.
    Big(String),
}

impl Int {
    /// An int from its digits, without a leading zero.
    pub fn of_digits(digits: &str) -> Int {
        digits.parse().map_or_else(|_| Int::Big(digits.to_string()), Int::Small)
    }

    /// float(n).
    pub fn as_f64(&self) -> f64 {
        match self {
            Int::Small(n) => *n as f64,
            Int::Big(digits) => digits.parse().expect("an int's digits"),
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Int::Small(n) => Value::Int(*n),
            Int::Big(digits) => Value::BigInt(digits.clone()),
        }
    }

    /// As a number of stocks, for an int that is at least 0: usize::MAX when it is beyond.
    pub fn count(&self) -> usize {
        match self {
            Int::Small(n) => usize::try_from(*n).unwrap_or(usize::MAX),
            Int::Big(_) => usize::MAX,
        }
    }

    /// 1 / n for an int that is at least 1, rounded once as Python divides ints, also where n has no exact f64.
    pub fn reciprocal(&self) -> f64 {
        match self {
            Int::Small(n) if *n > 1 << 53 => {
                let one = 1u128 << (116 - n.leading_zeros()); // the quotient keeps 53 bits
                let n = u128::from(n.unsigned_abs());
                ((one + n / 2) / n) as f64 / one as f64
            }
            n => 1.0 / n.as_f64(),
        }
    }

    /// self / n for an int that is at least 1, rounded once as Python divides ints.
    pub fn over(&self, n: usize) -> f64 {
        match self {
            Int::Small(k) if *k > 1 << 53 => {
                let quotient = (u128::from(k.unsigned_abs()) << 64) / n as u128; // it keeps 64 bits below the point
                quotient as f64 / (1u128 << 64) as f64
            }
            k => k.as_f64() / n as f64,
        }
    }

    /// Negative, and the digits of the absolute value.
    fn parts(&self) -> (bool, String) {
        match self {
            Int::Small(n) => (*n < 0, n.unsigned_abs().to_string()),
            Int::Big(digits) => (digits.starts_with('-'), digits.trim_start_matches('-').to_string()),
        }
    }
}

impl From<i64> for Int {
    fn from(n: i64) -> Int {
        Int::Small(n)
    }
}

impl PartialEq<i64> for Int {
    fn eq(&self, other: &i64) -> bool {
        *self == Int::Small(*other)
    }
}

impl PartialOrd<i64> for Int {
    fn partial_cmp(&self, other: &i64) -> Option<Ordering> {
        Some(self.cmp(&Int::Small(*other)))
    }
}

impl Ord for Int {
    fn cmp(&self, other: &Int) -> Ordering {
        if let (Int::Small(a), Int::Small(b)) = (self, other) {
            return a.cmp(b);
        }
        let ((negative, a), (other_negative, b)) = (self.parts(), other.parts());
        match (negative, other_negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            _ => {
                let magnitude = a.len().cmp(&b.len()).then_with(|| a.cmp(&b));
                if negative { magnitude.reverse() } else { magnitude }
            }
        }
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Int::Small(n) => write!(f, "{n}"),
            Int::Big(digits) => f.write_str(digits),
        }
    }
}

/// A day: days since 1970-01-01, between 0001-01-01 and 9999-12-31 as Python's date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date(pub i32);

impl Date {
    /// date.isoformat().
    pub fn iso(self) -> String {
        iso(self.0)
    }

    /// date.fromisoformat(text) as CPython 3.12's C version reads it: 7, 8 or 10 bytes, YYYY-MM-DD, YYYYMMDD or an
    /// ISO week (YYYY-Www, YYYY-Www-D, YYYYWww, YYYYWwwD). Like CPython it reads no further than the date it found,
    /// so "20240102xy" is 2024-01-02.
    pub fn from_iso(text: &str) -> Option<Date> {
        let b = text.as_bytes();
        if !matches!(b.len(), 7 | 8 | 10) {
            return None;
        }
        let digits = |at: usize, n: usize| -> Option<i32> {
            let mut value = 0;
            for i in at..at + n {
                let digit = b.get(i)?.wrapping_sub(b'0');
                if digit > 9 {
                    return None;
                }
                value = value * 10 + i32::from(digit);
            }
            Some(value)
        };
        let year = digits(0, 4)?;
        let separated = b.get(4) == Some(&b'-');
        let mut p = if separated { 5 } else { 4 };
        if b.get(p) == Some(&b'W') {
            let week = digits(p + 1, 2)?;
            p += 3;
            let day = if p < b.len() {
                if separated {
                    if b.get(p) != Some(&b'-') {
                        return None;
                    }
                    p += 1;
                }
                digits(p, 1)?
            } else {
                1
            };
            return iso_week_day(year, week, day);
        }
        let month = digits(p, 2)?;
        p += 2;
        if separated {
            if b.get(p) != Some(&b'-') {
                return None;
            }
            p += 1;
        }
        let day = digits(p, 2)?;
        civil(year, month, day)
    }
}

/// The date of year, month, day; None outside 0001-01-01 to 9999-12-31 or for a day the month has not.
fn civil(year: i32, month: i32, day: i32) -> Option<Date> {
    let (Ok(month), Ok(day)) = (u32::try_from(month), u32::try_from(day)) else {
        return None;
    };
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    (civil_from_days(days) == (year, month, day)).then_some(Date(days))
}

/// CPython's iso_to_ymd: Monday of week 1 is the Monday of the week holding January 4; week 53 only in a year that
/// starts on a Thursday, or a leap year that starts on a Wednesday.
fn iso_week_day(year: i32, week: i32, day: i32) -> Option<Date> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    let first = days_from_civil(year, 1, 1);
    let first_weekday = (first + 3).rem_euclid(7); // Monday 0: 1970-01-01 was a Thursday
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    if !(1..53).contains(&week) && !(week == 53 && (first_weekday == 3 || (first_weekday == 2 && leap))) {
        return None;
    }
    if !(1..8).contains(&day) {
        return None;
    }
    let monday = first - first_weekday + if first_weekday > 3 { 7 } else { 0 };
    let days = monday + (week - 1) * 7 + day - 1;
    (1..=9999).contains(&civil_from_days(days).0).then_some(Date(days))
}

/// The formula text an expression was compiled from and its period (S4.1): kept for the user to read again, never
/// part of its key.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub text: String,
    pub period: &'static str,
}

/// An expression of a description, with the formula it was compiled from when it was; equal by key alone.
#[derive(Clone, Debug)]
pub struct Sourced {
    pub expr: Expr,
    pub source: Option<Source>,
}

impl Sourced {
    pub fn plain(expr: Expr) -> Sourced {
        Sourced { expr, source: None }
    }

    /// Its form: the expression's, or a formula object of text, period and tree.
    pub fn form(&self) -> Value {
        let tree = self.expr.form();
        match &self.source {
            None => tree,
            Some(source) => Value::Dict(vec![
                ("text".into(), Value::Str(source.text.clone())),
                ("period".into(), Value::Str(source.period.into())),
                ("tree".into(), tree),
            ]),
        }
    }
}

impl PartialEq for Sourced {
    fn eq(&self, other: &Sourced) -> bool {
        self.expr == other.expr
    }
}

/// A description read from a form field by field (parse_form): its fields in declaration order, how each is read and
/// checked, then the rules across them.
pub(crate) trait Described: Sized {
    const NAME: &'static str;
    /// Each field, and whether a form must give it.
    const FIELDS: &'static [(&'static str, bool)];
    /// The fields read so far.
    type Partial: Default;
    /// Field name read from value: by its annotation, then by its rule.
    fn read(partial: &mut Self::Partial, name: &str, value: &Value) -> Read<()>;
    /// cls(**values): the defaults filled in and the rules across fields checked.
    fn build(partial: Self::Partial) -> Read<Self>;
}

/// A description by Python's rules alone, without the App's own limits: what a record says was run, by whichever
/// program. It is to be shown, not run: the App cannot compute with all that Python takes.
pub(crate) struct AsRun<T>(pub(crate) T);

/// The T a form describes. Unknown keys and field errors in the form's order, then missing keys, are raised at once
/// as SpecErrors, each located in the form; the rules across fields follow, as SpecErrors of those broken.
pub(crate) fn parse_form<T: Described>(form: &Value) -> Read<T> {
    let Value::Dict(pairs) = form else {
        let message = format!("{}: the form is a {}, not an object", T::NAME, type_name(form));
        return Err(SpecError::here("wrong_type", message).into());
    };
    let mut found = Collector::default();
    let mut partial = T::Partial::default();
    for (key, value) in pairs {
        let read = if T::FIELDS.iter().any(|(name, _)| name == key) {
            T::read(&mut partial, key, value)
        } else {
            let message = format!("{} has no field {}", T::NAME, repr_str(key));
            Err(SpecError::here("unknown_key", message).into())
        };
        found.at(&[Key::from(key.as_str())], read)?;
    }
    for &(name, required) in T::FIELDS {
        if required && !pairs.iter().any(|(key, _)| key == name) {
            found.push(SpecError::at(
                "missing_key",
                name,
                format!("{} needs {}", T::NAME, repr_str(name)),
            ));
        }
    }
    found.check()?;
    T::build(partial).map_err(|raised| match raised {
        Raised::One(error) => Raised::Many(error.into()),
        other => other,
    })
}

/// type(value).__name__.
pub(crate) fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Int(_) | Value::BigInt(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::List(_) => "list",
        Value::Dict(_) => "dict",
    }
}

fn not_of_type(value: &Value, hint: &str) -> Raised {
    SpecError::here("wrong_type", format!("{} is not of type {hint}", value.repr())).into()
}

pub(crate) fn read_str(value: &Value) -> Read<String> {
    match value {
        Value::Str(s) => Ok(s.clone()),
        _ => Err(not_of_type(value, "str")),
    }
}

pub(crate) fn read_bool(value: &Value) -> Read<bool> {
    match value {
        Value::Bool(b) => Ok(*b),
        _ => Err(not_of_type(value, "bool")),
    }
}

pub(crate) fn read_int(value: &Value) -> Read<Int> {
    match value {
        Value::Int(n) => Ok(Int::Small(*n)),
        Value::BigInt(digits) => Ok(Int::Big(digits.clone())),
        _ => Err(not_of_type(value, "int")),
    }
}

/// An int or a float as a float, rounded as float(int) rounds; out_of_range for an int too large for one.
pub(crate) fn read_float(value: &Value) -> Read<f64> {
    match value {
        Value::Float(x) => Ok(*x),
        #[allow(clippy::cast_precision_loss)] // float(int) rounds to the nearest, as `as` does
        Value::Int(n) => Ok(*n as f64),
        Value::BigInt(digits) => match digits.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(x),
            _ => Err(SpecError::here("out_of_range", format!("{digits} is too large for a float")).into()),
        },
        _ => Err(not_of_type(value, "float")),
    }
}

pub(crate) fn read_date(value: &Value) -> Read<Date> {
    match value {
        Value::Str(s) => Date::from_iso(s),
        _ => None,
    }
    .ok_or_else(|| SpecError::here("wrong_type", format!("{} is not an ISO date", value.repr())).into())
}

/// None, or the value read.
pub(crate) fn read_option<T>(value: &Value, read: impl FnOnce(&Value) -> Read<T>) -> Read<Option<T>> {
    match value {
        Value::Null => Ok(None),
        _ => read(value).map(Some),
    }
}

/// A list read item by item; every item's errors raised at once.
pub(crate) fn read_list<T>(value: &Value, mut read: impl FnMut(&Value) -> Read<T>) -> Read<Vec<T>> {
    let Value::List(items) = value else {
        return Err(SpecError::here("wrong_type", format!("{} is not a list", value.repr())).into());
    };
    let mut found = Collector::default();
    let mut done = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if let Some(read) = found.at(&[Key::Index(i)], read(item))? {
            done.push(read);
        }
    }
    found.check()?;
    Ok(done)
}

/// The expression of a form, or of a formula object compiled from its text; an ExprError becomes a SpecError with the
/// same code and path.
pub(crate) fn read_expr(value: &Value) -> Read<Sourced> {
    read_expr_as(value, None)
}

/// The same, a formula's text compiled for a role.
pub(crate) fn read_expr_as(value: &Value, role: Option<&str>) -> Read<Sourced> {
    if let Value::Dict(pairs) = value {
        return formula(pairs, role);
    }
    match from_form(value) {
        Ok(expr) => Ok(Sourced::plain(expr)),
        Err(error) => Err(SpecError {
            path: error.path,
            ..SpecError::here(error.code, error.message)
        }
        .into()),
    }
}

/// A formula object's expression: its text compiled on its period (a tree given with it is ignored: the text is the
/// source), remembering the text; a FormulaError becomes a SpecError located in the text. Of several unknown keys
/// Python names the first its set gives, an order that changes with the hash seed; this names the first in the form.
fn formula(pairs: &[(String, Value)], role: Option<&str>) -> Read<Sourced> {
    if let Some((key, _)) = pairs.iter().find(|(key, _)| !FORMULA.contains(&key.as_str())) {
        let message = format!(
            "a formula has no field {}; it has {}",
            repr_str(key),
            FORMULA.join(", ")
        );
        return Err(SpecError::new("unknown_key", vec![Key::from(key.as_str())], message).into());
    }
    let get = |name: &str| pairs.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value);
    let text = match get("text") {
        Some(Value::Str(text)) => text,
        other => {
            let message = format!("{} is not a formula's text", other.unwrap_or(&Value::Null).repr());
            return Err(SpecError::at("wrong_type", "text", message).into());
        }
    };
    let period = match get("period") {
        None => "day",
        Some(given) => choose(PERIODS, given).ok_or_else(|| {
            let message = format!("{} is not one of {}", given.repr(), repr_tuple(PERIODS));
            SpecError::at("not_a_choice", "period", message)
        })?,
    };
    match compile_formula(text, period, role) {
        Ok(compiled) => Ok(Sourced {
            expr: compiled.expr,
            source: Some(Source {
                text: text.clone(),
                period,
            }),
        }),
        Err(CompileError::Formula(error)) => Err(SpecError {
            position: error.span.map(|span| {
                Box::new(Position {
                    span,
                    token: error.token,
                })
            }),
            ..SpecError::here(error.code, error.message)
        }
        .into()),
        Err(CompileError::Expr(error)) => Err(Raised::Other(FormError::Expr(error))),
    }
}

/// The choice value is, as the &'static str of choices.
pub(crate) fn choose(choices: &[&'static str], value: &Value) -> Option<&'static str> {
    match value {
        Value::Str(s) => choices.iter().copied().find(|choice| choice == s),
        _ => None,
    }
}

/// repr of a tuple of strs: ('a', 'b').
pub(crate) fn repr_tuple(items: &[&str]) -> String {
    let items: Vec<String> = items.iter().map(|s| repr_str(s)).collect();
    if items.len() == 1 {
        format!("({},)", items[0])
    } else {
        format!("({})", items.join(", "))
    }
}

/// form with each formula object replaced by its tree: what a strategy's hash and a run's id are made of, so that a
/// comment, a blank or a variable's name never changes them (S4.1).
pub fn identity(form: &Value) -> Value {
    match form {
        Value::Dict(pairs)
            if pairs.iter().any(|(key, _)| key == "text")
                && pairs.iter().all(|(key, _)| FORMULA.contains(&key.as_str())) =>
        {
            let tree = pairs.iter().rev().find(|(key, _)| key == "tree");
            tree.map_or(Value::Null, |(_, value)| value.clone())
        }
        Value::Dict(pairs) => Value::Dict(
            pairs
                .iter()
                .map(|(key, value)| (key.clone(), identity(value)))
                .collect(),
        ),
        Value::List(items) => Value::List(items.iter().map(identity).collect()),
        other => other.clone(),
    }
}

/// A form being written: fields in declaration order, those equal to their defaults left out.
#[derive(Default)]
pub(crate) struct Fields(Vec<(String, Value)>);

impl Fields {
    pub(crate) fn put(mut self, name: &str, value: Value) -> Fields {
        self.0.push((name.to_string(), value));
        self
    }

    /// The field unless it holds its default.
    pub(crate) fn unless(self, default: bool, name: &str, value: impl FnOnce() -> Value) -> Fields {
        if default { self } else { self.put(name, value()) }
    }

    pub(crate) fn done(self) -> Value {
        Value::Dict(self.0)
    }
}

/// A float as a form writes it: x + 0.0, so -0.0 is 0.0.
pub(crate) fn float(x: f64) -> Value {
    Value::Float(x + 0.0)
}

pub(crate) fn option(value: Option<Value>) -> Value {
    value.unwrap_or(Value::Null)
}

pub(crate) fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python's 5258986265376043509 / 3: a dividend no float holds is not rounded before it is divided.
    #[test]
    fn a_large_int_is_divided_with_one_rounding() {
        assert_eq!(Int::Small(5_258_986_265_376_043_509).over(3), 1.7529954217920146e18);
    }
}
