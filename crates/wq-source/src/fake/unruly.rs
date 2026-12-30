//! A server that goes wrong again and again, the same way in each run: which of its requests, and how, follows from a
//! seed.

use super::{Action, mix};
use crate::query::Query;

/// One request in so many goes wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unruly {
    pub seed: u64,
    pub one_in: u64,
}

/// What a request that goes wrong gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Turn {
    Fails(Action),
    /// An answer that looks well and lacks rows.
    Lacks(Lack),
}

/// The rows an answer lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lack {
    Nothing,
    All,
    /// Two of three.
    Most,
}

impl Lack {
    pub fn left(self, rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
        match self {
            Lack::Nothing => rows,
            Lack::All => Vec::new(),
            Lack::Most => rows.into_iter().step_by(3).collect(),
        }
    }
}

impl Unruly {
    /// What the n-th request gets, if it goes wrong; asked is its query, None for a login or a logout. Rows are
    /// missing only where WeQuant can tell: of a stock's or an index's days, and of a day's stocks.
    pub(super) fn turn(self, n: usize, asked: Option<&Query>) -> Option<Turn> {
        let draw = |salt: &str| mix(&[&self.seed.to_string(), &n.to_string(), salt]);
        if !draw("whether").is_multiple_of(self.one_in) {
            return None;
        }
        let error = |code: &str, message: &str| Action::Error {
            code: code.into(),
            message: message.into(),
        };
        let lacking = matches!(
            asked,
            Some(Query::HistoryKDataPlus { .. } | Query::DailyHistoryKAStock { .. })
        );
        Some(match draw("how") % if lacking { 9 } else { 6 } {
            0 => Turn::Fails(Action::Close),
            1 => Turn::Fails(Action::CloseMidReply),
            2 => Turn::Fails(Action::Stall),
            3 => Turn::Fails(Action::CorruptZlib),
            4 => Turn::Fails(error("10005001", "系统级别错误")),
            5 if asked.is_some() => Turn::Fails(Action::Kick),
            5 => Turn::Fails(error("10002001", "网络接收错误")),
            6 => Turn::Lacks(Lack::All),
            _ => Turn::Lacks(Lack::Most),
        })
    }
}
