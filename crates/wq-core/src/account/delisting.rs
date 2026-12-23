//! What an account does with a holding at the open of its delisting day (wequant/account/delisting.py): write it down,
//! cash it at its last close, or hold it; never earlier than that day, which is only known when it comes.

use std::collections::BTreeMap;

use crate::account::{Execution, Market};
use crate::panel::Delisted;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treatment {
    WriteDown,
    Exit,
    Hold,
}

impl Treatment {
    pub const ALL: [Treatment; 3] = [Treatment::WriteDown, Treatment::Exit, Treatment::Hold];

    pub fn name(self) -> &'static str {
        match self {
            Treatment::WriteDown => "write_down",
            Treatment::Exit => "exit",
            Treatment::Hold => "hold",
        }
    }
}

/// A holding to clear: its column, how, and the share of its last close it returns as cash.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    pub col: usize,
    pub treatment: Treatment,
    pub recovery: f64,
}

/// What becomes of a holding of a delisted stock under execution, and the share of its last close it returns as cash
/// (None when held).
///
/// Without an official date a delisting is written down to zero under every rule but hold: last_date may come long
/// before the official day and may only mark a suspension, so it never turns a holding into cash.
pub fn treatment(delisted: &Delisted, execution: &Execution) -> (Treatment, Option<f64>) {
    let (kind, rule) = (delisted.kind.as_str(), execution.delisting);
    if rule == "hold" || kind == "suspension" {
        return (Treatment::Hold, None);
    }
    if delisted.approximate {
        return (Treatment::WriteDown, Some(0.0));
    }
    if rule == "sell_at_last_close" || (rule == "auto" && kind == "merger") {
        return (Treatment::Exit, Some(1.0));
    }
    (Treatment::WriteDown, Some(execution.failure_recovery))
}

/// By row, the holdings to clear at its open, by column.
pub fn exits(market: &Market<'_>, execution: &Execution) -> BTreeMap<usize, Vec<Exit>> {
    let mut found: BTreeMap<usize, Vec<Exit>> = BTreeMap::new();
    for delisted in &market.delistings {
        let (treatment, Some(recovery)) = treatment(delisted, execution) else {
            continue;
        };
        let row = delisted.day.and_then(|day| market.dates.binary_search(&day).ok());
        if let Some(row) = row {
            found.entry(row).or_default().push(Exit {
                col: delisted.col,
                treatment,
                recovery,
            });
        }
    }
    found
}
