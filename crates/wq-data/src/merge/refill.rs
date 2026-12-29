//! The refill: BaoStock's snapshots of days the version already has, written into their cells. A source value fills
//! an empty cell or replaces a derived preclose, never a stored source value: where the two differ the stored one stays
//! and a flagged row records both. A traded row with no bar inside its stock's span becomes a bar; one outside it is
//! left out and recorded. Calendar, axis, spans and factors stay as they are.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde_json::{Value, json};
use wq_source::Table;
use wq_store::Store;
use wq_store::date::iso;
use wq_store::fields::{NA_I32, PRECLOSE_NONE, PRECLOSE_SOURCED};
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;
use wq_store::version::Reason;

use crate::derive::overrides::Loaded;

use super::detect::{self, Merged as Checked};
use super::error::{Result, Stop};
use super::grid::{Cells as _, Grids, Onto};
use super::issues::{self, issue};
use super::securities::Spans;
use super::snapshot::{self, Bar, Row, Status};
use super::{
    Base, Merged, Plan, Written, before_first_bar, codes, conclude, factors, indexes, joining, members, preclose,
    spans, stored_factors,
};

const VOLUME_RTOL: f64 = 1e-6; // wequant.data.merge.audit: the seed's volumes carry float32 rounding below this
const VOLUME_ATOL: i64 = 100; // shares: one lot
const AMOUNT_RTOL: f64 = 1e-5;

/// A refill under way: feed it each of its days in order, then finish it into a plan.
pub struct Refill<'a> {
    store: &'a Store,
    source: String,
    days: Vec<i32>,
    done: usize,
    calendar: Vec<i32>,
    axis: Vec<String>,
    column: HashMap<String, usize>,
    spans: Spans,
    grids: Grids,
    listed: preclose::Listed,
    /// The bars added, with the snapshot's bar and status, for the merge's flags.
    added: Vec<(usize, usize, Bar, Option<Status>)>,
    /// Cells whose bar a snapshot rule dropped: their traded status row is no conflict.
    dropped: HashSet<(usize, usize)>,
    record: Vec<Issue>,
    overrides: Loaded,
}

impl<'a> Refill<'a> {
    /// A refill of days (each once, in order) of store's version by BaoStock client; a Stop when the overrides file
    /// cannot be used, there is no day or one is not in the version's calendar.
    pub fn begin(store: &'a Store, client: &str, days: &[i32]) -> Result<Refill<'a>> {
        store.check_sources()?;
        let overrides = Loaded::read(store.root()).map_err(|e| Stop::Overrides { problem: e.0 })?;
        let mut days = days.to_vec();
        days.sort_unstable();
        days.dedup();
        if days.is_empty() {
            return Err(Stop::NoDays.into());
        }
        let calendar = store.calendar().to_vec();
        let absent: Vec<i32> = days
            .iter()
            .copied()
            .filter(|d| calendar.binary_search(d).is_err())
            .collect();
        if !absent.is_empty() {
            return Err(Stop::DayAbsent { days: absent }.into());
        }
        let axis = store.codes().to_vec();
        let rows: Vec<usize> = (0..calendar.len()).collect();
        let onto = Onto {
            rows: &rows,
            calendar: &calendar,
            cols: axis.len(),
        };
        let grids = Grids::read(store, onto)?;
        Ok(Refill {
            store,
            source: format!("baostock@{client}"),
            days,
            done: 0,
            column: axis.iter().enumerate().map(|(c, code)| (code.clone(), c)).collect(),
            spans: spans(&grids, &axis),
            listed: vec![Vec::new(); axis.len()],
            calendar,
            axis,
            grids,
            added: Vec::new(),
            overrides,
            dropped: HashSet::new(),
            record: Vec::new(),
        })
    }

    /// The days to feed, in order.
    pub fn days(&self) -> &[i32] {
        &self.days
    }

    /// Who the rows are from, as data_issues names it.
    pub(super) fn source(&self) -> &str {
        &self.source
    }

    /// Put the row of a stock of the axis in its cell, as the merge of the day would have.
    pub(super) fn put(&mut self, day: i32, r: &Row) {
        let row = self.calendar.binary_search(&day).expect("a day of the calendar");
        let col = self.column[&r.code];
        if let Some(bar) = r.bar {
            self.grids.put_bar(row, col, &bar);
            self.added.push((row, col, bar, r.status));
        }
        if let Some(status) = r.status {
            self.grids.put_status(row, col, status);
        }
    }

    /// The rows of each column from its first added bar to its last.
    pub(super) fn added_to(&self) -> Vec<Range<usize>> {
        let mut ranges = vec![0..0; self.axis.len()];
        for &(row, col, ..) in &self.added {
            let range = &mut ranges[col];
            let first = if range.start == range.end { row } else { range.start };
            *range = first.min(row)..range.end.max(row + 1);
        }
        ranges
    }

    /// Write the next day's snapshot into its cells; its daily factor table, if fetched, lists the day's ex_dates.
    /// A Stop when the snapshot or the factor table cannot be used.
    pub fn day(&mut self, snapshot: Option<&Table>, daily_factor: Option<&Table>) -> Result<()> {
        let day = *self.days.get(self.done).expect("a day left to feed");
        let read = snapshot::read(day, snapshot, &self.source)?;
        if let Some(table) = daily_factor {
            self.list(table)?;
        }
        let row = self.calendar.binary_search(&day).expect("a day of the calendar");
        for r in &read.rows {
            self.cell(row, r);
        }
        self.record.extend(read.issues);
        self.done += 1;
        Ok(())
    }

    /// The plan of the refilled version.
    pub fn finish(self) -> Result<Plan> {
        assert_eq!(self.done, self.days.len(), "every day fed");
        let reason = Reason {
            code: "refill".into(),
            params: json!({ "days": self.days.len() }),
        };
        self.plan((reason, json!({})), None)
    }

    /// The plan of a version for this reason, more being what its source says besides: the added bars' precloses
    /// derived and the bar after each re-derived, the merge's flags on the added bars, then the checks, derived fields
    /// and limit check of every merge. Of each column only the rows in its range (None: all) count as written.
    pub(super) fn plan(mut self, (reason, more): (Reason, Value), ranges: Option<&[Range<usize>]>) -> Result<Plan> {
        let bar_rows: Vec<Vec<usize>> = (0..self.axis.len()).map(|c| self.grids.bar_rows(c).collect()).collect();
        let factors = stored_factors(self.store, self.axis.len())?;
        let wanted = self.rederived(&bar_rows);
        preclose::derive(
            &mut self.grids,
            &|row, col| wanted.contains(&(row, col)),
            &bar_rows,
            &factors,
            &self.listed,
            &self.calendar,
        );
        for (row, col, bar, status) in &self.added {
            let at = bar_rows[*col].binary_search(row).expect("an added bar");
            let prior = at.checked_sub(1).map(|i| bar_rows[*col][i]);
            let prior = prior.map(|r| (self.grids.volume_at(r, *col), self.grids.amount.get(r, *col)));
            let checked = Checked {
                code: &self.axis[*col],
                day: self.calendar[*row],
                bar,
                status: *status,
            };
            self.record.extend(detect::flag(&checked, prior, &self.source));
        }
        let rows: Vec<usize> = self
            .days
            .iter()
            .map(|d| self.calendar.binary_search(d).unwrap())
            .collect();
        let (first, last) = (iso(self.days[0]), iso(*self.days.last().unwrap()));
        let base = self.store.id();
        let mut meta =
            json!({ "kind": "baostock", "source": self.source, "base_version": base, "first": first, "last": last });
        for (name, value) in more.as_object().into_iter().flatten() {
            meta[name] = value.clone();
        }
        joining::carry(&mut meta, joining::joining_since(self.store.doc()));
        let mut securities = self.store.securities()?.to_vec();
        for &(row, col, ..) in &self.added {
            let security = securities[col].as_mut().expect("a stock with a bar");
            security.last_date = iso(self.calendar[row]).max(std::mem::take(&mut security.last_date));
        }
        let merged = Merged {
            securities,
            index_bars: indexes::stored(self.store)?,
            members: members::stored(self.store)?,
            calendar: self.calendar,
            axis: self.axis,
            grids: self.grids,
            factors,
            bar_rows,
            overrides: self.overrides,
        };
        let written = Written {
            rows: &rows,
            ranges,
            dropped: &self.dropped,
        };
        conclude(
            Base::of(self.store)?,
            merged,
            self.record,
            written,
            Some(&self.source),
            (reason, meta),
        )
    }

    /// The day's ex_dates of codes on the axis (rows with a malformed code or date left out); a Stop when the table's
    /// fields are not the query's.
    fn list(&mut self, table: &Table) -> Result<()> {
        if table.fields != factors::FIELDS || table.rows.iter().any(|row| row.len() != factors::FIELDS.len()) {
            return Err(Stop::Fields {
                table: "当日复权因子".into(),
                found: table.fields.clone(),
            }
            .into());
        }
        for row in &table.rows {
            let col = codes::from_baostock(&row[0]).and_then(|c| self.column.get(&c).copied());
            if let (Some(col), Some(day)) = (col, factors::ex_date(&row[1])) {
                self.listed[col].push(day);
            }
        }
        Ok(())
    }

    /// One snapshot row on calendar row: compared with or filling a bar inside its stock's span, left out outside it.
    fn cell(&mut self, row: usize, r: &Row) {
        let day = self.calendar[row];
        let col = self.column.get(&r.code).copied();
        let span = col.and_then(|c| self.spans[c]);
        let position = match span {
            None => "new_code",
            Some((first, _)) if row < first => "before_first",
            Some((_, last)) if row > last => "after_last",
            Some(_) => "inside",
        };
        let col = col.filter(|_| span.is_some());
        match (&r.bar, col) {
            (Some(_), _) if position != "inside" => {
                let detail = dumps(&[("position", Json::Str(position.into()))]);
                self.record
                    .push(self.bars_row(&r.code, day, "outside_span", "row_dropped", detail));
                return;
            }
            (Some(bar), Some(col)) if self.grids.bar(row, col) => self.compare(row, col, &r.code, bar),
            (Some(bar), Some(col)) => {
                self.grids.put_bar(row, col, bar);
                let detail = dumps(&[("position", Json::Str("inside".into()))]);
                self.record
                    .push(self.bars_row(&r.code, day, "bar_added", "row_added", detail));
                self.added.push((row, col, *bar, r.status));
            }
            _ => {}
        }
        if let Some(col) = col.filter(|_| r.dropped) {
            self.dropped.insert((row, col));
        }
        let Some(status) = r.status else { return };
        match col.zip(span) {
            Some((col, (first, _))) if row >= first => {
                if self.grids.status(row, col).is_none() {
                    self.grids.put_status(row, col, status);
                }
            }
            _ if !r.dropped => {
                let first = span.map(|(first, _)| self.calendar[first]);
                let first = issues::day(first);
                let found = before_first_bar(&r.code, day, first, status.tradestatus, &self.source);
                self.record.push(found);
            }
            _ => {}
        }
    }

    /// A snapshot bar against the cell's stored one: prices, volume and amount kept and flagged where they differ, a
    /// derived or missing preclose replaced, a differing source preclose kept and flagged, a missing turn filled.
    fn compare(&mut self, row: usize, col: usize, code: &str, bar: &Bar) {
        let day = self.calendar[row];
        let g = &self.grids;
        let stored = [
            g.open.get(row, col),
            g.high.get(row, col),
            g.low.get(row, col),
            g.close.get(row, col),
        ];
        let raw = [bar.open, bar.high, bar.low, bar.close];
        let mut found = Vec::new();
        if stored != raw {
            let names = ["open", "high", "low", "close"];
            let both: Vec<(String, Json)> = names
                .iter()
                .zip(raw)
                .map(|(n, v)| (n.to_string(), Json::Int(v.into())))
                .chain(
                    names
                        .iter()
                        .zip(stored)
                        .map(|(n, v)| (format!("store_{n}"), Json::Int(v.into()))),
                )
                .collect();
            let pairs: Vec<(&str, Json)> = both.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
            found.push(("price_differs", dumps(&pairs)));
        }
        let volume = g.volume_at(row, col);
        let gap = (bar.volume - volume).abs();
        if gap as f64 / volume.abs() as f64 > VOLUME_RTOL && gap > VOLUME_ATOL {
            let pairs = [("volume", Json::Int(bar.volume)), ("store_volume", Json::Int(volume))];
            found.push(("volume_differs", dumps(&pairs)));
        }
        let amount = g.amount.get(row, col);
        if (bar.amount - amount).abs() / amount.abs() > AMOUNT_RTOL {
            let pairs = [
                ("amount", Json::Float(bar.amount)),
                ("store_amount", Json::Float(amount)),
            ];
            found.push(("amount_differs", dumps(&pairs)));
        }
        if let Some(preclose) = bar.preclose {
            let source = g.preclose_source.get(row, col);
            let held = g.preclose.get(row, col);
            if source != PRECLOSE_SOURCED {
                self.grids.preclose.set(row, col, preclose);
                self.grids.preclose_source.set(row, col, PRECLOSE_SOURCED);
                if preclose % 10 != 0 {
                    found.push(("preclose_odd", dumps(&[("preclose", Json::Int(preclose.into()))])));
                }
            } else if held != preclose {
                let pairs = [
                    ("preclose", Json::Int(preclose.into())),
                    ("store_preclose", Json::Int(held.into())),
                ];
                found.push(("source_differs", dumps(&pairs)));
            }
        }
        if self.grids.turn.get(row, col).is_nan() {
            self.grids.turn.set(row, col, bar.turn);
        }
        for (kind, detail) in found {
            self.record.push(self.bars_row(code, day, kind, "flagged", detail));
        }
    }

    /// The cells whose preclose is derived anew: each added bar without one, and the bar after each added bar while
    /// its preclose is derived (its bar before changed); their precloses are cleared for derive to fill.
    fn rederived(&mut self, bar_rows: &[Vec<usize>]) -> HashSet<(usize, usize)> {
        let mut wanted = HashSet::new();
        for &(row, col, _, _) in &self.added {
            wanted.insert((row, col));
            let bars = &bar_rows[col];
            let at = bars.binary_search(&row).expect("an added bar");
            if let Some(&next) = bars.get(at + 1) {
                let source = self.grids.preclose_source.get(next, col);
                if source != PRECLOSE_SOURCED && source != PRECLOSE_NONE {
                    self.grids.preclose.set(next, col, NA_I32);
                    wanted.insert((next, col));
                }
            }
        }
        wanted
    }

    fn bars_row(&self, code: &str, day: i32, kind: &str, action: &str, detail: String) -> Issue {
        issue("bars", code, day, kind, action, Some(detail), &self.source)
    }
}
