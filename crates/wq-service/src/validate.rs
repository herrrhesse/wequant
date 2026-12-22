//! A request checked as pydantic checks it (details.validated): each operation's request model read from the JSON the
//! body holds, with pydantic's errors as ErrorDetails, in pydantic's order, with its English messages and the Chinese
//! hints; what passes comes out as the JSON of the request, coerced as pydantic coerces it (lax: "3" is 3).
//!
//! The rules come from the models' schemas (schema::defs): JSON Schema says the types and bounds, and the "x-" keys
//! what it does not: a strict model (specs.Spec: no "3" for 3), a model validator ("x-after"), the checks of a code, a
//! list without repeats, an ISO date and the two wrapped unions (ExprForm, Filter).
//!
//! The parts of pydantic-core this follows: lax and strict int, float, bool, str, date (speedate, the parser pydantic
//! uses, at its version), literal, list, dict, model and nullable validators, the error types and messages, and their
//! order: a model's fields in declaration order, then its unknown keys in the input's order, its validator only when
//! every field passed.
//!
//! What the core adds for an inline strategy that pydantic refuses (Strategy.from_form's details, such as
//! needs_condition) is added by the caller, lib.rs's refused.

use speedate::{Date as SpeedDate, DateTime, DateTimeConfig, MicrosecondsPrecisionOverflowBehavior, TimeConfig};

use crate::json::{JsonValue, Object};
use crate::models::ErrorDetail;
use crate::pyfmt::{repr_float, repr_str};
use crate::pyjson::PyValue;
use crate::types::{Date, Loc};

/// The request of the model named, or its errors and whether they are all of them (details.validated: complete when
/// no error has a location, i.e. when only a model validator failed).
pub fn validated(model: &str, request: &PyValue) -> Result<JsonValue, (Vec<ErrorDetail>, bool)> {
    check(model, request).map_err(|errors| {
        let complete = errors.iter().all(|e| e.loc.is_empty() || e.kind == EXPRESSION);
        let details = errors.into_iter().filter(|e| e.kind != EXPRESSION);
        (
            details.map(|e| ErrorDetail::new(e.code, e.message, e.loc)).collect(),
            complete,
        )
    })
}

/// The value of the model named, or pydantic's errors.
pub fn check<'a>(model: &str, input: &'a PyValue) -> Result<JsonValue, Vec<LineError<'a>>> {
    let mut validator = Validator {
        defs: crate::schema::defs(),
        errors: Vec::new(),
        guard: Guard::default(),
    };
    let found = validator.model(model, input, &mut Vec::new());
    if !validator.errors.is_empty() {
        return Err(validator.errors);
    }
    Ok(found.expect("a model without errors has a value"))
}

/// The kind of an error that is none of pydantic's: an expression holds an int beyond any float, which a JsonValue does
/// not. No detail is made of it; the core refuses the strategy, read from the request itself, in its own words
/// (lib.rs's refused).
pub const EXPRESSION: &str = "expression";

/// One pydantic error: its type, the ErrorDetail code that maps to (details.PYDANTIC, OWN), the message, the location
/// and the value refused (for a missing key, the object without it).
#[derive(Debug)]
pub struct LineError<'a> {
    pub kind: &'static str,
    pub code: &'static str,
    pub message: String,
    pub loc: Vec<Loc>,
    pub input: &'a PyValue,
}

/// pydantic error types and the ErrorDetail codes they become (details.PYDANTIC); every other type is wrong_type.
fn code_of(kind: &str) -> &'static str {
    match kind {
        "extra_forbidden" => "unknown_key",
        "missing" => "missing_key",
        "literal_error" | "enum" => "not_a_choice",
        "greater_than" | "greater_than_equal" | "less_than" | "less_than_equal" | "too_short" | "too_long"
        | "finite_number" => "out_of_range",
        // details.OWN: raised as PydanticCustomError with these types
        "requires" => "requires",
        "duplicate_value" => "duplicate_value",
        "not_a_form" => "not_a_form",
        "bad_constant" => "bad_constant", // the App's own (app_only::DIFFERENT_ANSWERS)
        "out_of_range" => "out_of_range",
        _ => "wrong_type",
    }
}

type Check<T> = Result<T, (&'static str, String)>;

fn fail<T>(kind: &'static str, message: impl Into<String>) -> Check<T> {
    Err((kind, message.into()))
}

/// pydantic-core's recursion guard over JsonValue, as each platform's build of it runs: a depth counter (a u8) and
/// the objects in validation. A refusal undoes neither, so both carry on to the rest of the request: on Windows the
/// counter stays one level higher, and everywhere a refused object CPython shares between equal values (Shared) is
/// refused again wherever it recurs, as a cycle. pydantic-core's RECURSION_GUARD_LIMIT is itself platform-specific
/// (255, but 99 on Windows), so the App answers on each as the Python version there does.
#[derive(Default)]
struct Guard {
    depth: u8,
    refused: Vec<Shared>,
}

/// An object json.loads gives every equal value: None, True, False, an int from -5 to 256, a str of at most one
/// char below U+0100 (CPython's cached ones). Any other value is an object of its own, which cannot recur.
#[derive(PartialEq)]
enum Shared {
    None,
    Bool(bool),
    Int(i64),
    Str(Option<char>),
}

impl Shared {
    fn of(value: &PyValue) -> Option<Shared> {
        match value {
            PyValue::Null => Some(Shared::None),
            PyValue::Bool(b) => Some(Shared::Bool(*b)),
            PyValue::Int(i) if (-5..=256).contains(i) => Some(Shared::Int(*i)),
            PyValue::Str(s) => match s.chars().collect::<Vec<_>>()[..] {
                [] => Some(Shared::Str(None)),
                [c] if u32::from(c) < 0x100 => Some(Shared::Str(Some(c))),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Guard {
    /// RecursionGuard::new: the error type of a value refused, else Ok (and leave() once it is validated).
    fn enter(&mut self, value: &PyValue) -> Result<(), (&'static str, &'static str)> {
        let shared = Shared::of(value);
        if shared.as_ref().is_some_and(|s| self.refused.contains(s)) {
            return Err(("recursion_loop", "Recursion error - cyclic reference detected"));
        }
        if self.incr_depth() {
            self.refused.extend(shared);
            return Err((
                "recursion_depth_exceeded",
                "Recursion error - maximum validation depth exceeded",
            ));
        }
        Ok(())
    }

    /// incr_depth as this platform's build has it: true when the limit is hit.
    fn incr_depth(&mut self) -> bool {
        if cfg!(windows) {
            self.depth = self.depth.saturating_add(1);
            self.depth > 99
        } else {
            match self.depth.checked_add(1) {
                Some(depth) => {
                    self.depth = depth;
                    false
                }
                None => true,
            }
        }
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
}

struct Validator<'a> {
    defs: &'static Object,
    errors: Vec<LineError<'a>>,
    guard: Guard,
}

impl<'a> Validator<'a> {
    fn error(&mut self, kind: &'static str, message: String, loc: &[Loc], input: &'a PyValue) {
        self.errors.push(LineError {
            kind,
            code: code_of(kind),
            message,
            loc: loc.to_vec(),
            input,
        });
    }

    /// pydantic's JsonValue: any JSON, each value through the recursion guard (Guard), the loc naming each list
    /// ("list", index) and dict ("dict", key) on the way.
    fn free(&mut self, input: &'a PyValue, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        if let Err((kind, message)) = self.guard.enter(input) {
            self.error(kind, message.to_string(), loc, input);
            return None;
        }
        let found = self.free_within(input, loc);
        self.guard.leave();
        found
    }

    fn free_within(&mut self, input: &'a PyValue, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        let mut step = |tag: &str, at: Loc, item: &'a PyValue, this: &mut Self| {
            loc.extend([Loc::from(tag), at]);
            let found = this.free(item, loc);
            loc.truncate(loc.len() - 2);
            found
        };
        match input {
            PyValue::List(items) => {
                let found: Vec<_> = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| step("list", i.into(), item, self))
                    .collect();
                found.into_iter().collect::<Option<_>>().map(JsonValue::Array)
            }
            PyValue::Dict(pairs) => {
                let found: Vec<_> = pairs
                    .iter()
                    .map(|(key, item)| Some((key.clone(), step("dict", key.as_str().into(), item, self)?)))
                    .collect();
                found.into_iter().collect::<Option<_>>().map(JsonValue::Object)
            }
            // a formula's tree may hold one: it is not read
            PyValue::BigInt(digits) if beyond_floats(input) && !loc.contains(&"tree".into()) => {
                let message = format!("a constant must be a finite number, not {digits}");
                self.error("bad_constant", message, loc, input);
                None
            }
            other => Some(to_json(other)),
        }
    }

    /// A model (its def's name): a dict with its fields, no others, then its validator.
    fn model(&mut self, name: &str, input: &'a PyValue, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        let def = &self.defs[name];
        let title = def.get("title").and_then(JsonValue::as_str).unwrap_or(name);
        let PyValue::Dict(pairs) = input else {
            let message = format!("Input should be a valid dictionary or instance of {title}");
            self.error("model_type", message, loc, input);
            return None;
        };
        let strict = def.get("x-strict").is_some();
        let empty = Object::new();
        let properties = def.get("properties").and_then(JsonValue::as_object).unwrap_or(&empty);
        let required: Vec<&str> = def
            .get("required")
            .and_then(JsonValue::as_array)
            .map(|r| r.iter().filter_map(JsonValue::as_str).collect())
            .unwrap_or_default();
        let before = self.errors.len();
        let mut out = Object::new();
        for (field, schema) in properties {
            loc.push(Loc::from(field.as_str()));
            match input.get(field) {
                Some(value) => {
                    if let Some(v) = self.value(schema, value, strict, loc) {
                        out.insert(field.clone(), v);
                    }
                }
                None if required.contains(&field.as_str()) => {
                    self.error("missing", "Field required".into(), loc, input)
                }
                None => {}
            }
            loc.pop();
        }
        for (key, _) in pairs {
            if !properties.contains_key(key) {
                loc.push(Loc::from(key.as_str()));
                self.error("extra_forbidden", "Extra inputs are not permitted".into(), loc, input);
                loc.pop();
            }
        }
        if self.errors.len() > before {
            return None;
        }
        if let Some(after) = def.get("x-after").and_then(JsonValue::as_str)
            && let Err((kind, message)) = model_validator(after, &out)
        {
            self.error(kind, message, loc, input);
            return None;
        }
        Some(JsonValue::Object(out))
    }

    /// A value of schema at loc; None when it fails (its errors recorded).
    fn value(&mut self, schema: &JsonValue, input: &'a PyValue, strict: bool, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        let check = schema.get("x-check").and_then(JsonValue::as_str);
        if let Some(reference) = schema.get("$ref").and_then(JsonValue::as_str) {
            let name = reference.trim_start_matches("#/$defs/");
            return if name == "JsonValue" {
                self.free(input, loc)
            } else {
                self.model(name, input, loc)
            };
        }
        if let Some(branches) = schema.get("anyOf").and_then(JsonValue::as_array) {
            let nullable = branches.iter().any(|b| b.get("type") == Some(&"null".into()));
            match check {
                Some("expr_form") => return self.expr_form(input, nullable, loc),
                Some("filter") => return self.filter(input, loc),
                _ => {}
            }
            if matches!(input, PyValue::Null) && nullable {
                return Some(JsonValue::Null);
            }
            let others: Vec<&JsonValue> = branches
                .iter()
                .filter(|b| b.get("type") != Some(&"null".into()))
                .collect();
            assert_eq!(
                others.len(),
                1,
                "a request's union is a nullable, an ExprForm or a Filter"
            );
            return self.checked(others[0], check, input, strict, loc);
        }
        self.checked(schema, check, input, strict, loc)
    }

    /// A value of a schema of one type, then the check the field adds.
    fn checked(
        &mut self,
        schema: &JsonValue,
        check: Option<&str>,
        input: &'a PyValue,
        strict: bool,
        loc: &mut Vec<Loc>,
    ) -> Option<JsonValue> {
        if check == Some("iso_date") {
            // specs._iso_date: a "YYYY-MM-DD" string is a date (else wrong_type); anything else goes on as it is
            if let PyValue::Str(s) = input
                && s.chars().count() == 10
            {
                return match from_isoformat(s) {
                    Some(date) => Some(JsonValue::String(date.to_string())),
                    None => {
                        self.error("wrong_type", format!("{s} is not a date YYYY-MM-DD"), loc, input);
                        None
                    }
                };
            }
        }
        let found = self.typed(schema, input, strict, loc)?;
        let checked = match (check, &found) {
            (Some("code"), JsonValue::String(s)) => code(s),
            (Some("distinct"), JsonValue::Array(items)) => distinct(items),
            _ => Ok(()),
        };
        match checked {
            Ok(()) => Some(found),
            Err((kind, message)) => {
                self.error(kind, message, loc, input);
                None
            }
        }
    }

    fn typed(&mut self, schema: &JsonValue, input: &'a PyValue, strict: bool, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        if schema.get("$ref").is_some() || schema.get("anyOf").is_some() {
            return self.value(schema, input, strict, loc);
        }
        let choices = match (schema.get("enum"), schema.get("const")) {
            (Some(JsonValue::Array(values)), _) => Some(values.clone()),
            (_, Some(value)) => Some(vec![value.clone()]),
            _ => None,
        };
        let found = if let Some(choices) = choices {
            literal(&choices, input)
        } else {
            match schema.get("type").and_then(JsonValue::as_str) {
                Some("string") if schema.get("format") == Some(&"date".into()) => date(input, strict),
                Some("string") => string(schema, input),
                Some("integer") => integer(input, strict)
                    .and_then(|n| bounded(schema, &n).map(|_| n))
                    .and_then(in_64_bits),
                Some("number") => number(input, strict).and_then(|n| bounded(schema, &n).map(|_| n.json())),
                Some("boolean") => boolean(input, strict),
                Some("array") => return self.list(schema, input, strict, loc),
                Some("object") => return self.dict(schema, input, strict, loc),
                None if schema.as_object().is_some_and(|o| o.keys().all(|k| k == "description")) => Ok(to_json(input)),
                other => unreachable!("a request field of type {other:?}"),
            }
        };
        match found {
            Ok(value) => Some(value),
            Err((kind, message)) => {
                self.error(kind, message, loc, input);
                None
            }
        }
    }

    /// A list: its items at their indexes; too long as soon as it is, too short once every item passed.
    fn list(&mut self, schema: &JsonValue, input: &'a PyValue, strict: bool, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        let PyValue::List(items) = input else {
            self.error("list_type", "Input should be a valid list".into(), loc, input);
            return None;
        };
        let max = schema.get("maxItems").and_then(as_usize);
        let item_schema = schema.get("items").cloned().unwrap_or(JsonValue::Object(Object::new()));
        let before = self.errors.len();
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if let Some(max) = max
                && i >= max
            {
                self.errors.truncate(before);
                let message = format!(
                    "List should have at most {max} item{} after validation, not {}",
                    plural(max),
                    items.len()
                );
                self.error("too_long", message, loc, input);
                return None;
            }
            loc.push(Loc::from(i));
            if let Some(v) = self.value(&item_schema, item, strict, loc) {
                out.push(v);
            }
            loc.pop();
        }
        if self.errors.len() > before {
            return None;
        }
        if let Some(min) = schema.get("minItems").and_then(as_usize)
            && out.len() < min
        {
            let message = format!(
                "List should have at least {min} item{} after validation, not {}",
                plural(min),
                out.len()
            );
            self.error("too_short", message, loc, input);
            return None;
        }
        Some(JsonValue::Array(out))
    }

    /// A dict of str to a schema's values, each at its key.
    fn dict(&mut self, schema: &JsonValue, input: &'a PyValue, strict: bool, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        let PyValue::Dict(pairs) = input else {
            self.error("dict_type", "Input should be a valid dictionary".into(), loc, input);
            return None;
        };
        let values = schema
            .get("additionalProperties")
            .cloned()
            .unwrap_or(JsonValue::Object(Object::new()));
        let before = self.errors.len();
        let mut out = Object::new();
        for (key, value) in pairs {
            loc.push(Loc::from(key.as_str()));
            if let Some(v) = self.value(&values, value, strict, loc) {
                out.insert(key.clone(), v);
            }
            loc.pop();
        }
        (self.errors.len() == before).then_some(JsonValue::Object(out))
    }

    /// specs._expr_form: a dict is a FormulaSpec, a str or a list is itself; anything else is one not_a_form.
    fn expr_form(&mut self, input: &'a PyValue, nullable: bool, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        match input {
            PyValue::Null if nullable => Some(JsonValue::Null),
            PyValue::Dict(_) => self.model("FormulaSpec", input, loc),
            PyValue::Str(s) => Some(JsonValue::String(s.clone())),
            PyValue::List(_) if beyond_floats(input) => {
                self.error(EXPRESSION, String::new(), loc, input);
                None
            }
            PyValue::List(_) => Some(to_json(input)),
            _ => {
                let message = "an expression is a field name, [operator, arguments...] or a formula {text, period}";
                self.error("not_a_form", message.into(), loc, input);
                None
            }
        }
    }

    /// specs._filter: a dict with conditions is a GroupSpec, another dict a ConditionSpec.
    fn filter(&mut self, input: &'a PyValue, loc: &mut Vec<Loc>) -> Option<JsonValue> {
        match input {
            PyValue::Dict(_) if input.get("conditions").is_some() => self.model("GroupSpec", input, loc),
            PyValue::Dict(_) => self.model("ConditionSpec", input, loc),
            _ => {
                let message = "a filter is an object: a condition, or a group with conditions";
                self.error("wrong_type", message.into(), loc, input);
                None
            }
        }
    }
}

/// Whether value holds an int beyond any float.
fn beyond_floats(value: &PyValue) -> bool {
    match value {
        PyValue::BigInt(digits) => digits.parse().is_ok_and(f64::is_infinite),
        PyValue::List(items) => items.iter().any(beyond_floats),
        PyValue::Dict(pairs) => pairs.iter().any(|(_, value)| beyond_floats(value)),
        _ => false,
    }
}

/// The model validators ("x-after"), on a model whose fields all passed; absent fields are None.
fn model_validator(name: &str, model: &Object) -> Check<()> {
    let given = |field: &str| model.get(field).is_some_and(|v| !v.is_null());
    match name {
        "start_not_after_end" => match (model.get("start"), model.get("end")) {
            (Some(JsonValue::String(start)), Some(JsonValue::String(end))) if start > end => {
                fail("out_of_range", format!("start {start} is after end {end}"))
            }
            _ => Ok(()),
        },
        "strategy_or_saved" if given("strategy") == given("saved") => {
            fail("requires", "give exactly one of strategy and saved")
        }
        "strategy_or_code" if given("strategy") == given("code") => {
            fail("requires", "give exactly one of strategy and code")
        }
        "strategy_saved_or_run" if ["strategy", "saved", "run"].iter().filter(|f| given(f)).count() != 1 => {
            fail("requires", "give exactly one of strategy, saved and run")
        }
        "scope_some" => {
            let all = model.get("all") == Some(&JsonValue::Bool(true));
            let some = |field: &str| {
                model
                    .get(field)
                    .and_then(JsonValue::as_array)
                    .is_some_and(|a| !a.is_empty())
            };
            if all && (some("indexes") || some("stocks")) {
                fail("requires", "a scope of every stock names no index and no stock")
            } else if !(all || some("indexes") || some("stocks")) {
                fail("requires", "a scope needs every stock, an index or a stock")
            } else {
                Ok(())
            }
        }
        "strategy_or_saved" | "strategy_or_code" | "strategy_saved_or_run" => Ok(()),
        other => unreachable!("no model validator {other}"),
    }
}

/// base._code: a wequant code such as 600000.SH (codes.split).
fn code(s: &str) -> Check<()> {
    let b = s.as_bytes();
    let ok = b.len() == 9
        && b[..6].iter().all(u8::is_ascii_digit)
        && b[6] == b'.'
        && matches!(&b[7..], b"SH" | b"SZ" | b"BJ");
    if ok {
        Ok(())
    } else {
        fail("wrong_type", format!("not a wequant code: {}", repr_str(s)))
    }
}

/// base._distinct: a list without repeats.
fn distinct(items: &[JsonValue]) -> Check<()> {
    let mut seen: Vec<&JsonValue> = Vec::new();
    let mut repeats = false;
    for item in items {
        repeats |= seen.contains(&item);
        seen.push(item);
    }
    if !repeats {
        return Ok(());
    }
    let shown: Vec<String> = items.iter().map(repr).collect();
    fail("duplicate_value", format!("values repeat: [{}]", shown.join(", ")))
}

/// Python's repr of a JSON value as json.loads gives it.
fn repr(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "None".into(),
        JsonValue::Bool(true) => "True".into(),
        JsonValue::Bool(false) => "False".into(),
        JsonValue::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => repr_float(f),
            _ => n.to_string(),
        },
        JsonValue::String(s) => repr_str(s),
        JsonValue::Array(items) => format!("[{}]", items.iter().map(repr).collect::<Vec<_>>().join(", ")),
        JsonValue::Object(o) => {
            let pairs: Vec<String> = o.iter().map(|(k, v)| format!("{}: {}", repr_str(k), repr(v))).collect();
            format!("{{{}}}", pairs.join(", "))
        }
    }
}

/// A literal: equal to one of the values (literal_error lists them as Python reprs: 'a', 'b' or 'c').
fn literal(choices: &[JsonValue], input: &PyValue) -> Check<JsonValue> {
    let same = |c: &JsonValue| match (c, input) {
        (JsonValue::String(a), PyValue::Str(b)) => a == b,
        (JsonValue::Number(a), PyValue::Int(b)) => a.as_i64() == Some(*b),
        (JsonValue::Bool(a), PyValue::Bool(b)) => a == b,
        _ => false,
    };
    if choices.iter().any(same) {
        return Ok(to_json(input)); // a scalar: a list or a dict is never a choice, however deep
    }
    let shown: Vec<String> = choices.iter().map(repr).collect();
    let expected = match shown.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => shown.join(""),
    };
    fail("literal_error", format!("Input should be {expected}"))
}

fn string(schema: &JsonValue, input: &PyValue) -> Check<JsonValue> {
    let PyValue::Str(s) = input else {
        return fail("string_type", "Input should be a valid string");
    };
    let len = s.chars().count();
    if let Some(min) = schema.get("minLength").and_then(as_usize)
        && len < min
    {
        return fail(
            "string_too_short",
            format!("String should have at least {min} character{}", plural(min)),
        );
    }
    if let Some(max) = schema.get("maxLength").and_then(as_usize)
        && len > max
    {
        return fail(
            "string_too_long",
            format!("String should have at most {max} character{}", plural(max)),
        );
    }
    if let Some(pattern) = schema.get("pattern").and_then(JsonValue::as_str) {
        let regex = regex::Regex::new(pattern).expect("a model's pattern compiles");
        if !regex.is_match(s) {
            return fail(
                "string_pattern_mismatch",
                format!("String should match pattern '{pattern}'"),
            );
        }
    }
    Ok(JsonValue::String(s.clone()))
}

/// A number as pydantic holds it: an int (of any size, kept as its digits when beyond i64) or a float.
#[derive(Clone, Debug)]
enum Num {
    Int(i64),
    Big(String),
    Float(f64),
}

impl Num {
    fn as_f64(&self) -> f64 {
        match self {
            Num::Int(i) => *i as f64,
            Num::Big(digits) => digits.parse().unwrap_or(f64::NAN),
            Num::Float(f) => *f,
        }
    }

    fn json(&self) -> JsonValue {
        match self {
            Num::Int(i) => JsonValue::from(*i),
            // beyond i64: as a float, in free JSON only (in_64_bits refuses it elsewhere)
            Num::Big(_) | Num::Float(_) => {
                serde_json::Number::from_f64(self.as_f64()).map_or(JsonValue::Null, JsonValue::Number)
            }
        }
    }
}

const INT_TYPE: &str = "Input should be a valid integer";
const INT_PARSING: &str = "Input should be a valid integer, unable to parse string as an integer";
const INT_SIZE: &str = "Unable to parse input string as an integer, exceeded maximum size";

/// int: strict takes an int only; lax also a bool, a float without a fraction and a string of an int.
fn integer(input: &PyValue, strict: bool) -> Check<Num> {
    match input {
        PyValue::Int(i) => Ok(Num::Int(*i)),
        PyValue::BigInt(digits) => Ok(Num::Big(digits.clone())),
        _ if strict => fail("int_type", INT_TYPE),
        PyValue::Bool(b) => Ok(Num::Int(i64::from(*b))),
        PyValue::Float(f) if !f.is_finite() => fail("finite_number", "Input should be a finite number"),
        PyValue::Float(f) if f.fract() != 0.0 => fail(
            "int_from_float",
            "Input should be a valid integer, got a number with a fractional part",
        ),
        PyValue::Float(f) if f.abs() >= 2f64.powi(63) && *f != -(2f64.powi(63)) => fail("int_parsing_size", INT_SIZE),
        PyValue::Float(f) => Ok(Num::Int(*f as i64)),
        PyValue::Str(s) => int_of_str(s),
        _ => fail("int_type", INT_TYPE),
    }
}

/// pydantic-core str_as_int: trimmed, as Python's int() reads it (a sign, digits, single underscores between them),
/// or with a fraction of zeros only.
fn int_of_str(s: &str) -> Check<Num> {
    let s = s.trim();
    if s.len() > 4300 {
        return fail("int_parsing_size", INT_SIZE);
    }
    let whole = match s.find('.') {
        Some(at) if s[at + 1..].chars().all(|c| c == '0') => &s[..at],
        Some(_) => return fail("int_parsing", INT_PARSING),
        None => s,
    };
    let (negative, digits) = match whole.as_bytes().first() {
        Some(b'-') => (true, &whole[1..]),
        Some(b'+') => (false, &whole[1..]),
        _ => (false, whole),
    };
    let Some(digits) = python_digits(digits) else {
        return fail("int_parsing", INT_PARSING);
    };
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let text = if negative && digits != "0" {
        format!("-{digits}")
    } else {
        digits.to_string()
    };
    Ok(text.parse::<i64>().map_or(Num::Big(text), Num::Int))
}

/// ASCII digits with single underscores between them, without the underscores; None otherwise.
fn python_digits(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.is_empty() || !b[0].is_ascii_digit() || !b[b.len() - 1].is_ascii_digit() {
        return None;
    }
    let mut out = String::new();
    for (i, c) in b.iter().enumerate() {
        match c {
            b'0'..=b'9' => out.push(char::from(*c)),
            b'_' if b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit() => {}
            _ => return None,
        }
    }
    Some(out)
}

const FLOAT_TYPE: &str = "Input should be a valid number";

/// A str as pydantic's lax float reads it, or its error type and message.
pub(crate) fn lax_float(s: &str) -> Result<f64, (&'static str, String)> {
    match number(&PyValue::Str(s.to_string()), false) {
        Ok(n) => Ok(n.as_f64()),
        Err(error) => Err(error),
    }
}

/// float: strict takes an int or a float; lax also a bool and a string of a number. Never NaN or an infinity
/// (Model's allow_inf_nan=False).
fn number(input: &PyValue, strict: bool) -> Check<Num> {
    let found = match input {
        PyValue::Int(i) => *i as f64,
        PyValue::BigInt(digits) => digits.parse().unwrap_or(f64::INFINITY),
        PyValue::Float(f) => *f,
        _ if strict => return fail("float_type", FLOAT_TYPE),
        PyValue::Bool(b) => f64::from(u8::from(*b)),
        PyValue::Str(s) => match s.trim().parse::<f64>() {
            Ok(f) => f,
            Err(_) => match without_underscores(s).and_then(|t| t.parse::<f64>().ok()) {
                Some(f) => f,
                None => {
                    return fail(
                        "float_parsing",
                        "Input should be a valid number, unable to parse string as a number",
                    );
                }
            },
        },
        _ => return fail("float_type", FLOAT_TYPE),
    };
    if !found.is_finite() {
        return fail("finite_number", "Input should be a finite number");
    }
    Ok(Num::Float(found))
}

/// pydantic-core strip_underscores: underscores only between digits, removed.
fn without_underscores(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if !s.contains('_') {
        return None;
    }
    for (i, c) in b.iter().enumerate() {
        if *c == b'_' && !(i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit()) {
            return None;
        }
    }
    Some(s.replace('_', ""))
}

/// The bounds of a number, checked in pydantic-core's order (le, lt, ge, gt), the first broken one reported.
fn bounded(schema: &JsonValue, n: &Num) -> Check<()> {
    let x = n.as_f64();
    let bound = |key: &str| {
        schema.get(key).and_then(|b| match b {
            JsonValue::Number(n) => Some((n.as_f64().unwrap_or(f64::NAN), shown(n))),
            _ => None,
        })
    };
    if let Some((le, text)) = bound("maximum")
        && x > le
    {
        return fail(
            "less_than_equal",
            format!("Input should be less than or equal to {text}"),
        );
    }
    if let Some((lt, text)) = bound("exclusiveMaximum")
        && x >= lt
    {
        return fail("less_than", format!("Input should be less than {text}"));
    }
    if let Some((ge, text)) = bound("minimum")
        && x < ge
    {
        return fail(
            "greater_than_equal",
            format!("Input should be greater than or equal to {text}"),
        );
    }
    if let Some((gt, text)) = bound("exclusiveMinimum")
        && x <= gt
    {
        return fail("greater_than", format!("Input should be greater than {text}"));
    }
    Ok(())
}

/// An integer Python's own bounds take, refused when it does not fit i64: every request holds its integers in one
/// (app_only::DIFFERENT_ANSWERS, out_of_range).
fn in_64_bits(n: Num) -> Check<JsonValue> {
    match n {
        Num::Big(digits) if digits.starts_with('-') => fail(
            "greater_than_equal",
            format!("Input should be greater than or equal to {}", i64::MIN),
        ),
        Num::Big(_) => fail(
            "less_than_equal",
            format!("Input should be less than or equal to {}", i64::MAX),
        ),
        _ => Ok(n.json()),
    }
}

/// A bound as Python prints it: an int as its digits, a float as repr.
fn shown(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() => repr_float(f),
        _ => n.to_string(),
    }
}

const BOOL_PARSING: &str = "Input should be a valid boolean, unable to interpret input";

/// bool: strict takes a bool only; lax also 0 and 1 and the words pydantic reads.
fn boolean(input: &PyValue, strict: bool) -> Check<JsonValue> {
    let found = match input {
        PyValue::Bool(b) => *b,
        _ if strict => return fail("bool_type", "Input should be a valid boolean"),
        PyValue::Int(0) => false,
        PyValue::Int(1) => true,
        PyValue::Int(_) | PyValue::BigInt(_) => return fail("bool_parsing", BOOL_PARSING),
        PyValue::Float(f) if *f == 0.0 => false,
        PyValue::Float(f) if *f == 1.0 => true,
        PyValue::Str(s) => match s.to_ascii_lowercase().as_str() {
            "0" | "off" | "f" | "false" | "n" | "no" => false,
            "1" | "on" | "t" | "true" | "y" | "yes" => true,
            _ => return fail("bool_parsing", BOOL_PARSING),
        },
        _ => return fail("bool_type", "Input should be a valid boolean"),
    };
    Ok(JsonValue::Bool(found))
}

const DATE_TYPE: &str = "Input should be a valid date";

/// date: strict takes no JSON value (an ISO string becomes a date before, in specs._iso_date); lax a string speedate
/// reads as a date, or as a date and time at midnight, or a unix timestamp at midnight.
fn date(input: &PyValue, strict: bool) -> Check<JsonValue> {
    if strict {
        return fail("date_type", DATE_TYPE);
    }
    let found = match input {
        PyValue::Str(s) => match SpeedDate::parse_bytes(s.as_bytes()) {
            Ok(d) => return Ok(JsonValue::String(d.to_string())),
            Err(_) => DateTime::parse_bytes_with_config(s.as_bytes(), &datetime_config()),
        },
        PyValue::Int(i) => DateTime::from_timestamp_with_config(*i, 0, &datetime_config()),
        PyValue::BigInt(digits) => timestamp_of_float(digits.parse().unwrap_or(f64::INFINITY)),
        PyValue::Float(f) => timestamp_of_float(*f),
        _ => return fail("date_type", DATE_TYPE),
    };
    match found {
        Ok(dt) if dt.time.hour == 0 && dt.time.minute == 0 && dt.time.second == 0 && dt.time.microsecond == 0 => {
            Ok(JsonValue::String(dt.date.to_string()))
        }
        Ok(_) => fail(
            "date_from_datetime_inexact",
            "Datetimes provided to dates should have zero time - e.g. be exact dates",
        ),
        Err(error) => fail(
            "date_from_datetime_parsing",
            format!("Input should be a valid date or datetime, {}", documentation(&error)),
        ),
    }
}

/// pydantic-core's datetime config: microseconds truncated, timestamps in UTC.
fn datetime_config() -> DateTimeConfig {
    DateTimeConfig {
        time_config: TimeConfig {
            microseconds_precision_overflow_behavior: MicrosecondsPrecisionOverflowBehavior::Truncate,
            unix_timestamp_offset: Some(0),
        },
        ..DateTimeConfig::default()
    }
}

/// pydantic-core float_as_datetime: the whole seconds and the microseconds of the fraction.
fn timestamp_of_float(f: f64) -> Result<DateTime, speedate::ParseError> {
    if f.is_nan() {
        return Err(speedate::ParseError::TimeTooLarge);
    }
    let micros = (f.fract().abs() * 1_000_000.0).round() as u32;
    DateTime::from_timestamp_with_config(f.floor() as i64, micros, &datetime_config())
}

fn documentation(error: &speedate::ParseError) -> String {
    use strum::EnumMessage;
    error.get_documentation().unwrap_or_default().to_string()
}

/// Python's date.fromisoformat for a ten-character string: YYYY-MM-DD or the ISO week date YYYY-Www-D.
pub fn from_isoformat(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &b[range];
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let year = u16::try_from(num(0..4)?).ok().filter(|y| *y >= 1)?;
    if b[5] == b'W' {
        if b[8] != b'-' {
            return None;
        }
        let (week, day) = (num(6..8)?, num(9..10)?);
        let jan4 = Date::new(year, 1, 4)?;
        let weekday = (days_of(jan4) + 3).rem_euclid(7); // Monday 0
        let weeks = if iso_long(year) { 53 } else { 52 };
        if !(1..=weeks).contains(&week) || !(1..=7).contains(&day) {
            return None;
        }
        let monday = days_of(jan4) - weekday;
        return Date::from_epoch_days(monday + i64::from((week - 1) * 7 + day - 1));
    }
    if b[7] != b'-' {
        return None;
    }
    Date::new(year, u8::try_from(num(5..7)?).ok()?, u8::try_from(num(8..10)?).ok()?)
}

fn is_leap(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// An ISO year of 53 weeks: one that starts on a Thursday, or a leap year that starts on a Wednesday.
fn iso_long(year: u16) -> bool {
    let Some(jan1) = Date::new(year, 1, 1) else {
        return false;
    };
    let weekday = (days_of(jan1) + 3).rem_euclid(7);
    weekday == 3 || (weekday == 2 && is_leap(year))
}

/// Days since 1970-01-01.
fn days_of(date: Date) -> i64 {
    let (y, m, d) = (i64::from(date.year()), i64::from(date.month()), i64::from(date.day()));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn as_usize(value: &JsonValue) -> Option<usize> {
    match value {
        JsonValue::Number(n) => n.as_u64().and_then(|n| usize::try_from(n).ok()),
        _ => None,
    }
}

/// A value json.loads gave as free JSON (pydantic's JsonValue), keys in order.
pub fn to_json(value: &PyValue) -> JsonValue {
    match value {
        PyValue::Null => JsonValue::Null,
        PyValue::Bool(b) => JsonValue::Bool(*b),
        PyValue::Int(i) => JsonValue::from(*i),
        PyValue::BigInt(digits) => digits
            .parse::<u64>()
            .map(|n| JsonValue::Number(n.into()))
            .unwrap_or_else(|_| Num::Big(digits.clone()).json()),
        PyValue::Float(f) => serde_json::Number::from_f64(*f).map_or(JsonValue::Null, JsonValue::Number),
        PyValue::Str(s) => JsonValue::String(s.clone()),
        PyValue::List(items) => JsonValue::Array(items.iter().map(to_json).collect()),
        PyValue::Dict(pairs) => JsonValue::Object(pairs.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates_read_as_python_reads_them() {
        assert_eq!(
            from_isoformat("2024-02-29").map(|d| d.to_string()).as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(
            from_isoformat("2024-W01-1").map(|d| d.to_string()).as_deref(),
            Some("2024-01-01")
        );
        assert_eq!(
            from_isoformat("2020-W53-7").map(|d| d.to_string()).as_deref(),
            Some("2021-01-03")
        );
        assert_eq!(from_isoformat("2021-W53-1"), None);
        assert_eq!(from_isoformat("2023-02-29"), None);
        assert_eq!(from_isoformat("0000-01-01"), None);
        assert_eq!(from_isoformat("2024/01/01"), None);
    }

    #[test]
    fn ints_read_from_strings_as_python_reads_them() {
        assert!(matches!(int_of_str(" +1_000 "), Ok(Num::Int(1000))));
        assert!(matches!(int_of_str("3.00"), Ok(Num::Int(3))));
        assert!(matches!(int_of_str("-0"), Ok(Num::Int(0))));
        assert!(int_of_str("3.5").is_err());
        assert!(int_of_str("1__0").is_err());
        assert!(int_of_str("1e3").is_err());
        assert!(matches!(int_of_str("123456789012345678901234567890"), Ok(Num::Big(_))));
    }

    #[test]
    fn an_integer_fits_64_bits_or_is_refused_with_the_bound_it_passes() {
        let checked = |n: &str| int_of_str(n).and_then(in_64_bits).map_err(|(_, message)| message);
        assert_eq!(checked("9223372036854775807"), Ok(i64::MAX.into()));
        assert_eq!(checked("-9223372036854775808"), Ok(i64::MIN.into()));
        let refusal = |bound: &str| Err(format!("Input should be {bound}"));
        assert_eq!(
            checked("9223372036854775808"),
            refusal("less than or equal to 9223372036854775807")
        );
        assert_eq!(
            checked("-9223372036854775809"),
            refusal("greater than or equal to -9223372036854775808")
        );
    }
}
