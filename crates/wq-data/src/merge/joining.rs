//! The history of new members a version still lacks. An update brings a stock the data scope picks from now on the new
//! days alone; those before them are a merge of their own ([`Histories::joining`](super::Histories::joining)), fetched
//! once the update is committed. Until that merge is committed too the version's source says so, and an update cut
//! short in between leaves no gap: the next one finds the mark.

use std::collections::HashMap;

use serde_json::Value;
use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::scope::Layer;
use wq_store::version::VersionDoc;

use super::members::Span;
use super::scope::{due, owed};

/// In a version's source: the last of its days on which every stock then picked had its history. The stocks picked
/// since then may lack theirs.
const KEY: &str = "joining_since";

/// The day a version's mark names; None: every stock has its history.
pub fn joining_since(version: &VersionDoc) -> Option<i32> {
    parse_iso(version.source.get(KEY)?.as_str()?)
}

/// What a version holds after a merge, as far as it tells which stock lacks a day.
pub(super) struct Held<'a> {
    pub layers: &'a [Layer],
    pub members: &'a [Span],
    pub basic: Option<&'a Table>,
    pub axis: &'a [String],
    pub bar_rows: &'a [Vec<usize>],
    pub calendar: &'a [i32],
}

/// Mark source, the new version's, if a stock picked since the day given lacks days before its first bar.
pub(super) fn mark(source: &mut Value, since: i32, held: &Held) {
    let (none, last) = (Table::default(), *held.calendar.last().expect("a version has days"));
    let basic = held.basic.unwrap_or(&none);
    let on = |day| due(held.layers, day, basic, held.members);
    let first_bars = held.axis.iter().zip(held.bar_rows);
    let bars: HashMap<&str, i32> = first_bars
        .filter_map(|(code, rows)| Some((code.as_str(), held.calendar[*rows.first()?])))
        .collect();
    let lacking = owed(
        (&on(since), &on(last)),
        |code| bars.get(code).copied(),
        held.calendar,
        basic,
    );
    if !lacking.is_empty() {
        carry(source, Some(since));
    }
}

/// The mark of the version merged into, for one that changes none of its members and first bars.
pub(super) fn carry(source: &mut Value, since: Option<i32>) {
    if let Some(since) = since {
        source[KEY] = iso(since).into();
    }
}
