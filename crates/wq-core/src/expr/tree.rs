//! The expression tree (wequant/expr/tree.py): panel fields and operator calls, checked when built, with one canonical
//! JSON form. Every refusal has tree.py's code, message and place, so the App answers as the Python version does.

use std::fmt;
use std::sync::Arc;

use wq_store::pytext::{quoted, repr_float, repr_str};

use super::value::Value;
use super::vocab::{
    CROSS_SECTIONAL, DESCRIPTIVE, FAMILIES, FIELDS, FUTURE, Kind, PERIOD_FIELDS, PLANNED, Returns, Role, field_kind,
    period_of, signature,
};

/// Nodes of the expanded tree: keeps keys and archived forms small.
pub const MAX_NODES: usize = 10_000;
/// Levels of the tree.
pub const MAX_DEPTH: usize = 256;
/// The most bars a count may be: far beyond any panel, and a count's int64 arithmetic cannot overflow.
pub const MAX_BARS: i64 = 1 << 62;

/// An expression that breaks a rule: a stable code, the 0-based argument of the call at fault, and the path to the
/// fault inside the form, where [name, arg0, arg1, ...] puts argument i at index i + 1.
#[derive(Clone, Debug, PartialEq)]
pub struct ExprError {
    pub code: &'static str,
    pub message: String,
    pub arg: Option<usize>,
    pub path: Vec<usize>,
    /// It would read data from after the day its value is for (tree.py's LookAheadError).
    pub look_ahead: bool,
}

impl ExprError {
    fn new(code: &'static str, message: impl Into<String>) -> ExprError {
        ExprError {
            code,
            message: message.into(),
            arg: None,
            path: Vec::new(),
            look_ahead: false,
        }
    }

    /// An error at argument arg of the call.
    fn at(code: &'static str, message: impl Into<String>, arg: usize) -> ExprError {
        ExprError {
            arg: Some(arg),
            path: vec![arg + 1],
            ..ExprError::new(code, message)
        }
    }

    fn ahead(self) -> ExprError {
        ExprError {
            look_ahead: true,
            ..self
        }
    }
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExprError {}

/// An immutable checked node, shared where a formula reuses it.
#[derive(Clone, Debug)]
pub struct Expr(Arc<Node>);

#[derive(Debug)]
pub enum Node {
    /// A panel field known at day t's close: a FIELDS name or a FAMILIES name@param.
    Field { name: String, kind: Kind },
    /// An operator applied to its checked arguments.
    Op {
        name: &'static str,
        args: Vec<Arg>,
        kind: Kind,
        size: usize,
        depth: usize,
    },
    /// A fixed list of stocks, sorted: a condition true on their bars whatever the day.
    Codes(Vec<String>),
}

/// A checked argument: a series, a constant, a count or None (an empty value argument).
#[derive(Clone, Debug)]
pub enum Arg {
    Expr(Expr),
    Float(f64),
    Int(i64),
    Empty,
}

/// An argument before its operator checks it: a series, or a value as the form or the formula gives it.
#[derive(Clone, Debug)]
pub enum Input {
    Expr(Expr),
    Value(Value),
}

impl Expr {
    /// The field called name; ExprError for a name an expression cannot read.
    pub fn field(name: &str) -> Result<Expr, ExprError> {
        let kind = checked_field(name)?;
        Ok(Expr(Arc::new(Node::Field {
            name: name.to_string(),
            kind,
        })))
    }

    /// The operator name applied to args, each checked against its role, the tree within its limits.
    pub fn op(name: &str, args: Vec<Input>) -> Result<Expr, ExprError> {
        let (name, roles, result) = checked_signature(name, args.len())?;
        let mut checked: Vec<Arg> = Vec::with_capacity(args.len());
        for (i, (&role, value)) in roles.iter().zip(args).enumerate() {
            let arg = argument(name, i, role, value, &checked)?;
            checked.push(arg);
        }
        let (size, depth) = measure(name, &checked)?;
        if period_of(name).is_some()
            && let Some(Arg::Expr(series)) = checked.first()
            && let Some(mut error) = period_fault(name, series)
        {
            error.arg = Some(0);
            error.path.insert(0, 1);
            return Err(error);
        }
        let kind = kind_of(roles, result, &checked);
        Ok(Expr(Arc::new(Node::Op {
            name,
            args: checked,
            kind,
            size,
            depth,
        })))
    }

    /// The stocks of codes, sorted and each once; ExprError unless each is a code such as 600000.SH.
    pub fn codes(codes: &[Value]) -> Result<Expr, ExprError> {
        let mut found = Vec::with_capacity(codes.len());
        for (i, code) in codes.iter().enumerate() {
            match code {
                Value::Str(code) if is_code(code) => found.push(code.clone()),
                _ => {
                    let message = format!("argument {i} of CODES is not a code such as 600000.SH: {}", code.repr());
                    return Err(ExprError::at("not_a_form", message, i));
                }
            }
        }
        if found.is_empty() {
            return Err(ExprError::new("bad_arity", "CODES takes at least one code"));
        }
        found.sort_unstable();
        found.dedup();
        Ok(Expr(Arc::new(Node::Codes(found))))
    }

    pub fn node(&self) -> &Node {
        &self.0
    }

    pub fn kind(&self) -> Kind {
        match self.node() {
            Node::Field { kind, .. } | Node::Op { kind, .. } => *kind,
            Node::Codes(_) => Kind::Bool,
        }
    }

    /// Nodes of the expanded tree.
    pub fn size(&self) -> usize {
        match self.node() {
            Node::Op { size, .. } => *size,
            Node::Field { .. } | Node::Codes(_) => 1,
        }
    }

    pub fn depth(&self) -> usize {
        match self.node() {
            Node::Op { depth, .. } => *depth,
            Node::Field { .. } | Node::Codes(_) => 1,
        }
    }

    /// The operator's name, None for a field or codes.
    pub fn op_name(&self) -> Option<&'static str> {
        match self.node() {
            Node::Op { name, .. } => Some(name),
            Node::Field { .. } | Node::Codes(_) => None,
        }
    }

    /// The arguments of an operator; none for a field or codes.
    pub fn args(&self) -> &[Arg] {
        match self.node() {
            Node::Op { args, .. } => args,
            Node::Field { .. } | Node::Codes(_) => &[],
        }
    }

    /// The canonical form: a field name, or [operator, *arguments].
    pub fn form(&self) -> Value {
        match self.node() {
            Node::Field { name, .. } => Value::Str(name.clone()),
            Node::Op { name, args, .. } => {
                let args = args.iter().map(|arg| match arg {
                    Arg::Expr(expr) => expr.form(),
                    Arg::Float(x) => Value::Float(*x),
                    Arg::Int(n) => Value::Int(*n),
                    Arg::Empty => Value::Null,
                });
                Value::List(std::iter::once(Value::from(*name)).chain(args).collect())
            }
            Node::Codes(codes) => {
                let codes = codes.iter().map(|code| Value::from(code.as_str()));
                Value::List(std::iter::once(Value::from("CODES")).chain(codes).collect())
            }
        }
    }

    /// The canonical form as compact JSON text (json.dumps with separators (",", ":"), ensure_ascii=False): the cache
    /// key and the archived form.
    pub fn key(&self) -> String {
        let mut out = String::new();
        self.write_key(&mut out);
        out
    }

    fn write_key(&self, out: &mut String) {
        match self.node() {
            Node::Field { name, .. } => out.push_str(&quoted(name)),
            Node::Op { name, args, .. } => {
                out.push('[');
                out.push_str(&quoted(name));
                for arg in args {
                    out.push(',');
                    match arg {
                        Arg::Expr(expr) => expr.write_key(out),
                        Arg::Float(x) => out.push_str(&repr_float(*x)),
                        Arg::Int(n) => out.push_str(&n.to_string()),
                        Arg::Empty => out.push_str("null"),
                    }
                }
                out.push(']');
            }
            Node::Codes(codes) => {
                out.push_str("[\"CODES\"");
                for code in codes {
                    out.push(',');
                    out.push_str(&quoted(code));
                }
                out.push(']');
            }
        }
    }
}

impl PartialEq for Expr {
    /// Same canonical form.
    fn eq(&self, other: &Expr) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.key() == other.key()
    }
}

impl fmt::Display for Expr {
    /// repr(expr): a field's name, NAME(args), CODES(n codes).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.node() {
            Node::Field { name, .. } => f.write_str(name),
            Node::Op { name, args, .. } => {
                write!(f, "{name}(")?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    match arg {
                        Arg::Expr(expr) => write!(f, "{expr}")?,
                        Arg::Float(x) => f.write_str(&repr_float(*x))?,
                        Arg::Int(n) => write!(f, "{n}")?,
                        Arg::Empty => f.write_str("None")?,
                    }
                }
                f.write_str(")")
            }
            Node::Codes(codes) => write!(f, "CODES({} codes)", codes.len()),
        }
    }
}

impl Input {
    /// repr of what was given.
    fn repr(&self) -> String {
        match self {
            Input::Expr(expr) => expr.to_string(),
            Input::Value(value) => value.repr(),
        }
    }
}

impl From<Expr> for Input {
    fn from(expr: Expr) -> Input {
        Input::Expr(expr)
    }
}

impl From<f64> for Input {
    fn from(x: f64) -> Input {
        Input::Value(Value::Float(x))
    }
}

/// The expression of a canonical form, built and checked exactly as tree.py builds it: a call's arguments left to
/// right, each before the next, then the call itself; a form deeper than MAX_DEPTH levels stops there. An error
/// inside an argument is located under its index at each call around it.
///
/// tree.py recurses once per level. Here the calls being built wait on a stack of their own: the recursion took 3 KB
/// of a debug build's stack a level, and a Windows thread of 1 MB overflowed before level 257.
pub fn from_form(form: &Value) -> Result<Expr, ExprError> {
    /// A call whose arguments are being built: its name, the arguments left and those built.
    struct Call<'a> {
        name: &'a str,
        todo: std::slice::Iter<'a, Value>,
        done: Vec<Input>,
    }
    let mut calls: Vec<Call> = Vec::new();
    let mut next = form;
    loop {
        // next, built; or its call opened (None)
        let mut built = match next {
            _ if calls.len() >= MAX_DEPTH => Some(Err(ExprError::new(
                "too_deep",
                format!("the form is deeper than {MAX_DEPTH} levels"),
            ))),
            Value::Str(name) => Some(Expr::field(name)),
            Value::List(items) => match items.split_first() {
                Some((Value::Str(name), args)) if name == "CODES" => Some(Expr::codes(args)),
                Some((Value::Str(name), args)) => {
                    calls.push(Call {
                        name,
                        todo: args.iter(),
                        done: Vec::with_capacity(args.len()),
                    });
                    None
                }
                _ => Some(Err(not_a_form(next))),
            },
            _ => Some(Err(not_a_form(next))),
        };
        loop {
            match built.take() {
                Some(Err(mut error)) => {
                    error.path.splice(0..0, calls.iter().map(|call| call.done.len() + 1));
                    return Err(error);
                }
                Some(Ok(expr)) => match calls.last_mut() {
                    None => return Ok(expr),
                    Some(call) => call.done.push(Input::Expr(expr)),
                },
                None => {}
            }
            let call = calls.last_mut().expect("a call is being built");
            match call.todo.next() {
                Some(arg @ (Value::Str(_) | Value::List(_))) => {
                    next = arg;
                    break;
                }
                Some(value) => call.done.push(Input::Value(value.clone())), // an argument that is no form: as it is
                None => {
                    let call = calls.pop().expect("a call is being built");
                    built = Some(Expr::op(call.name, call.done));
                }
            }
        }
    }
}

fn not_a_form(form: &Value) -> ExprError {
    ExprError::new("not_a_form", format!("not an expression form: {}", form.repr()))
}

/// is_code: six ASCII digits, a dot and SH, SZ or BJ.
pub fn is_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.len() == 9
        && bytes[..6].iter().all(u8::is_ascii_digit)
        && bytes[6] == b'.'
        && matches!(&bytes[7..], b"SH" | b"SZ" | b"BJ")
}

fn checked_field(name: &str) -> Result<Kind, ExprError> {
    if DESCRIPTIVE.contains(&name) {
        let message = format!("{name} is a descriptive day status that a later bar can change");
        return Err(ExprError::new("descriptive_field", message).ahead());
    }
    if FUTURE.contains(&name) {
        return Err(future(name));
    }
    if let Some((_, why)) = PLANNED.iter().find(|(planned, _)| *planned == name) {
        return Err(ExprError::new(
            "not_available",
            format!("{name} is not available yet: {why}"),
        ));
    }
    field_kind(name).ok_or_else(|| {
        let fields: Vec<&str> = FIELDS.iter().map(|(field, _)| *field).collect();
        let families: Vec<String> = FAMILIES
            .iter()
            .flat_map(|(family, _, params)| params.iter().map(move |p| format!("{family}@{p}")))
            .collect();
        let message = format!(
            "unknown field {}; fields: {}; families: {}",
            repr_str(name),
            fields.join(", "),
            families.join(", ")
        );
        ExprError::new("unknown_field", message)
    })
}

fn future(name: &str) -> ExprError {
    ExprError::new(
        "future_function",
        format!("{name} is a future function: it reads bars after day t"),
    )
    .ahead()
}

fn checked_signature(name: &str, arity: usize) -> Result<(&'static str, &'static [Role], Returns), ExprError> {
    if FUTURE.contains(&name) {
        return Err(future(name));
    }
    let found = signature(name)
        .ok_or_else(|| ExprError::new("unknown_operator", format!("unknown operator {}", repr_str(name))))?;
    if arity != found.1.len() {
        let message = format!("{name} takes {} arguments, not {arity}", found.1.len());
        return Err(ExprError::new("bad_arity", message));
    }
    Ok(found)
}

/// value checked against its role; before holds the arguments already checked.
fn argument(op: &str, i: usize, role: Role, value: Input, before: &[Arg]) -> Result<Arg, ExprError> {
    match role {
        Role::X => match value {
            Input::Expr(expr) => Ok(Arg::Expr(expr)),
            Input::Value(Value::Null) => Ok(Arg::Empty),
            Input::Value(value) => constant(op, i, &value).map(Arg::Float),
        },
        Role::S => match value {
            Input::Expr(expr) => Ok(Arg::Expr(expr)),
            other => {
                let message = format!("argument {i} of {op} must be a series, not {}", other.repr());
                Err(ExprError::at("needs_series", message, i))
            }
        },
        Role::C => match value {
            Input::Expr(expr) if expr.kind() == Kind::Bool => Ok(Arg::Expr(expr)),
            other => {
                let message = format!(
                    "argument {i} of {op} must be a condition, not the number {}",
                    other.repr()
                );
                Err(ExprError::at("needs_condition", message, i))
            }
        },
        Role::W => {
            let n = match before.last() {
                Some(Arg::Int(n)) => *n,
                _ => unreachable!("a weight follows its count"),
            };
            weight(op, i, &value, n).map(Arg::Int)
        }
        Role::Count(minimum) => count(op, i, &value, minimum).map(Arg::Int),
    }
}

/// A finite number + 0.0 (-0.0 and 0.0 share one canonical form).
fn constant(op: &str, i: usize, value: &Value) -> Result<f64, ExprError> {
    match float_of(value) {
        Some(x) if x.is_finite() => Ok(x + 0.0),
        _ => {
            let message = format!(
                "argument {i} of {op} must be a series, a finite number or None, not {}",
                value.repr()
            );
            Err(ExprError::at("bad_constant", message, i))
        }
    }
}

/// value as a float when it is a number (bool is not), inf for an int beyond floats.
fn float_of(value: &Value) -> Option<f64> {
    match value {
        #[allow(clippy::cast_precision_loss)] // float(int): rounded to the nearest, as Python rounds it
        Value::Int(n) => Some(*n as f64),
        Value::BigInt(digits) => digits.parse().ok(),
        Value::Float(x) => Some(*x),
        _ => None,
    }
}

/// An integer argument: an int, or one beyond i64 by its digits.
enum Integer<'a> {
    Small(i64),
    Big(&'a str),
}

impl Integer<'_> {
    fn negative(&self) -> bool {
        match self {
            Integer::Small(n) => *n < 0,
            Integer::Big(digits) => digits.starts_with('-'),
        }
    }
}

impl fmt::Display for Integer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Integer::Small(n) => write!(f, "{n}"),
            Integer::Big(digits) => f.write_str(digits),
        }
    }
}

/// value as an exact int when it is an int (bool is not).
fn integer(value: &Input) -> Option<Integer<'_>> {
    match value {
        Input::Value(Value::Int(n)) => Some(Integer::Small(*n)),
        Input::Value(Value::BigInt(digits)) => Some(Integer::Big(digits)),
        _ => None,
    }
}

fn count(op: &str, i: usize, value: &Input, minimum: u8) -> Result<i64, ExprError> {
    let Some(n) = integer(value) else {
        let message = format!("argument {i} of {op} must be an integer constant, not {}", value.repr());
        return Err(ExprError::at("needs_integer", message, i));
    };
    if n.negative() {
        let message = format!("{op} with {n} bars would read bars after day t");
        return Err(ExprError::at("negative_window", message, i).ahead());
    }
    match n {
        Integer::Small(n) if n < i64::from(minimum) => {
            let message = format!("argument {i} of {op} must be at least {minimum}, not {n}");
            Err(ExprError::at("out_of_range", message, i))
        }
        Integer::Small(n) if n <= MAX_BARS => Ok(n),
        n => {
            let message = format!("argument {i} of {op} must be at most {MAX_BARS}, not {n}");
            Err(ExprError::at("out_of_range", message, i))
        }
    }
}

fn weight(op: &str, i: usize, value: &Input, n: i64) -> Result<i64, ExprError> {
    let message = || {
        format!(
            "argument {i} of {op} must be an integer constant from 1 to {n}, not {}",
            value.repr()
        )
    };
    match integer(value) {
        Some(Integer::Small(w)) if (1..=n).contains(&w) => Ok(w),
        Some(_) => Err(ExprError::at("out_of_range", message(), i)),
        None => Err(ExprError::at("needs_integer", message(), i)),
    }
}

/// The error of the first node in expr that the period op refuses, depth first, located inside expr: a field its bars
/// do not have, a period of its own, a cross-sectional operator (it ranks within a day's pool, which bars have not).
fn period_fault(op: &str, expr: &Expr) -> Option<ExprError> {
    let bars = || format!("inside {op}: its bars have only prices, volume and amount");
    match expr.node() {
        Node::Field { name, .. } if PERIOD_FIELDS.contains(&name.as_str()) => None,
        Node::Field { name, .. } => Some(ExprError::new(
            "period_field",
            format!("{name} cannot be read {}", bars()),
        )),
        Node::Codes(_) => Some(ExprError::new(
            "period_field",
            format!("CODES cannot be read {}", bars()),
        )),
        Node::Op { name, .. } if period_of(name).is_some() => Some(ExprError::new(
            "period_nested",
            format!("{name} cannot be nested inside {op}"),
        )),
        Node::Op { name, .. } if CROSS_SECTIONAL.contains(name) => {
            let message =
                format!("the cross-sectional {name} cannot be used inside {op}: it ranks within a day's pool");
            Some(ExprError::new("period_cross_section", message))
        }
        Node::Op { args, .. } => args.iter().enumerate().find_map(|(i, arg)| match arg {
            Arg::Expr(child) => period_fault(op, child).map(|mut error| {
                error.path.insert(0, i + 1);
                error
            }),
            _ => None,
        }),
    }
}

/// Size and depth of a node over its series arguments, each within its limit.
fn measure(op: &str, args: &[Arg]) -> Result<(usize, usize), ExprError> {
    let children: Vec<&Expr> = args
        .iter()
        .filter_map(|arg| match arg {
            Arg::Expr(expr) => Some(expr),
            _ => None,
        })
        .collect();
    if children.is_empty() {
        return Err(ExprError::new(
            "needs_series",
            format!("{op} needs at least one series argument"),
        ));
    }
    let size = 1 + children.iter().map(|c| c.size()).sum::<usize>();
    let depth = 1 + children.iter().map(|c| c.depth()).max().unwrap_or(0);
    if size > MAX_NODES {
        return Err(ExprError::new(
            "too_large",
            format!("{op}: the expression would have more than {MAX_NODES} nodes"),
        ));
    }
    if depth > MAX_DEPTH {
        return Err(ExprError::new(
            "too_deep",
            format!("{op}: the expression would be deeper than {MAX_DEPTH} levels"),
        ));
    }
    Ok((size, depth))
}

/// The result kind; SAME is bool when every value or series argument is a condition or None.
fn kind_of(roles: &[Role], result: Returns, args: &[Arg]) -> Kind {
    match result {
        Returns::Num => Kind::Num,
        Returns::Bool => Kind::Bool,
        Returns::Same => {
            let values = roles
                .iter()
                .zip(args)
                .filter(|(role, _)| matches!(role, Role::X | Role::S));
            let all_bool = values.into_iter().all(|(_, arg)| match arg {
                Arg::Empty => true,
                Arg::Expr(expr) => expr.kind() == Kind::Bool,
                Arg::Float(_) | Arg::Int(_) => false,
            });
            if all_bool { Kind::Bool } else { Kind::Num }
        }
    }
}
