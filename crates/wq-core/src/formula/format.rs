//! An expression tree written as formula text, without variables (wequant/formula/format.py, S4.1): reading the text
//! with its period gives the same tree back.

use wq_store::pytext::repr_float;

use super::names::{FAMILY_FUNCTIONS, FIELD_NAMES, Reads};
use crate::expr::vocab::period_of;
use crate::expr::{Arg, Expr, Node};

/// The binary operators and how tightly each binds.
const INFIX: &[(&str, &str, u8)] = &[
    ("ADD", "+", 4),
    ("SUB", "-", 4),
    ("MUL", "*", 5),
    ("DIV", "/", 5),
    ("GT", ">", 3),
    ("GE", ">=", 3),
    ("LT", "<", 3),
    ("LE", "<=", 3),
    ("EQ", "=", 3),
    ("AND", "AND", 2),
    ("OR", "OR", 1),
];

/// The message of a tree that has no text.
pub const EMPTY_ARGUMENT: &str = "a tree with an empty argument has no formula text";

/// (text, period): a WEEK or MONTH at the root becomes the period, the rest the text; Err(EMPTY_ARGUMENT) for a tree
/// with an empty argument.
pub fn format_formula(expr: &Expr) -> Result<(String, &'static str), &'static str> {
    if let Some(period) = expr.op_name().and_then(period_of) {
        return Ok((text(&expr.args()[0], 0)?, period));
    }
    Ok((tree_text(expr, 0)?, "day"))
}

/// The text of the formula name that reads expr: its first name, so the long one wins over C, O, H, L.
fn name_of(expr: &Expr) -> Option<&'static str> {
    let reads = match expr.node() {
        Node::Field { name, .. } => FIELD_NAMES
            .iter()
            .find(|(_, r)| matches!(r, Reads::Field(field) if field == name))
            .map(|&(_, r)| r)?,
        Node::Op { name: "DIV", args, .. } => match args.as_slice() {
            [Arg::Expr(volume), Arg::Float(lot)] if *lot == super::names::LOT && is_field(volume, "volume") => {
                Reads::Lots
            }
            _ => return None,
        },
        _ => return None,
    };
    FIELD_NAMES.iter().find(|(_, r)| *r == reads).map(|&(name, _)| name)
}

fn is_field(expr: &Expr, field: &str) -> bool {
    matches!(expr.node(), Node::Field { name, .. } if name == field)
}

/// An argument's text: a tree's, or a number's.
fn text(arg: &Arg, floor: u8) -> Result<String, &'static str> {
    match arg {
        Arg::Expr(expr) => tree_text(expr, floor),
        Arg::Int(n) => Ok(n.to_string()),
        Arg::Float(x) => Ok(number(*x)),
        Arg::Empty => Err(EMPTY_ARGUMENT),
    }
}

/// The numbers that format_formula writes, in its order: each argument with its place in every operator around it, from
/// expr's own on.
pub fn written_numbers(expr: &Expr) -> Vec<(Vec<usize>, &Arg)> {
    if name_of(expr).is_some() {
        return Vec::new(); // the number is part of what the name reads
    }
    let is_sign = matches!(expr.node(), Node::Op { name: "SUB", args, .. }
        if matches!(args.as_slice(), [Arg::Float(zero), Arg::Expr(_)] if *zero == 0.0));
    let mut found = Vec::new();
    for (k, arg) in expr.args().iter().enumerate().skip(usize::from(is_sign)) {
        match arg {
            Arg::Expr(inner) => {
                let inner = written_numbers(inner).into_iter();
                found.extend(inner.map(|(at, number)| ([vec![k], at].concat(), number)));
            }
            Arg::Int(_) | Arg::Float(_) => found.push((vec![k], arg)),
            Arg::Empty => {}
        }
    }
    found
}

/// A float as the formula writes it: an integer below 1e15 without its point, else repr.
fn number(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        #[allow(clippy::cast_possible_truncation)] // an integer below 1e15
        return (x as i64).to_string();
    }
    repr_float(x)
}

/// A node's text, in parentheses when its operator binds looser than floor requires.
fn tree_text(expr: &Expr, floor: u8) -> Result<String, &'static str> {
    if let Some(name) = name_of(expr) {
        return Ok(name.to_string());
    }
    let (name, args) = match expr.node() {
        Node::Field { name, .. } => {
            return Ok(match name.split_once('@') {
                Some((family, param)) => {
                    let function = FAMILY_FUNCTIONS
                        .iter()
                        .find(|(_, f)| *f == family)
                        .map_or("", |&(n, _)| n);
                    format!("{function}('{param}')")
                }
                None => name.to_uppercase(),
            });
        }
        Node::Codes(codes) => {
            let quoted: Vec<String> = codes.iter().map(|code| format!("'{code}'")).collect();
            return Ok(format!("CODES({})", quoted.join(", ")));
        }
        Node::Op { name, args, .. } => (*name, args.as_slice()),
    };
    match (name, args) {
        ("SUB", [Arg::Float(zero), Arg::Expr(operand)]) if *zero == 0.0 => {
            Ok(wrap(format!("-{}", tree_text(operand, 6)?), 6, floor))
        }
        ("NOT", [operand]) => Ok(wrap(format!("NOT {}", text(operand, 6)?), 6, floor)),
        _ => match INFIX.iter().find(|(op, _, _)| *op == name) {
            Some(&(_, symbol, power)) => {
                let (left, right) = (text(&args[0], power)?, text(&args[1], power + 1)?); // left-associative
                Ok(wrap(format!("{left} {symbol} {right}"), power, floor))
            }
            None => {
                let texts = args.iter().map(|arg| text(arg, 0)).collect::<Result<Vec<_>, _>>()?;
                Ok(format!("{name}({})", texts.join(", ")))
            }
        },
    }
}

fn wrap(text: String, power: u8, floor: u8) -> String {
    if power < floor { format!("({text})") } else { text }
}
