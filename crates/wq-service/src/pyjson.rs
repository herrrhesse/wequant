//! A request's body read as the Python version reads it (api/app.py _body: json.loads of the bytes): what it accepts
//! (NaN, Infinity, integers of any size, repeated keys, the last one winning) and the message of what it refuses,
//! "Expecting value: line 1 column 1 (char 0)" and the like, positions in characters.

use std::fmt;

use wq_store::pytext::{quoted, repr_float};

/// A JSON value as Python holds it after json.loads.
#[derive(Clone, Debug, PartialEq)]
pub enum PyValue {
    Null,
    Bool(bool),
    Int(i64),
    /// An int beyond i64, as its digits (Python's int has no limit).
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<PyValue>),
    /// Keys in their first place, each with its last value.
    Dict(Vec<(String, PyValue)>),
}

/// Dropped without recursion: a form read from text (loads_form) may nest thousands of levels.
impl Drop for PyValue {
    fn drop(&mut self) {
        let mut todo = Vec::new();
        self.take_items(&mut todo);
        while let Some(mut value) = todo.pop() {
            value.take_items(&mut todo);
        }
    }
}

impl PyValue {
    /// Move a list's or a dict's values into todo, leaving it empty.
    fn take_items(&mut self, todo: &mut Vec<PyValue>) {
        match self {
            PyValue::List(items) => todo.append(items),
            PyValue::Dict(pairs) => todo.extend(pairs.drain(..).map(|(_, v)| v)),
            _ => {}
        }
    }

    /// Python's type name, as messages show it.
    pub fn type_name(&self) -> &'static str {
        match self {
            PyValue::Null => "NoneType",
            PyValue::Bool(_) => "bool",
            PyValue::Int(_) | PyValue::BigInt(_) => "int",
            PyValue::Float(_) => "float",
            PyValue::Str(_) => "str",
            PyValue::List(_) => "list",
            PyValue::Dict(_) => "dict",
        }
    }

    pub fn get(&self, key: &str) -> Option<&PyValue> {
        match self {
            PyValue::Dict(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value as serde_json holds it: NaN and the infinities null, integers beyond 64 bits their float.
    pub fn to_serde(&self) -> serde_json::Value {
        use serde_json::Value;
        fn split(value: &PyValue) -> Part<&PyValue, Value> {
            let number = |f: f64| serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number);
            Part::Leaf(match value {
                PyValue::Null => Value::Null,
                PyValue::Bool(b) => Value::Bool(*b),
                PyValue::Int(i) => Value::from(*i),
                PyValue::BigInt(digits) => digits
                    .parse::<u64>()
                    .map(Value::from)
                    .unwrap_or_else(|_| number(digits.parse().unwrap_or(f64::NAN))),
                PyValue::Float(f) => number(*f),
                PyValue::Str(s) => Value::String(s.clone()),
                PyValue::List(items) => return Part::List(items.iter().collect()),
                PyValue::Dict(pairs) => return Part::Dict(pairs.iter().map(|(k, v)| (k.clone(), v)).collect()),
            })
        }
        rebuild(self, split, Value::Array, |pairs| {
            Value::Object(pairs.into_iter().collect())
        })
    }
}

impl From<serde_json::Value> for PyValue {
    /// A request given as a serde_json Value: its keys in the Value's order, an integer beyond i64 as its digits.
    fn from(value: serde_json::Value) -> Self {
        use serde_json::Value;
        let split = |value: Value| match value {
            Value::Null => Part::Leaf(PyValue::Null),
            Value::Bool(b) => Part::Leaf(PyValue::Bool(b)),
            Value::Number(n) => Part::Leaf(match (n.as_i64(), n.as_u64(), n.as_f64()) {
                (Some(i), _, _) => PyValue::Int(i),
                (None, Some(u), _) => PyValue::BigInt(u.to_string()),
                (_, _, f) => PyValue::Float(f.unwrap_or(f64::NAN)),
            }),
            Value::String(s) => Part::Leaf(PyValue::Str(s)),
            Value::Array(items) => Part::List(items),
            Value::Object(map) => Part::Dict(map.into_iter().collect()),
        };
        rebuild(value, split, PyValue::List, PyValue::Dict)
    }
}

/// A node of a JSON tree taken apart: a value converted already, or a list's items or an object's pairs to convert.
enum Part<S, T> {
    Leaf(T),
    List(Vec<S>),
    Dict(Vec<(String, S)>),
}

/// root converted into another JSON type node by node, keeping the lists and objects being rebuilt on a stack of its
/// own: expr check's form is read at any depth (loads_form).
fn rebuild<S, T>(
    root: S,
    split: impl Fn(S) -> Part<S, T>,
    list: impl Fn(Vec<T>) -> T,
    dict: impl Fn(Vec<(String, T)>) -> T,
) -> T {
    /// A list or an object being rebuilt: its key in its parent, what is left to convert, what is converted.
    struct Open<S, T> {
        key: String,
        todo: std::vec::IntoIter<(String, S)>,
        done: Vec<(String, T)>,
        is_dict: bool,
    }
    let mut open: Vec<Open<S, T>> = Vec::new();
    let mut next = Some((String::new(), root));
    loop {
        if let Some((key, node)) = next.take() {
            let (todo, is_dict) = match split(node) {
                Part::Leaf(value) => match open.last_mut() {
                    None => return value,
                    Some(parent) => {
                        parent.done.push((key, value));
                        continue;
                    }
                },
                Part::List(items) => (items.into_iter().map(|s| (String::new(), s)).collect(), false),
                Part::Dict(pairs) => (pairs, true),
            };
            let todo: Vec<(String, S)> = todo;
            open.push(Open {
                key,
                todo: todo.into_iter(),
                done: Vec::new(),
                is_dict,
            });
        }
        let top = open.last_mut().expect("a list or an object is open");
        if let Some(child) = top.todo.next() {
            next = Some(child);
            continue;
        }
        let closed = open.pop().expect("a list or an object is open");
        let value = match closed.is_dict {
            true => dict(closed.done),
            false => list(closed.done.into_iter().map(|(_, value)| value).collect()),
        };
        match open.last_mut() {
            None => return value,
            Some(parent) => parent.done.push((closed.key, value)),
        }
    }
}

/// The most levels of lists and objects a body may nest. json.loads reads 9,996 (Python 3.12's C recursion limit);
/// beyond 500 the App refuses instead (wq_service::app_only::DIFFERENT_ANSWERS): twice the 256 levels an expression
/// may have, and a debug build reads, checks and answers such a strategy in half the 2 MB stack the App's operations
/// run on (tests/depth.rs).
pub const MAX_DEPTH: usize = 500;

/// json.JSONDecodeError: the message and where, as str() gives it; or a body nesting deeper than MAX_DEPTH.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodeError {
    pub msg: String,
    /// Where, in characters, and the text; None for a body nesting too deep.
    place: Option<(usize, String)>,
}

/// Whether a value nests deeper than MAX_DEPTH, counted without recursion (a deeper one would overflow the stack of
/// the recursive conversions and drops it meets).
pub fn nests_too_deep(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    let mut todo = vec![(value, 0)];
    while let Some((value, depth)) = todo.pop() {
        let items: Box<dyn Iterator<Item = &Value>> = match value {
            Value::Array(items) => Box::new(items.iter()),
            Value::Object(map) => Box::new(map.values()),
            _ => continue,
        };
        if depth == MAX_DEPTH {
            return true;
        }
        todo.extend(items.map(|item| (item, depth + 1)));
    }
    false
}

/// Drop a value without recursion: serde_json's own drop recurses once per level.
pub fn drop_flat(value: serde_json::Value) {
    use serde_json::Value;
    let mut todo = vec![value];
    while let Some(value) = todo.pop() {
        match value {
            Value::Array(items) => todo.extend(items),
            Value::Object(map) => todo.extend(map.into_iter().map(|(_, item)| item)),
            _ => {}
        }
    }
}

impl DecodeError {
    pub fn too_deep() -> DecodeError {
        let msg = format!("it nests deeper than {MAX_DEPTH} levels");
        DecodeError { msg, place: None }
    }

    /// Whether the body nests deeper than MAX_DEPTH.
    pub fn is_too_deep(&self) -> bool {
        self.place.is_none()
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some((pos, text)) = &self.place else {
            return f.write_str(&self.msg);
        };
        let before: Vec<char> = text.chars().take(*pos).collect();
        let line = before.iter().filter(|c| **c == '\n').count() + 1;
        let col = match before.iter().rposition(|c| *c == '\n') {
            Some(at) => pos - at,
            None => pos + 1,
        };
        write!(f, "{}: line {} column {} (char {})", self.msg, line, col, pos)
    }
}

/// bytes.strip()'s whitespace.
pub const BYTES_WHITESPACE: &[char] = &[' ', '\t', '\n', '\r', '\x0b', '\x0c'];

/// The text of a body as json.loads(bytes) decodes it (json.detect_encoding): UTF-8, without a BOM, or UTF-16 or
/// UTF-32 when a BOM or the zero bytes of an ASCII start say so; the message of a UnicodeDecodeError otherwise.
///
/// UTF-8 is decoded as Python decodes it, but for a surrogate (Python's surrogatepass keeps it, a Rust string
/// cannot), which becomes U+FFFD; the messages of bad UTF-16 and UTF-32 are Python's in form only.
pub fn decode(body: &[u8]) -> Result<String, String> {
    let utf32 = |big: bool, rest: &[u8], name: &str| -> Result<String, String> {
        let mut out = String::new();
        for (i, chunk) in rest.chunks(4).enumerate() {
            let at = i * 4;
            if chunk.len() < 4 {
                return Err(format!(
                    "'{name}' codec can't decode bytes in position {at}-{}: truncated data",
                    rest.len() - 1
                ));
            }
            let bytes = [chunk[0], chunk[1], chunk[2], chunk[3]];
            let code = if big {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            };
            match char::from_u32(code) {
                Some(c) => out.push(c),
                None => {
                    return Err(format!(
                        "'{name}' codec can't decode bytes in position {at}-{}: code point not in range(0x110000)",
                        at + 3
                    ));
                }
            }
        }
        Ok(out)
    };
    let utf16 = |big: bool, rest: &[u8], name: &str| -> Result<String, String> {
        if rest.len() % 2 == 1 {
            let at = rest.len() - 1;
            return Err(format!(
                "'{name}' codec can't decode byte 0x{:02x} in position {at}: truncated data",
                rest[at]
            ));
        }
        let units = rest.chunks(2).map(|c| {
            if big {
                u16::from_be_bytes([c[0], c[1]])
            } else {
                u16::from_le_bytes([c[0], c[1]])
            }
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| format!("'{name}' codec can't decode bytes: illegal UTF-16 surrogate"))
    };
    match body {
        [0, 0, 0xfe, 0xff, rest @ ..] => utf32(true, rest, "utf-32"),
        [0xff, 0xfe, 0, 0, rest @ ..] => utf32(false, rest, "utf-32"),
        [0xfe, 0xff, rest @ ..] => utf16(true, rest, "utf-16"),
        [0xff, 0xfe, rest @ ..] => utf16(false, rest, "utf-16"),
        [0xef, 0xbb, 0xbf, rest @ ..] => utf8(rest),
        [0, b1, ..] if body.len() >= 4 => {
            if *b1 != 0 {
                utf16(true, body, "utf-16-be")
            } else {
                utf32(true, body, "utf-32-be")
            }
        }
        [_, 0, b2, b3, ..] => {
            if *b2 != 0 || *b3 != 0 {
                utf16(false, body, "utf-16-le")
            } else {
                utf32(false, body, "utf-32-le")
            }
        }
        [0, _] => utf16(true, body, "utf-16-be"),
        [_, 0] => utf16(false, body, "utf-16-le"),
        _ => utf8(body),
    }
}

/// UTF-8 as Python decodes it with surrogatepass, and its UnicodeDecodeError's message.
pub fn utf8(mut bytes: &[u8]) -> Result<String, String> {
    let mut out = String::new();
    let mut offset = 0;
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                out.push_str(text);
                return Ok(out);
            }
            Err(error) => {
                let good = error.valid_up_to();
                out.push_str(std::str::from_utf8(&bytes[..good]).expect("the valid part"));
                let bad = &bytes[good..];
                if let [0xed, 0xa0..=0xbf, 0x80..=0xbf, ..] = bad {
                    out.push('\u{fffd}'); // an encoded surrogate, which surrogatepass lets through
                    bytes = &bad[3..];
                    offset += good + 3;
                    continue;
                }
                let start = offset + good;
                let (len, reason) = match error.error_len() {
                    None => (bad.len(), "unexpected end of data"),
                    Some(n) if matches!(bad[0], 0x80..=0xc1 | 0xf5..=0xff) => (n, "invalid start byte"),
                    Some(n) => (n, "invalid continuation byte"),
                };
                return Err(if len == 1 {
                    format!(
                        "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
                        bad[0]
                    )
                } else {
                    format!(
                        "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
                        start + len - 1
                    )
                });
            }
        }
    }
}

/// json.dumps(value, ensure_ascii=False, indent=indent), a dict's keys in its order.
pub fn dumps(value: &PyValue, indent: usize) -> String {
    let mut out = String::new();
    dump(value, indent, 0, &mut out);
    out
}

fn dump(value: &PyValue, indent: usize, depth: usize, out: &mut String) {
    let line = |depth: usize, out: &mut String| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', indent * depth));
    };
    let comma = |i: usize, out: &mut String| {
        if i > 0 {
            out.push(',')
        }
    };
    match value {
        PyValue::List(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                comma(i, out);
                line(depth + 1, out);
                dump(item, indent, depth + 1, out);
            }
            line(depth, out);
            out.push(']');
        }
        PyValue::Dict(pairs) if !pairs.is_empty() => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                comma(i, out);
                line(depth + 1, out);
                out.push_str(&quoted(key));
                out.push_str(": ");
                dump(item, indent, depth + 1, out);
            }
            line(depth, out);
            out.push('}');
        }
        PyValue::List(_) => out.push_str("[]"),
        PyValue::Dict(_) => out.push_str("{}"),
        scalar => out.push_str(&dumps_scalar(scalar)),
    }
}

/// json.dumps(value, ensure_ascii=False) of null, a bool, a number or a string: NaN and the infinities by name.
pub fn dumps_scalar(value: &PyValue) -> String {
    match value {
        PyValue::Null => "null".into(),
        PyValue::Bool(b) => b.to_string(),
        PyValue::Int(n) => n.to_string(),
        PyValue::BigInt(digits) => digits.clone(),
        PyValue::Float(x) if x.is_nan() => "NaN".into(),
        PyValue::Float(x) if x.is_infinite() => if *x > 0.0 { "Infinity" } else { "-Infinity" }.into(),
        PyValue::Float(x) => repr_float(*x),
        PyValue::Str(s) => quoted(s),
        PyValue::List(_) | PyValue::Dict(_) => unreachable!("a list or an object is no scalar"),
    }
}

/// The Python value json.loads gives, as a form for wq_core::expr; converted without recursion (loads_form).
pub fn form(value: &PyValue) -> wq_core::expr::Value {
    use wq_core::expr::Value;
    fn split(value: &PyValue) -> Part<&PyValue, Value> {
        Part::Leaf(match value {
            PyValue::Null => Value::Null,
            PyValue::Bool(b) => Value::Bool(*b),
            PyValue::Int(i) => Value::Int(*i),
            PyValue::BigInt(digits) => Value::BigInt(digits.clone()),
            PyValue::Float(x) => Value::Float(*x),
            PyValue::Str(s) => Value::Str(s.clone()),
            PyValue::List(items) => return Part::List(items.iter().collect()),
            PyValue::Dict(pairs) => return Part::Dict(pairs.iter().map(|(k, v)| (k.clone(), v)).collect()),
        })
    }
    rebuild(value, split, Value::List, Value::Dict)
}

/// The Python value of a form: form's inverse.
pub fn value(form: &wq_core::expr::Value) -> PyValue {
    use wq_core::expr::Value;
    fn split(form: &Value) -> Part<&Value, PyValue> {
        Part::Leaf(match form {
            Value::Null => PyValue::Null,
            Value::Bool(b) => PyValue::Bool(*b),
            Value::Int(i) => PyValue::Int(*i),
            Value::BigInt(digits) => PyValue::BigInt(digits.clone()),
            Value::Float(x) => PyValue::Float(*x),
            Value::Str(s) => PyValue::Str(s.clone()),
            Value::List(items) => return Part::List(items.iter().collect()),
            Value::Dict(pairs) => return Part::Dict(pairs.iter().map(|(k, v)| (k.clone(), v)).collect()),
        })
    }
    rebuild(form, split, PyValue::List, PyValue::Dict)
}

/// A body as json.loads reads it, refused past MAX_DEPTH levels.
pub fn loads(text: &str) -> Result<PyValue, DecodeError> {
    loads_within(text, MAX_DEPTH)
}

/// A form's JSON text as json.loads reads it, at any depth: Python reads 9,996 levels (about 3,000 on Windows, its C
/// recursion limit there) and fails past them (a RecursionError, INTERNAL), and the App reads on
/// (app_only::DIFFERENT_ANSWERS); its values are built, checked and dropped without recursion.
pub fn loads_form(text: &str) -> Result<PyValue, DecodeError> {
    loads_within(text, usize::MAX)
}

/// What the "format" of a file of the user's says.
pub enum Format {
    Known,
    /// A newer WeQuant wrote the file.
    Newer(String),
    /// None WeQuant ever wrote.
    Unknown,
}

/// The format of a file's value, where this version reads and writes known.
pub fn format_of(found: &PyValue, known: i64) -> Format {
    match found.get("format") {
        Some(PyValue::Int(n)) if *n == known => Format::Known,
        Some(PyValue::Int(n)) if *n > known => Format::Newer(n.to_string()),
        Some(PyValue::BigInt(digits)) if !digits.starts_with('-') => Format::Newer(digits.clone()),
        _ => Format::Unknown,
    }
}

/// A file of the data root (a saved strategy, a stock pool) as json.loads reads it, at most MAX_DEPTH levels; None
/// where it does not read, or where it holds a lone surrogate, which no file WeQuant writes holds (Python fails
/// hashing or writing it).
pub fn loads_file(text: &str) -> Option<PyValue> {
    parse(text, MAX_DEPTH)
        .ok()
        .filter(|(_, lone)| !lone)
        .map(|(value, _)| value)
}

/// The members of the JSON object text is, in order: each key, and the member as it is written, from the key's quote to
/// the value's end. None for a text that is no object loads takes.
pub fn members(text: &str) -> Option<Vec<(String, String)>> {
    let PyValue::Dict(_) = &loads(text).ok()? else {
        return None;
    };
    let chars: Vec<char> = text.chars().collect();
    let parser = Parser::new(&chars, text, MAX_DEPTH);
    let mut found = Vec::new();
    let mut start = parser.ws(parser.ws(0) + 1); // past the '{'
    while parser.at(start) == Some('"') {
        let (key, value) = parser.key(start + 1).ok()?;
        let (_, end) = parser.scan(value).ok()??;
        found.push((key, chars[start..end].iter().collect()));
        start = parser.ws(parser.ws(end) + 1); // past the ',' or the '}'
    }
    Some(found)
}

fn loads_within(text: &str, limit: usize) -> Result<PyValue, DecodeError> {
    parse(text, limit).map(|(value, _)| value)
}

/// The value of text, and whether it read a lone surrogate (as U+FFFD).
fn parse(text: &str, limit: usize) -> Result<(PyValue, bool), DecodeError> {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() == Some(&'\u{feff}') {
        let parser = Parser::new(&chars, text, limit);
        return Err(parser.error("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let parser = Parser::new(&chars, text, limit);
    let start = parser.ws(0);
    let (value, end) = parser
        .scan(start)?
        .ok_or_else(|| parser.error("Expecting value", start))?;
    let end = parser.ws(end);
    if end != chars.len() {
        return Err(parser.error("Extra data", end));
    }
    Ok((value, parser.lone.get()))
}

struct Parser<'a> {
    s: &'a [char],
    text: &'a str,
    /// The most lists and objects open at once.
    limit: usize,
    /// A lone surrogate was read.
    lone: std::cell::Cell<bool>,
}

/// A list or an object being read: what it holds so far; an object also the key whose value is read next.
enum Open {
    List(Vec<PyValue>),
    Dict(Vec<(String, PyValue)>, String),
}

/// What follows a list's or an object's opening bracket: it is empty, or its first value starts at an index.
enum Opened {
    Empty(PyValue, usize),
    First(Open, usize),
}

/// What follows a value inside a list or an object: another value starting at an index, or the closing bracket.
enum Next {
    Value(usize),
    Closed(usize),
}

type Scanned = Option<(PyValue, usize)>;

impl<'a> Parser<'a> {
    fn new(s: &'a [char], text: &'a str, limit: usize) -> Parser<'a> {
        Parser {
            s,
            text,
            limit,
            lone: std::cell::Cell::new(false),
        }
    }

    fn error(&self, msg: &str, pos: usize) -> DecodeError {
        DecodeError {
            msg: msg.to_string(),
            place: Some((pos, self.text.to_string())),
        }
    }

    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn is_ws(c: Option<char>) -> bool {
        matches!(c, Some(' ' | '\t' | '\n' | '\r'))
    }

    fn ws(&self, mut i: usize) -> usize {
        while Self::is_ws(self.at(i)) {
            i += 1;
        }
        i
    }

    fn starts(&self, i: usize, word: &str) -> bool {
        let n = word.chars().count();
        i + n <= self.s.len() && self.s[i..i + n].iter().copied().eq(word.chars())
    }

    /// scanner.scan_once: the value at idx and where it ends; None (StopIteration) when no value starts there.
    ///
    /// The lists and objects being read are kept on a stack of their own, not the thread's: Python's scanner recurses
    /// once per level, which takes kilobytes of a debug build's stack. Past its limit of open ones it fails too_deep.
    fn scan(&self, mut idx: usize) -> Result<Scanned, DecodeError> {
        let mut open: Vec<Open> = Vec::new();
        loop {
            let (mut value, mut end) = match self.at(idx) {
                Some(bracket @ ('{' | '[')) => {
                    if open.len() == self.limit {
                        return Err(DecodeError::too_deep());
                    }
                    let opened = if bracket == '{' {
                        self.object(idx + 1)?
                    } else {
                        self.array(idx + 1)
                    };
                    match opened {
                        Opened::Empty(value, end) => (value, end),
                        Opened::First(container, first) => {
                            open.push(container);
                            idx = first;
                            continue;
                        }
                    }
                }
                _ => match self.scalar(idx)? {
                    Some(found) => found,
                    None if open.is_empty() => return Ok(None),
                    None => return Err(self.error("Expecting value", idx)),
                },
            };
            loop {
                let Some(container) = open.last_mut() else {
                    return Ok(Some((value, end)));
                };
                match self.after(container, value, end)? {
                    Next::Value(next) => {
                        idx = next;
                        break;
                    }
                    Next::Closed(after) => {
                        value = match open.pop() {
                            Some(Open::List(values)) => PyValue::List(values),
                            Some(Open::Dict(pairs, _)) => PyValue::Dict(pairs),
                            None => unreachable!("a container was open"),
                        };
                        end = after;
                    }
                }
            }
        }
    }

    /// A value that is not a list or an object at idx; None when none starts there.
    fn scalar(&self, idx: usize) -> Result<Scanned, DecodeError> {
        let Some(c) = self.at(idx) else {
            return Ok(None);
        };
        match c {
            '"' => return self.string(idx + 1).map(|(s, end)| Some((PyValue::Str(s), end))),
            'n' if self.starts(idx, "null") => return Ok(Some((PyValue::Null, idx + 4))),
            't' if self.starts(idx, "true") => return Ok(Some((PyValue::Bool(true), idx + 4))),
            'f' if self.starts(idx, "false") => return Ok(Some((PyValue::Bool(false), idx + 5))),
            'N' if self.starts(idx, "NaN") => return Ok(Some((PyValue::Float(f64::NAN), idx + 3))),
            'I' if self.starts(idx, "Infinity") => return Ok(Some((PyValue::Float(f64::INFINITY), idx + 8))),
            '-' if self.starts(idx, "-Infinity") => {
                return Ok(Some((PyValue::Float(f64::NEG_INFINITY), idx + 9)));
            }
            _ => {}
        }
        Ok(self.number(idx))
    }

    /// NUMBER_RE: -?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][-+]?[0-9]+)?
    fn number(&self, idx: usize) -> Scanned {
        let digit = |i: usize| self.at(i).is_some_and(|c| c.is_ascii_digit());
        let mut i = idx;
        if self.at(i) == Some('-') {
            i += 1;
        }
        match self.at(i) {
            Some('0') => i += 1,
            Some('1'..='9') => {
                while digit(i) {
                    i += 1;
                }
            }
            _ => return None,
        }
        let int_end = i;
        let mut float = false;
        if self.at(i) == Some('.') && digit(i + 1) {
            i += 1;
            while digit(i) {
                i += 1;
            }
            float = true;
        }
        if matches!(self.at(i), Some('e' | 'E')) {
            let mut j = i + 1;
            if matches!(self.at(j), Some('+' | '-')) {
                j += 1;
            }
            if digit(j) {
                while digit(j) {
                    j += 1;
                }
                i = j;
                float = true;
            }
        }
        let text: String = self.s[idx..i].iter().collect();
        let value = if float {
            PyValue::Float(text.parse().unwrap_or(f64::NAN))
        } else {
            debug_assert_eq!(int_end, i);
            match text.parse::<i64>() {
                Ok(n) => PyValue::Int(n),
                Err(_) => PyValue::BigInt(text.trim_start_matches('-').to_string()).negated(text.starts_with('-')),
            }
        };
        Some((value, i))
    }

    /// scanstring: the string from end (just after its opening quote) and the index after its closing one.
    fn string(&self, end: usize) -> Result<(String, usize), DecodeError> {
        let begin = end - 1;
        let mut out = String::new();
        let mut i = end;
        loop {
            let Some(c) = self.at(i) else {
                return Err(self.error("Unterminated string starting at", begin));
            };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {
                    let Some(e) = self.at(i + 1) else {
                        return Err(self.error("Unterminated string starting at", begin));
                    };
                    let simple = match e {
                        '"' => Some('"'),
                        '\\' => Some('\\'),
                        '/' => Some('/'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'n' => Some('\n'),
                        'r' => Some('\r'),
                        't' => Some('\t'),
                        _ => None,
                    };
                    if let Some(s) = simple {
                        out.push(s);
                        i += 2;
                        continue;
                    }
                    if e != 'u' {
                        return Err(self.error("Invalid \\escape", i));
                    }
                    // _json.c wants a character after the four digits, else it reports the escape
                    let digits = if i + 6 < self.s.len() { self.hex4(i + 2) } else { None };
                    let mut code = digits.ok_or_else(|| self.error("Invalid \\uXXXX escape", i + 1))?;
                    i += 6;
                    if (0xd800..=0xdbff).contains(&code)
                        && self.at(i) == Some('\\')
                        && self.at(i + 1) == Some('u')
                        && let Some(low) = self.hex4(i + 2)
                        && (0xdc00..=0xdfff).contains(&low)
                    {
                        code = 0x10000 + (((code - 0xd800) << 10) | (low - 0xdc00));
                        i += 6;
                    }
                    // a lone surrogate, which Python's str keeps, has no Rust char: U+FFFD stands for it
                    let found = char::from_u32(code);
                    self.lone.set(self.lone.get() || found.is_none());
                    out.push(found.unwrap_or('\u{fffd}'));
                }
                c if u32::from(c) < 0x20 => return Err(self.error("Invalid control character at", i)),
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }

    fn hex4(&self, i: usize) -> Option<u32> {
        if i + 4 > self.s.len() {
            return None;
        }
        self.s[i..i + 4]
            .iter()
            .try_fold(0u32, |n, c| c.to_digit(16).map(|d| n * 16 + d))
    }

    /// An object after its '{': empty, or its first key read and where its value starts.
    fn object(&self, mut end: usize) -> Result<Opened, DecodeError> {
        let mut next = self.at(end);
        if next != Some('"') {
            if Self::is_ws(next) {
                end = self.ws(end);
                next = self.at(end);
            }
            if next == Some('}') {
                return Ok(Opened::Empty(PyValue::Dict(Vec::new()), end + 1));
            } else if next != Some('"') {
                return Err(self.error("Expecting property name enclosed in double quotes", end));
            }
        }
        let (key, first) = self.key(end + 1)?;
        Ok(Opened::First(Open::Dict(Vec::new(), key), first))
    }

    /// A key from just after its opening quote, its ':' and the blanks after it: the key and where its value starts.
    fn key(&self, start: usize) -> Result<(String, usize), DecodeError> {
        let (key, mut end) = self.string(start)?;
        if self.at(end) != Some(':') {
            end = self.ws(end);
            if self.at(end) != Some(':') {
                return Err(self.error("Expecting ':' delimiter", end));
            }
        }
        Ok((key, self.ws(end + 1)))
    }

    /// A list after its '[': empty, or where its first value starts.
    fn array(&self, end: usize) -> Opened {
        let end = self.ws(end);
        if self.at(end) == Some(']') {
            return Opened::Empty(PyValue::List(Vec::new()), end + 1);
        }
        Opened::First(Open::List(Vec::new()), end)
    }

    /// value, ending at end, put in the container being read; then its ',' and where the next value starts (after the
    /// next key in an object), or its closing bracket.
    fn after(&self, container: &mut Open, value: PyValue, end: usize) -> Result<Next, DecodeError> {
        let close = match container {
            Open::List(values) => {
                values.push(value);
                ']'
            }
            Open::Dict(pairs, key) => {
                let key = std::mem::take(key);
                match pairs.iter_mut().find(|(k, _)| *k == key) {
                    Some(pair) => pair.1 = value,
                    None => pairs.push((key, value)),
                }
                '}'
            }
        };
        let mut end = self.ws(end);
        let next = self.at(end);
        end += 1;
        if next == Some(close) {
            return Ok(Next::Closed(end));
        } else if next != Some(',') {
            return Err(self.error("Expecting ',' delimiter", end - 1));
        }
        end = self.ws(end);
        let Open::Dict(_, key) = container else {
            return Ok(Next::Value(end));
        };
        if self.at(end) != Some('"') {
            return Err(self.error("Expecting property name enclosed in double quotes", end));
        }
        let (next_key, start) = self.key(end + 1)?;
        *key = next_key;
        Ok(Next::Value(start))
    }
}

impl PyValue {
    fn negated(self, negative: bool) -> PyValue {
        match &self {
            PyValue::BigInt(digits) if negative => PyValue::BigInt(format!("-{digits}")),
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> String {
        loads(text).unwrap_err().to_string()
    }

    #[test]
    fn values_read_as_python_reads_them() {
        assert_eq!(
            loads(" {\"a\": 1, \"a\": 2.5} ").unwrap(),
            PyValue::Dict(vec![("a".into(), PyValue::Float(2.5))])
        );
        assert!(matches!(loads("NaN").unwrap(), PyValue::Float(f) if f.is_nan()));
        assert_eq!(loads("-Infinity").unwrap(), PyValue::Float(f64::NEG_INFINITY));
        assert_eq!(
            loads("123456789012345678901234567890").unwrap(),
            PyValue::BigInt("123456789012345678901234567890".into())
        );
        assert_eq!(loads("\"\\ud83d\\ude00\"").unwrap(), PyValue::Str("😀".into()));
        assert_eq!(
            loads(&decode(b"\xef\xbb\xbf[]").unwrap()).unwrap(),
            PyValue::List(vec![])
        );
        assert_eq!(decode(b"\xff\xfe{\x00}\x00").unwrap(), "{}");
    }

    #[test]
    fn members_are_given_as_they_are_written() {
        let text = " {\r\n\"a\" : [1.50, {\"b\":\t1E3}] ,\"\\u4e2d\":\"}, \\\"x\"\n,\"a\":null }\n";
        let found = members(text).unwrap();
        let expected = [
            ("a", "\"a\" : [1.50, {\"b\":\t1E3}]"),
            ("中", "\"\\u4e2d\":\"}, \\\"x\""),
            ("a", "\"a\":null"),
        ];
        assert_eq!(
            found,
            expected.map(|(key, member)| (key.to_string(), member.to_string()))
        );
        assert_eq!(members("{ }"), Some(vec![]));
        for other in ["", "[1]", "{\"a\":1", "{\"a\":1} x"] {
            assert_eq!(members(other), None, "{other}");
        }
    }

    #[test]
    fn bad_bytes_say_what_python_says() {
        assert_eq!(
            decode(b"\xff{}").unwrap_err(),
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte"
        );
        assert_eq!(
            decode(b"{}\xe4\xb8").unwrap_err(),
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data"
        );
        assert_eq!(
            decode(b"\"\xe4\x41\"").unwrap_err(),
            "'utf-8' codec can't decode byte 0xe4 in position 1: invalid continuation byte"
        );
    }

    #[test]
    fn refusals_say_what_python_says() {
        assert_eq!(message(""), "Expecting value: line 1 column 1 (char 0)");
        assert_eq!(
            message("{"),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"
        );
        assert_eq!(
            message("{\"a\" 1}"),
            "Expecting ':' delimiter: line 1 column 6 (char 5)"
        );
        assert_eq!(
            message("{\"a\": 1,}"),
            "Expecting property name enclosed in double quotes: line 1 column 9 (char 8)"
        );
        assert_eq!(message("[1,]"), "Expecting value: line 1 column 4 (char 3)");
        assert_eq!(message("{}\n x"), "Extra data: line 2 column 2 (char 4)");
        assert_eq!(
            message("\"abc"),
            "Unterminated string starting at: line 1 column 1 (char 0)"
        );
    }
}
