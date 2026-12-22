//! Field rules of descriptions (wequant/strategy/checks.py): each returns a field's value checked and normalised, or
//! a SpecError located inside the field. Python reads a field by its annotation first, so a rule sees the value read.

use std::collections::HashSet;

use wq_store::pytext::{repr_float, repr_str};

use crate::expr::{Kind, is_code};
use crate::strategy::errors::{Key, SpecError};
use crate::strategy::form::{Int, Read, Sourced, repr_tuple};

/// A name no condition, group or factor may take: the columns a screen's rows already have.
pub const RESERVED: &[&str] = &[
    "code",
    "date",
    "universe",
    "scored",
    "score",
    "rank",
    "role",
    "weight",
    "targets",
    "backups",
    "formula",
    "listed",
    "bar",
    "pool",
    "index",
    "boards",
    "exclude_st",
    "exclude_delisting",
    "min_list_days",
    "stocks",
    "held",
    "action",
    "sell_kind",
    "sell_step",
    "sell_rank",
    "sell_limit",
    "capped",
    "raw_weight",
];
pub const POOL_BOARDS: &[&str] = &["main", "chinext", "star"];

/// A condition, group or factor name: not empty, not reserved.
pub(crate) fn name(value: String) -> Read<String> {
    if value.is_empty() {
        return Err(SpecError::here("out_of_range", "a name is not empty").into());
    }
    if RESERVED.contains(&value.as_str()) {
        let message = format!("{} is reserved ({})", repr_str(&value), RESERVED.join(", "));
        return Err(SpecError::here("reserved_name", message).into());
    }
    Ok(value)
}

/// One of choices.
pub(crate) fn choice(choices: &[&'static str], value: &str) -> Read<&'static str> {
    choices.iter().copied().find(|c| *c == value).ok_or_else(|| {
        let message = format!("{} is not one of {}", repr_str(value), repr_tuple(choices));
        SpecError::here("not_a_choice", message).into()
    })
}

/// An int at least minimum.
pub(crate) fn count(minimum: i64, value: Int) -> Read<Int> {
    if value < minimum {
        return Err(SpecError::here("out_of_range", format!("{value} is not an int >= {minimum}")).into());
    }
    Ok(value)
}

/// A finite number for which test holds, + 0.0.
pub(crate) fn number_where(value: f64, test: impl Fn(f64) -> bool, what: &str) -> Read<f64> {
    if !value.is_finite() {
        return Err(SpecError::here("out_of_range", format!("{} is not a finite number", repr_float(value))).into());
    }
    if !test(value + 0.0) {
        return Err(SpecError::here("out_of_range", format!("{} is not {what}", repr_float(value))).into());
    }
    Ok(value + 0.0)
}

/// A bool expression.
pub(crate) fn condition(value: Sourced) -> Read<Sourced> {
    if value.expr.kind() != Kind::Bool {
        let message = format!(
            "{} is a {} expression, not a condition",
            value.expr,
            value.expr.kind().name()
        );
        return Err(SpecError::here("needs_condition", message).into());
    }
    Ok(value)
}

/// At least minimum items.
pub(crate) fn at_least<T>(minimum: usize, what: &str, items: Vec<T>) -> Read<Vec<T>> {
    if items.len() < minimum {
        return Err(SpecError::here("out_of_range", format!("needs at least {minimum} of {what}")).into());
    }
    Ok(items)
}

/// A non-empty str.
pub(crate) fn label(value: String) -> Read<String> {
    if value.is_empty() {
        return Err(SpecError::here("wrong_type", "'' is not a non-empty str").into());
    }
    Ok(value)
}

/// Some of POOL_BOARDS, each once, in that order.
pub(crate) fn boards(value: Vec<String>) -> Read<Vec<String>> {
    let mut boards = at_least(1, "boards", value)?;
    for (i, board) in boards.iter().enumerate() {
        let at = |code, message| SpecError::new(code, vec![Key::Index(i)], message);
        if !POOL_BOARDS.contains(&board.as_str()) {
            let message = format!("{} is not one of {}", repr_str(board), repr_tuple(POOL_BOARDS));
            return Err(at("not_a_choice", message).into());
        }
        if boards[..i].contains(board) {
            return Err(at("duplicate_value", format!("{} is given twice", repr_str(board))).into());
        }
    }
    boards.sort_by_key(|board| POOL_BOARDS.iter().position(|b| b == board));
    Ok(boards)
}

/// At least one code such as 600000.SH, each once, in the order given.
pub(crate) fn codes(value: Vec<String>) -> Read<Vec<String>> {
    let codes = at_least(1, "codes", value)?;
    let mut seen = HashSet::new();
    for (i, code) in codes.iter().enumerate() {
        let at = |code, message| SpecError::new(code, vec![Key::Index(i)], message);
        if !is_code(code) {
            return Err(at(
                "wrong_type",
                format!("{} is not a code such as 600000.SH", repr_str(code)),
            )
            .into());
        }
        if !seen.insert(code) {
            return Err(at("duplicate_value", format!("{} is given twice", repr_str(code))).into());
        }
    }
    Ok(codes)
}
