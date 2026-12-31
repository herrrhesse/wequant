//! One merge of BaoStock's raw answers into a version of the App's data directory, the limit check after it, in one
//! commit. A row's or a stock's problem is skipped or flagged with a data_issues row (flags); only an input unusable as
//! a whole stops it (Stop).

mod ahead;
mod audit;
pub(crate) mod codes;
mod days;
mod detect;
mod error;
pub(crate) mod factors;
pub mod flags;
mod grid;
mod histories;
mod history;
pub(crate) mod indexes;
mod issues;
mod joining;
mod lacking;
mod late;
mod limit;
pub(crate) mod members;
pub(crate) mod names;
pub(crate) mod own;
mod preclose;
mod rederive;
mod refill;
mod scope;
mod securities;
mod shares;
pub(crate) mod snapshot;
#[cfg(test)]
mod tests;
mod years;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use serde_json::json;
use wq_rules::limits::LIMITS_FORMAT;
use wq_rules::{DELISTING_TOML, RULES_TOML};
use wq_source::Table;
use wq_store::date::iso;
use wq_store::delistings;
use wq_store::fields::{self, NA_I32, UNKNOWN};
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;
use wq_store::scope::{DataScope, Layer, held};
use wq_store::version::Reason;
use wq_store::{Matrix, Security, Store, TableData, VersionMeta, Writer, sha256_hex};

use crate::derive::inputs::{issue_cells, listed, not_joined};
use crate::derive::overrides::Loaded;
use crate::{Derived, Inputs, derive};
use audit::{STATE, Version};
pub(crate) use factors::Factors;
use factors::{Around, Published};
use grid::{Cells as _, Onto};
use issues::day;
pub(crate) use issues::issue;
use own::Seam;
use scope::Kept;
use securities::Spans;

pub use ahead::{Ahead, ahead};
pub(crate) use codes::{from_baostock, is_beijing, to_baostock};
pub(crate) use detect::paid;
pub use error::{MergeError, Result, Stop};
pub use factors::Loss;
pub(crate) use factors::check_factors;
pub use flags::{Check, KINDS};
pub(crate) use grid::Grids;
pub use histories::{Changes, Histories, HistoryInput, first_stocks};
pub(crate) use history::{FIELDS as HISTORY_FIELDS, check_history};
pub(crate) use indexes::FIELDS as INDEX_FIELDS;
pub use joining::joining_since;
pub use lacking::{Lacking, absent, after as lacking_after, days_with_rows, empty_days, gaps_of, lacking};
pub use late::{Gaps, Late, gaps};
pub use members::{MEMBERS_SINCE, days_to_ask};
pub use own::{is_the_users, own_until};
pub use rederive::{is_current, rederive};
pub use refill::Refill;
pub use scope::Wanted;
pub use shares::{Share, is_held, shares};
pub(crate) use snapshot::Bar;
pub use snapshot::Day;

/// The raw answers a merge reads, as wq-source gives them.
#[derive(Debug, Clone, Default)]
pub struct RawInput {
    /// The BaoStock client version: the merge's rows carry baostock@client.
    pub client: String,
    /// query_daily_history_k_AStock of each day to merge, read.
    pub snapshots: BTreeMap<i32, Day>,
    /// Instead of the snapshots, query_history_k_data_plus of every stock of a scope that is a list, by its code. No
    /// stock may have a row on some day then.
    pub histories: BTreeMap<String, Table>,
    /// query_daily_adjust_factor of each day fetched.
    pub daily_factors: BTreeMap<i32, Table>,
    /// query_adjust_factor of each factor code, by its code (600000.SH).
    pub factors: BTreeMap<String, Table>,
    /// query_stock_basic, when fetched: names, listing and delisting dates.
    pub stock_basic: Option<Table>,
    /// query_history_k_data_plus of each index over the days, by its code (000300.SH).
    pub index_bars: BTreeMap<String, Table>,
    /// Each index's member lists, by its code and the day each is as of ([`days_to_ask`]).
    pub members: BTreeMap<String, BTreeMap<i32, Table>>,
}

/// What to merge: the days, and the codes whose factors are rebuilt from BaoStock's.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub days: Vec<i32>,
    pub factor_codes: Vec<String>,
}

/// Everything one merge writes, computed from a version and the raw answers.
pub struct Plan {
    /// The version merged into; 0 for a first build.
    base: u64,
    /// The data scope of a first build; None: the base version's, whose stocks a merge into it keeps.
    scope: Option<DataScope>,
    /// Why the version is made and where its data came from (versions/<id>.json's reason and source).
    reason: Reason,
    record: serde_json::Value,
    calendar: Vec<i32>,
    axis: Vec<String>,
    securities: Vec<Option<Security>>,
    grids: Grids,
    derived: Derived,
    factors: Factors,
    index_bars: indexes::Bars,
    members: Vec<members::Span>,
    /// The digest of the overrides file the delisting kinds were derived with.
    overrides: Option<String>,
    issues: Vec<Issue>,
    /// The merge's data_issues rows by kind, but those the version had; all of the adjustment and the limit checks'.
    pub added: BTreeMap<String, usize>,
}

/// The merge of raw into store's version, of the stocks its data scope holds; reads only.
pub fn plan(store: &Store, mut raw: RawInput, params: &Params) -> Result<Plan> {
    store.check_sources()?;
    let source = source(&raw.client);
    let overrides = Loaded::read(store.root()).map_err(|e| Stop::Overrides { problem: e.0 })?;
    let days = days::check(store.calendar(), &params.days)?;
    let mut snapshots = rows_of(&mut raw, &days, &source)?;
    let raw = &raw;
    check_fields(raw.stock_basic.as_ref(), &raw.index_bars, lists(&raw.members))?;
    let mut base = Base::of(store)?;
    let members = member_spans(store, &base.issues, raw, (&days, &source))?;
    let last_day = *days.last().expect("days to merge");
    let published = Published {
        own: &raw.factors,
        daily: &raw.daily_factors,
    };
    let mut seam = Seam::of(store)?;
    if let Some(seam) = &mut seam {
        if let Some(basic) = &raw.stock_basic {
            seam.look_up(basic, &snapshots)?;
        }
        seam.compare(&days, &snapshots, published)?;
    }
    let kept = Kept::of(store, &members.spans, last_day, seam.as_ref())?;
    snapshots.iter_mut().for_each(|snapshot| kept.cut(snapshot));
    let (calendar, moved) = days::merged(store.calendar(), &days);
    let rows: Vec<usize> = days
        .iter()
        .map(|d| calendar.binary_search(d).expect("a merged day"))
        .collect();
    let axis = axis(store.codes(), &days, &snapshots);
    let onto = Onto {
        rows: &moved,
        calendar: &calendar,
        cols: axis.len(),
    };
    let mut grids = Grids::read(store, onto)?;
    let column: HashMap<&str, usize> = axis.iter().enumerate().map(|(c, code)| (code.as_str(), c)).collect();
    let mut dropped: HashSet<(&str, i32)> = HashSet::new(); // (code, day) of bars a merge rule dropped
    for ((&row, &day), snapshot) in rows.iter().zip(&days).zip(&snapshots) {
        for r in &snapshot.rows {
            if let (Some(bar), Some(&col)) = (&r.bar, column.get(r.code.as_str())) {
                grids.put_bar(row, col, bar);
            }
            if r.dropped {
                dropped.insert((r.code.as_str(), day));
            }
        }
    }
    let spans = spans(&grids, &axis);
    let mut record: Vec<Issue> = snapshots.iter().flat_map(|s| s.issues.iter().cloned()).collect();
    record.extend(statuses(
        &mut grids,
        &axis,
        &calendar,
        &spans,
        (&rows, &days, &snapshots),
        &dropped,
        &source,
    ));
    let base_securities = store.securities()?;
    let (mut securities, removed) = securities::securities(base_securities, &axis, &spans, &calendar, &source);
    record.extend(removed);
    let bar_rows: Vec<Vec<usize>> = (0..axis.len()).map(|col| grids.bar_rows(col).collect()).collect();
    let own = seam
        .as_ref()
        .map(|seam| seam.ends(&axis, &calendar, &bar_rows))
        .unwrap_or_default();
    let around = Around {
        axis: &axis,
        spans: &spans,
        calendar: &calendar,
        bar_rows: &bar_rows,
        own: &own,
    };
    let base_factors = stored_factors(store, axis.len())?;
    let factor_codes: Vec<String> = params.factor_codes.iter().filter(|c| kept.has(c)).cloned().collect();
    let (factors, factor_issues) = factors::merge(&base_factors, published, &factor_codes, &around, last_day, &source)?;
    record.extend(factor_issues);
    if let Some(seam) = &seam {
        record.extend(seam.issues(store, &source)?);
    }
    if let Some(basic) = &raw.stock_basic {
        record.extend(names::apply(&mut securities, &axis, basic, last_day, &source));
    }
    let index_bars_before = indexes::stored(store)?;
    let (index_bars, index_issues) = index_bars(&index_bars_before, raw, (store.calendar(), &days), &source);
    record.extend(index_issues.into_iter().chain(members.issues));
    let merged_row = |row: usize, _: usize| rows.binary_search(&row).is_ok();
    preclose::derive(
        &mut grids,
        &merged_row,
        &bar_rows,
        &factors,
        &listed_events(raw, &column),
        &calendar,
    );
    record.extend(flags(&snapshots, &days, &rows, &bar_rows, &column, &grids, &source));
    let dropped = cells(&dropped, &column, &calendar);
    let iso_days: Vec<String> = days.iter().map(|&d| iso(d)).collect();
    let reason = Reason {
        code: "daily_update".into(),
        params: json!({ "days": days.len() }),
    };
    let mut meta = json!({ "kind": "baostock", "source": source, "base_version": store.id(), "days": iso_days });
    let held = joining::Held {
        layers: &layers_of(store)?,
        members: &members.spans,
        basic: raw.stock_basic.as_ref(),
        axis: &axis,
        bar_rows: &bar_rows,
        calendar: &calendar,
    };
    let since = joining_since(store.doc()).map_or(members.before, |since| since.min(members.before));
    joining::mark(&mut meta, since, &held);
    let merged = Merged {
        calendar,
        axis,
        securities,
        grids,
        factors,
        bar_rows,
        index_bars,
        members: members.spans,
        overrides,
    };
    base.issues.retain(|issue| {
        !members.gone.contains(issue) && !indexes::is_filled(issue, &index_bars_before, &merged.index_bars)
    });
    let written = Written {
        rows: &rows,
        ranges: None,
        dropped: &dropped,
    };
    conclude(base, merged, record, written, Some(&source), (reason, meta))
}

/// The cells a merge wrote: its calendar rows, of each column only those in its range (None: all), and those among
/// them whose bar a rule dropped.
pub(crate) struct Written<'a> {
    pub rows: &'a [usize],
    pub ranges: Option<&'a [Range<usize>]>,
    pub dropped: &'a HashSet<(usize, usize)>,
}

impl Written<'_> {
    /// Whether the merge wrote column col on row, one of its rows.
    fn has(&self, row: usize, col: usize) -> bool {
        self.ranges.is_none_or(|ranges| ranges[col].contains(&row))
    }
}

/// What the merge's end reads of the version merged into.
pub(crate) struct Base {
    pub id: u64,
    pub issues: Vec<Issue>,
    pub own_until: Option<i32>,
    pub lacking: Vec<Lacking>,
}

impl Base {
    fn of(store: &Store) -> Result<Base> {
        Ok(Base {
            id: store.id(),
            issues: store.issues()?,
            own_until: own_until(store.doc()),
            lacking: lacking(store)?,
        })
    }

    /// Nothing: a first build's.
    fn none() -> Base {
        Base {
            id: 0,
            issues: Vec::new(),
            own_until: None,
            lacking: Vec::new(),
        }
    }
}

/// A merge's version before its checks: what every merge path hands to [`conclude`].
pub(crate) struct Merged {
    pub calendar: Vec<i32>,
    pub axis: Vec<String>,
    pub securities: Vec<Option<Security>>,
    pub grids: Grids,
    pub factors: Factors,
    pub bar_rows: Vec<Vec<usize>>,
    pub index_bars: indexes::Bars,
    pub members: Vec<members::Span>,
    /// The overrides file the delisting kinds are derived with.
    pub overrides: Loaded,
}

/// The plan of a merged version: the adjustment checks recomputed over every bar, the status conflicts of the rows
/// written (save the cells whose bar a rule dropped), the version's issues with record's, then the derived fields
/// and the limit check. Without a source (a rederive: the stored data again) no check runs and the stored adjustment
/// rows stay.
pub(crate) fn conclude(
    base: Base,
    merged: Merged,
    mut record: Vec<Issue>,
    written: Written,
    source: Option<&str>,
    (reason, mut meta): (Reason, serde_json::Value),
) -> Result<Plan> {
    own::carry(&mut meta, base.own_until);
    lacking::mark(&mut meta, &base.lacking);
    let Merged {
        calendar,
        axis,
        mut securities,
        mut grids,
        factors,
        bar_rows,
        index_bars,
        members,
        overrides,
    } = merged;
    let version = Version {
        calendar: &calendar,
        axis: &axis,
        grids: &grids,
        factors: &factors,
        bar_rows: &bar_rows,
    };
    let state = source.map(|source| audit::adjustment(&version, source));
    if let Some(source) = source {
        record.extend(audit::status_conflicts(&version, &written, source));
    }
    let days: HashMap<String, usize> = written.rows.iter().map(|&r| (iso(calendar[r]), r)).collect();
    let column: HashMap<&str, usize> = axis.iter().enumerate().map(|(c, code)| (code.as_str(), c)).collect();
    let rewritten = |i: &Issue| {
        days.get(&i.date).is_some_and(|&row| {
            let col = column.get(i.code.as_str());
            col.is_some_and(|&col| written.has(row, col))
        })
    };
    let known: HashSet<_> = base.issues.iter().map(Issue::key).collect();
    let new = record.iter().filter(|issue| !known.contains(&issue.key()));
    let new: Vec<String> = new.map(|issue| issue.kind.clone()).collect();
    let mut issues = assembled(base.issues, &record, state.as_deref(), &rewritten);
    let (derived, breaches) = derived(&mut grids, (&calendar, &axis), &securities, &issues, &overrides)?;
    let version = Version {
        calendar: &calendar,
        axis: &axis,
        grids: &grids,
        factors: &factors,
        bar_rows: &bar_rows,
    };
    let limits = limit::rows(&version, &breaches);
    let mut added = BTreeMap::new();
    let again = state.iter().flatten().chain(&limits);
    for kind in new.into_iter().chain(again.map(|issue| issue.kind.clone())) {
        *added.entry(kind).or_default() += 1;
    }
    issues.extend(limits);
    issues.sort_by(|a, b| a.key().cmp(&b.key()));
    for (col, security) in securities.iter_mut().enumerate() {
        if let Some(security) = security {
            security.delisting_days = derived.delisting_days[col];
            security.list_days_bound = derived.list_days_bound[col];
            security.delisting = derived.delistings[col].clone();
        }
    }
    Ok(Plan {
        base: base.id,
        scope: None,
        reason,
        record: meta,
        calendar,
        axis,
        securities,
        grids,
        derived,
        factors,
        index_bars,
        members,
        overrides: overrides.digest,
        issues,
        added,
    })
}

/// Commit the plan as a new version of root; Stop::StalePlan when root's current version is no longer the plan's base.
pub fn commit(root: &Path, plan: Plan, created_at: Option<String>) -> Result<u64> {
    write(Writer::begin(root)?, plan, created_at, || Some(()))
}

/// [`commit`] with a writer begun: ready is asked once every data file is written, and what it gives is kept until the
/// version is committed; None stops the write (Error::Stopped).
pub(crate) fn write<T>(
    mut writer: Writer,
    plan: Plan,
    created_at: Option<String>,
    ready: impl FnOnce() -> Option<T>,
) -> Result<u64> {
    let current = writer.base().map_or(0, |doc| doc.id);
    if current != plan.base {
        return Err(Stop::StalePlan {
            planned: plan.base,
            current,
        }
        .into());
    }
    writer.put_calendar(&plan.calendar)?;
    writer.put_codes(&plan.axis)?;
    writer.put_securities(&plan.securities)?;
    let (g, d) = (&plan.grids, &plan.derived);
    writer.put_years("open", &g.open.parts())?;
    for (name, grid) in [("high", &g.high), ("low", &g.low), ("close", &g.close)] {
        writer.put_field(name, grid)?;
    }
    writer.put_field("preclose", &g.preclose)?;
    writer.put_field("preclose_source", &g.preclose_source)?;
    writer.put_years("volume", &g.volume.parts())?;
    writer.put_years("amount", &g.amount.parts())?;
    writer.put_years("turn", &g.turn.parts())?;
    writer.put_field("tradestatus", &g.tradestatus)?;
    writer.put_field("st", &g.st)?;
    writer.put_field("status", &d.status)?;
    writer.put_field("list_days", &d.list_days)?;
    writer.put_field("delisting", &d.delisting)?;
    writer.put_field("limit_state", &d.limit_state)?;
    writer.put_field("limit_up", &d.limit_up)?;
    writer.put_field("limit_down", &d.limit_down)?;
    writer.put_table(fields::FACTORS.role, &factor_table(&plan.factors, &plan.securities)?)?;
    writer.put_table(fields::MEMBERS.role, &members::table(&plan.members)?)?;
    writer.put_table(fields::INDEX_BARS.role, &indexes::table(&plan.index_bars)?)?;
    writer.put_issues(&plan.issues)?;
    let meta = VersionMeta {
        reason: plan.reason,
        source: plan.record,
        derived: derived_with(plan.overrides.as_deref()),
        scope: plan.scope,
        created_at,
    };
    let _ready = ready().ok_or(wq_store::Error::Stopped)?;
    Ok(writer.commit(meta)?)
}

/// What the rows of an answer to this client carry.
fn source(client: &str) -> String {
    format!("baostock@{client}")
}

/// What this program's derived fields are computed with; overrides is the digest of the overrides file.
fn derived_with(overrides: Option<&str>) -> serde_json::Value {
    json!({
        "rules": sha256_hex(RULES_TOML.as_bytes()),
        "limits_format": LIMITS_FORMAT,
        "delisting_toml": sha256_hex(DELISTING_TOML.as_bytes()),
        delistings::DIGEST_KEY: overrides,
    })
}

/// The rows of each day, taken out of raw where it has them by day.
fn rows_of(raw: &mut RawInput, days: &[i32], source: &str) -> std::result::Result<Vec<Day>, Stop> {
    if raw.histories.is_empty() {
        let take = |&day: &i32| raw.snapshots.remove(&day).ok_or(Stop::SnapshotMissing { day });
        return days.iter().map(take).collect();
    }
    let mut found: Vec<Day> = days.iter().map(|_| Day::default()).collect();
    for (code, table) in &raw.histories {
        let history = history::read(code, days, table, source)?;
        for (at, row) in history.days {
            found[at].rows.extend(row);
        }
        found[0].issues.extend(history.issues);
    }
    Ok(found)
}

/// The day from which on a store's data scope owes each stock its bars; not the user's own stocks.
pub(crate) fn owed_since(store: &Store, basic: &Table) -> Result<HashMap<String, i32>> {
    let last = store.calendar()[store.calendar().len() - 1];
    let mut owed = scope::due(&layers_of(store)?, last, basic, &members::stored(store)?);
    if let Some(until) = own_until(store.doc()) {
        let bars = own::first_bars(store)?;
        owed.retain(|code, _| bars.get(code).is_none_or(|&first| first > until));
    }
    Ok(owed)
}

fn layers_of(store: &Store) -> wq_store::Result<Vec<Layer>> {
    held(store.doc()).map_err(wq_store::Error::Invalid)
}

/// The code axis after the merge: the version's, then each new stock with a bar, by its first day and code.
fn axis(base: &[String], days: &[i32], snapshots: &[Day]) -> Vec<String> {
    let known: HashSet<&str> = base.iter().map(String::as_str).collect();
    let mut first: BTreeMap<&str, i32> = BTreeMap::new();
    for (&day, snapshot) in days.iter().zip(snapshots) {
        for row in snapshot
            .rows
            .iter()
            .filter(|r| r.bar.is_some() && !known.contains(r.code.as_str()))
        {
            first.entry(row.code.as_str()).or_insert(day);
        }
    }
    let mut new: Vec<(i32, &str)> = first.into_iter().map(|(code, day)| (day, code)).collect();
    new.sort_unstable();
    base.iter()
        .cloned()
        .chain(new.into_iter().map(|(_, code)| code.to_string()))
        .collect()
}

/// Each SH/SZ column's first and last bar row.
fn spans(grids: &Grids, axis: &[String]) -> Spans {
    let span = |col: usize| {
        let mut rows = grids.bar_rows(col);
        let first = rows.next()?;
        Some((first, rows.last().unwrap_or(first)))
    };
    (0..axis.len())
        .map(|col| if codes::is_beijing(&axis[col]) { None } else { span(col) })
        .collect()
}

/// Write the merged days' status rows, and drop every status row, merged or stored, before its code's first bar
/// (all of a code without a span), each with a before_first_bar row unless a merge rule dropped that day's bar.
fn statuses(
    grids: &mut Grids,
    axis: &[String],
    calendar: &[i32],
    spans: &Spans,
    merged: (&[usize], &[i32], &[Day]),
    dropped: &HashSet<(&str, i32)>,
    source: &str,
) -> Vec<Issue> {
    let column: HashMap<&str, usize> = axis.iter().enumerate().map(|(c, code)| (code.as_str(), c)).collect();
    let first_day = |col: Option<usize>| col.and_then(|c| spans[c]).map(|(first, _)| first);
    let mut issues = Vec::new();
    let (rows, days, snapshots) = merged;
    for ((&row, &day), snapshot) in rows.iter().zip(days).zip(snapshots) {
        for r in snapshot.rows.iter().filter(|r| r.status.is_some()) {
            let status = r.status.expect("a status row");
            let col = column.get(r.code.as_str()).copied();
            match (col, first_day(col)) {
                (Some(col), Some(first)) if row >= first => grids.put_status(row, col, status),
                (_, first) if !dropped.contains(&(r.code.as_str(), day)) => {
                    issues.push(before_first_bar(
                        &r.code,
                        day,
                        day_of(calendar, first),
                        status.tradestatus,
                        source,
                    ));
                }
                _ => {}
            }
        }
    }
    issues.extend(clear_early(grids, axis, calendar, spans, &HashSet::new(), source));
    issues
}

/// Drop the grids' status rows before their code's first bar (all of a code without a span), each with a
/// before_first_bar row unless a merge rule dropped that cell's bar.
fn clear_early(
    grids: &mut Grids,
    axis: &[String],
    calendar: &[i32],
    spans: &Spans,
    dropped: &HashSet<(usize, usize)>,
    source: &str,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (col, code) in axis.iter().enumerate() {
        let first = spans[col].map(|(first, _)| first);
        if first.is_none() && is_beijing(code) {
            continue;
        }
        for (row, &day) in calendar.iter().enumerate().take(first.unwrap_or(calendar.len())) {
            let Some(tradestatus) = grids.status(row, col) else {
                continue;
            };
            grids.clear_status(row, col);
            if !dropped.contains(&(row, col)) {
                issues.push(before_first_bar(
                    code,
                    day,
                    day_of(calendar, first),
                    tradestatus,
                    source,
                ));
            }
        }
    }
    issues
}

/// The kind of a status row before its code's first bar: BaoStock has a row of that day, and the version none.
pub(crate) const BEFORE_FIRST_BAR: &str = "before_first_bar";

/// The row of a status before its code's first bar, first the day of that bar.
fn before_first_bar(code: &str, day: i32, first: Json, tradestatus: i8, source: &str) -> Issue {
    let detail = dumps(&[("first_date", first), ("tradestatus", Json::Int(tradestatus.into()))]);
    let action = "status_dropped";
    issue(
        "daily_status",
        code,
        day,
        BEFORE_FIRST_BAR,
        action,
        Some(detail),
        source,
    )
}

fn day_of(calendar: &[i32], row: Option<usize>) -> Json {
    day(row.map(|r| calendar[r]))
}

/// The version's meta/factors, per column of an axis cols long.
fn stored_factors(store: &Store, cols: usize) -> Result<Factors> {
    let table = store.table(fields::FACTORS.role)?;
    let mut factors: Factors = vec![Vec::new(); cols];
    let (col, ex_date, factor) = (
        table.column::<u32>("col")?,
        table.column::<i32>("ex_date")?,
        table.column::<f64>("factor")?,
    );
    for i in 0..col.len() {
        factors[col[i] as usize].push((ex_date[i], factor[i]));
    }
    Ok(factors)
}

/// The factors the version has of some stocks, as BaoStock would give them; without those of the user's own data, whose
/// scale is another.
pub(crate) fn stored_tables(store: &Store, codes: &[String]) -> Result<BTreeMap<String, Table>> {
    if own_until(store.doc()).is_some() {
        return Ok(BTreeMap::new());
    }
    let wanted: HashSet<&String> = codes.iter().collect();
    let stored = store.codes().iter().zip(stored_factors(store, store.codes().len())?);
    let table = |code: &str, rows: Vec<(i32, f64)>| Table {
        fields: factors::FIELDS.map(String::from).to_vec(),
        rows: rows
            .into_iter()
            .map(|(day, factor)| {
                vec![
                    to_baostock(code),
                    iso(day),
                    String::new(),
                    factor.to_string(),
                    String::new(),
                ]
            })
            .collect(),
    };
    let held = stored.filter(|(code, rows)| wanted.contains(code) && !rows.is_empty());
    Ok(held.map(|(code, rows)| (code.clone(), table(code, rows))).collect())
}

/// meta/factors of the codes the version holds, by column and ex_date.
fn factor_table(factors: &Factors, securities: &[Option<Security>]) -> wq_store::Result<TableData> {
    let held = factors.iter().enumerate().filter(|(col, _)| securities[*col].is_some());
    let rows: Vec<(u32, i32, f64)> = held
        .flat_map(|(col, rows)| rows.iter().map(move |&(ex_date, factor)| (col as u32, ex_date, factor)))
        .collect();
    TableData::new(rows.len())
        .column("col", &rows.iter().map(|r| r.0).collect::<Vec<_>>())?
        .column("ex_date", &rows.iter().map(|r| r.1).collect::<Vec<_>>())?
        .column("factor", &rows.iter().map(|r| r.2).collect::<Vec<_>>())
}

/// The flags of the merged bars, which read each code's bar before them.
fn flags(
    snapshots: &[Day],
    days: &[i32],
    rows: &[usize],
    bar_rows: &[Vec<usize>],
    column: &HashMap<&str, usize>,
    grids: &Grids,
    source: &str,
) -> Vec<Issue> {
    let mut merged: Vec<detect::Merged> = days
        .iter()
        .zip(snapshots)
        .flat_map(|(&day, s)| {
            s.rows
                .iter()
                .filter_map(move |r| r.bar.as_ref().map(|bar| (day, r, bar)))
        })
        .map(|(day, r, bar)| detect::Merged {
            code: &r.code,
            day,
            bar,
            status: r.status,
        })
        .collect();
    merged.sort_by(|a, b| (a.code, a.day).cmp(&(b.code, b.day)));
    let mut previous = BTreeMap::new();
    for m in &merged {
        let col = column[m.code];
        let before = bar_rows[col].iter().rev().find(|&&r| r < rows[0]);
        if let Some(&row) = before {
            previous.insert(m.code, (grids.volume_at(row, col), grids.amount.get(row, col)));
        }
    }
    detect::flags(&merged, &previous, source)
}

/// Every member list with its index's code.
fn lists(members: &BTreeMap<String, BTreeMap<i32, Table>>) -> impl Iterator<Item = (&str, &Table)> {
    let lists = members.iter();
    lists.flat_map(|(index, asked)| asked.values().map(|list| (index.as_str(), list)))
}

/// A Stop when stock_basic, an index's bars or an index's member list do not have their query's fields.
fn check_fields<'a>(
    stock_basic: Option<&'a Table>,
    index_bars: &'a BTreeMap<String, Table>,
    members: impl Iterator<Item = (&'a str, &'a Table)>,
) -> std::result::Result<(), Stop> {
    let basic = stock_basic
        .into_iter()
        .map(|t| ("股票基本资料（stock_basic）".to_string(), t, &names::FIELDS[..]));
    let bars = index_bars
        .iter()
        .map(|(i, t)| (format!("指数 {i} 的日线"), t, &indexes::FIELDS[..]));
    let lists = members.map(|(i, t)| (format!("指数 {i} 的成分名单"), t, &members::FIELDS[..]));
    for (table, found, wanted) in basic.chain(bars).chain(lists) {
        if found.fields != wanted || found.rows.iter().any(|row| row.len() != wanted.len()) {
            return Err(Stop::Fields {
                table,
                found: found.fields.clone(),
            });
        }
    }
    Ok(())
}

/// The trading days of store's version an index lacks a bar of, from its first bar on: an update asks for its bars from
/// the first of them on.
pub(crate) fn index_lacks(store: &Store, index: &str) -> Result<Vec<i32>> {
    Ok(indexes::lacking(&indexes::stored(store)?, index, store.calendar()))
}

/// meta/index_bars after the merge: the version's bars (before), each index's bars on the days and on those of the
/// version's calendar that it lacks; the rows dropped.
fn index_bars(
    before: &indexes::Bars,
    raw: &RawInput,
    (calendar, days): (&[i32], &[i32]),
    source: &str,
) -> (indexes::Bars, Vec<Issue>) {
    let (mut bars, mut issues) = (before.clone(), Vec::new());
    for (index, table) in &raw.index_bars {
        let wanted = indexes::wanted(before, index, calendar, days);
        let (found, dropped) = indexes::bars(index, table, &wanted, source);
        bars.extend(found.into_iter().map(|(day, bar)| ((index.clone(), day), bar)));
        issues.extend(dropped);
    }
    (bars, issues)
}

/// meta/members after a merge.
struct Members {
    spans: Vec<members::Span>,
    /// The last day whose members are as they were.
    before: i32,
    /// The lists' issues, without those of a list asked for on a later day: the merge of that day records them.
    issues: Vec<Issue>,
    /// The version's issues that hold no more: a list now tells of the days they say had none.
    gone: Vec<Issue>,
}

/// Each index's lists applied in turn to the members of store's version, which has these issues.
fn member_spans(store: &Store, stored: &[Issue], raw: &RawInput, (days, source): (&[i32], &str)) -> Result<Members> {
    let calendar = store.calendar();
    let mut kept = calendar.len();
    let (mut spans, mut issues, mut gone) = (members::stored(store)?, Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    for (index, asked) in &raw.members {
        let (open, row) = members::Unlisted::open(stored, index, calendar).unzip();
        let (merged, found) = members::merge(spans, (index, asked), (calendar, days), open.clone(), &mut seen, source);
        spans = merged;
        let still = members::Unlisted::open(&found, index, calendar).map(|(days, _)| days.after(calendar));
        let since = open
            .map(|open| open.after(calendar))
            .filter(|since| still != Some(*since));
        kept = kept.min(since.unwrap_or(kept)); // a list now tells of some of the days since then
        gone.extend(row.filter(|row| found.iter().all(|i| i.key() != row.key())).cloned());
        issues.extend(found);
    }
    let last = iso(*days.last().expect("days to merge"));
    issues.retain(|issue| issue.date <= last);
    Ok(Members {
        spans,
        before: kept.checked_sub(1).map_or(calendar[0] - 1, |at| calendar[at]),
        issues,
        gone,
    })
}

/// Each column's ex_dates as the merge's daily factor tables list them (rows of codes off the axis or with a
/// malformed date left out).
fn listed_events(raw: &RawInput, column: &HashMap<&str, usize>) -> preclose::Listed {
    let mut listed: preclose::Listed = vec![Vec::new(); column.len()];
    for row in raw.daily_factors.values().flat_map(|t| &t.rows) {
        let code = codes::from_baostock(&row[0]);
        let col = code.as_deref().and_then(|c| column.get(c));
        if let (Some(&col), Some(day)) = (col, factors::ex_date(&row[1])) {
            listed[col].push(day);
        }
    }
    listed
}

/// The cells of the dropped bars of codes on the axis.
fn cells(dropped: &HashSet<(&str, i32)>, column: &HashMap<&str, usize>, calendar: &[i32]) -> HashSet<(usize, usize)> {
    dropped
        .iter()
        .filter_map(|(code, day)| Some((calendar.binary_search(day).ok()?, *column.get(code)?)))
        .collect()
}

/// The version's rows without the limit check's, the adjustment rows when state recomputes them, the status conflicts
/// of the cells rewritten or the keys record has; then record and the recomputed state.
fn assembled(
    base: Vec<Issue>,
    record: &[Issue],
    state: Option<&[Issue]>,
    rewritten: &dyn Fn(&Issue) -> bool,
) -> Vec<Issue> {
    let keys: HashSet<_> = record.iter().map(Issue::key).collect();
    let recomputed = |i: &Issue| {
        (state.is_some() && STATE.contains(&i.kind.as_str()))
            || i.kind == limit::KIND
            || (i.kind == audit::CONFLICT && rewritten(i))
    };
    let mut issues: Vec<Issue> = base
        .into_iter()
        .filter(|i| !recomputed(i) && !keys.contains(&i.key()))
        .collect();
    issues.extend(record.iter().chain(state.into_iter().flatten()).cloned());
    issues
}

/// The derived fields, voided where the limit check finds a breach, and the breaches.
fn derived(
    grids: &mut Grids,
    (calendar, axis): (&[i32], &[String]),
    securities: &[Option<Security>],
    issues: &[Issue],
    overrides: &Loaded,
) -> Result<(Derived, Vec<crate::Breach>)> {
    let listed: Vec<_> = securities
        .iter()
        .map(|s| s.as_ref().map(listed).transpose())
        .collect::<wq_store::Result<_>>()?;
    let (dropped, _) = issue_cells(calendar, axis, &listed, issues)?;
    let inputs = Inputs {
        calendar: calendar.to_vec(),
        securities: listed,
        close: take(&mut grids.close),
        high: take(&mut grids.high),
        low: take(&mut grids.low),
        preclose: take(&mut grids.preclose),
        tradestatus: take(&mut grids.tradestatus),
        st: take(&mut grids.st),
        dropped,
        voided: Vec::new(),
        not_joined: not_joined(axis, issues),
        overrides: overrides.columns(axis),
    };
    let mut out = derive(&inputs);
    (grids.close, grids.high, grids.low) = (inputs.close, inputs.high, inputs.low);
    (grids.preclose, grids.tradestatus, grids.st) = (inputs.preclose, inputs.tradestatus, inputs.st);
    for breach in &out.breaches {
        let (row, col) = breach.cell;
        out.limit_state.set(row, col, UNKNOWN);
        out.limit_up.set(row, col, NA_I32);
        out.limit_down.set(row, col, NA_I32);
    }
    let breaches = out.breaches.clone();
    Ok((out, breaches))
}

fn take<T: Copy>(matrix: &mut Matrix<T>) -> Matrix<T> {
    std::mem::replace(matrix, Matrix::new(0, 0, Vec::new()))
}
