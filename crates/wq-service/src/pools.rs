//! Stock pools (wequant/pools/book.py), read only: the user's named lists of stocks, one file each,
//! <home>/pools/<id>.json. A file that does not read as WeQuant writes it is no pool (app_only::DIFFERENT_ANSWERS).

use std::fs;
use std::path::Path;

use crate::pyjson::{self, PyValue};

/// A named list of stocks, in the user's order.
#[derive(Clone, Debug, PartialEq)]
pub struct StockPool {
    pub id: String,
    pub name: String,
    pub codes: Vec<String>,
    pub created_at: String,
    pub modified_at: String,
}

/// The pool id of the data root home; None without one, or when its file does not read.
pub fn load(home: &Path, id: &str) -> Option<StockPool> {
    let text = String::from_utf8(fs::read(home.join("pools").join(format!("{id}.json"))).ok()?).ok()?;
    let found = pyjson::loads_file(&text);
    let Some(PyValue::Dict(pairs)) = &found else {
        return None;
    };
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let text = |key: &str| match get(key)? {
        PyValue::Str(s) => Some(s.clone()),
        _ => None,
    };
    let codes = match get("codes")? {
        PyValue::List(items) => items.iter().map(|item| match item {
            PyValue::Str(code) => Some(code.clone()),
            _ => None,
        }),
        _ => return None,
    };
    Some(StockPool {
        id: text("id")?,
        name: text("name")?,
        codes: codes.collect::<Option<_>>()?,
        created_at: text("created_at")?,
        modified_at: text("modified_at")?,
    })
}
