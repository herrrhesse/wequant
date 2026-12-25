//! A JSON value as Python holds it after json.loads: what a canonical form is made of, and what a refused one quotes.

use wq_store::pytext::{repr_float, repr_str};

/// A JSON value with Python's types: ints of any size, floats with NaN and the infinities, dicts in key order.
#[derive(Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// An int beyond i64, as its digits (a sign, then no leading zero).
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Dict(Vec<(String, Value)>),
}

impl Value {
    /// A dict's value under key.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Dict(pairs) = self else {
            return None;
        };
        pairs.iter().find(|(name, _)| name == key).map(|(_, value)| value)
    }

    /// repr(value), as Python writes it; built without recursion, as a form may nest a thousand levels.
    pub fn repr(&self) -> String {
        enum Part<'a> {
            Value(&'a Value),
            Text(&'static str),
            Key(&'a str),
        }
        let mut out = String::new();
        let mut todo = vec![Part::Value(self)];
        while let Some(part) = todo.pop() {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Key(key) => {
                    out.push_str(&repr_str(key));
                    out.push_str(": ");
                }
                Part::Value(Value::List(items)) => {
                    out.push('[');
                    todo.push(Part::Text("]"));
                    for (i, item) in items.iter().enumerate().rev() {
                        todo.push(Part::Value(item));
                        if i > 0 {
                            todo.push(Part::Text(", "));
                        }
                    }
                }
                Part::Value(Value::Dict(pairs)) => {
                    out.push('{');
                    todo.push(Part::Text("}"));
                    for (i, (key, item)) in pairs.iter().enumerate().rev() {
                        todo.push(Part::Value(item));
                        todo.push(Part::Key(key));
                        if i > 0 {
                            todo.push(Part::Text(", "));
                        }
                    }
                }
                Part::Value(scalar) => out.push_str(&scalar.scalar_repr()),
            }
        }
        out
    }

    fn scalar_repr(&self) -> String {
        match self {
            Value::Null => "None".into(),
            Value::Bool(true) => "True".into(),
            Value::Bool(false) => "False".into(),
            Value::Int(i) => i.to_string(),
            Value::BigInt(digits) => digits.clone(),
            Value::Float(f) => repr_float(*f),
            Value::Str(s) => repr_str(s),
            Value::List(_) | Value::Dict(_) => unreachable!("a container is written part by part"),
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}

/// Dropped without recursion: a form read from text may nest thousands of levels, past a debug build's stack.
impl Drop for Value {
    fn drop(&mut self) {
        let mut todo = Vec::new();
        self.take_items(&mut todo);
        while let Some(mut value) = todo.pop() {
            value.take_items(&mut todo);
        }
    }
}

/// Cloned without recursion, for the same reason.
impl Clone for Value {
    fn clone(&self) -> Value {
        /// A list or a dict being copied: what is left of it, what is copied, and the key of the value being copied.
        enum Open<'a> {
            List(std::slice::Iter<'a, Value>, Vec<Value>),
            Dict(std::slice::Iter<'a, (String, Value)>, Vec<(String, Value)>, String),
        }
        let mut open = Vec::new();
        let mut next = self;
        loop {
            let mut copied = match next {
                Value::List(items) => {
                    open.push(Open::List(items.iter(), Vec::with_capacity(items.len())));
                    None
                }
                Value::Dict(pairs) => {
                    open.push(Open::Dict(pairs.iter(), Vec::with_capacity(pairs.len()), String::new()));
                    None
                }
                Value::Null => Some(Value::Null),
                Value::Bool(b) => Some(Value::Bool(*b)),
                Value::Int(n) => Some(Value::Int(*n)),
                Value::BigInt(digits) => Some(Value::BigInt(digits.clone())),
                Value::Float(x) => Some(Value::Float(*x)),
                Value::Str(s) => Some(Value::Str(s.clone())),
            };
            loop {
                match (open.last_mut(), copied.take()) {
                    (None, value) => return value.expect("the root is copied once nothing is open"),
                    (Some(Open::List(todo, done)), value) => {
                        done.extend(value);
                        if let Some(item) = todo.next() {
                            next = item;
                            break;
                        }
                    }
                    (Some(Open::Dict(todo, done, key)), value) => {
                        done.extend(value.map(|v| (std::mem::take(key), v)));
                        if let Some((k, item)) = todo.next() {
                            key.clone_from(k);
                            next = item;
                            break;
                        }
                    }
                }
                copied = match open.pop() {
                    Some(Open::List(_, done)) => Some(Value::List(done)),
                    Some(Open::Dict(_, done, _)) => Some(Value::Dict(done)),
                    None => unreachable!("one is open"),
                };
            }
        }
    }
}

impl Value {
    /// Move a list's or a dict's values into todo, leaving it empty.
    fn take_items(&mut self, todo: &mut Vec<Value>) {
        match self {
            Value::List(items) => todo.append(items),
            Value::Dict(pairs) => todo.extend(pairs.drain(..).map(|(_, v)| v)),
            _ => {}
        }
    }
}
