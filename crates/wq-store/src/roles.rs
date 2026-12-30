//! The versions kept, and why: current, previous, the candidate and the reliable version (docs/app-format.md,
//! 保留的版本). At most four; fewer when roles share a version.
//!
//! The candidate is the newest version that qualified automatically ([`candidacy`]): made by the built-in update, not
//! ruled out, newer than the reliable version, no new error-level data issue, and a full check without an error. After
//! [`MIN_AGE_DAYS`] days without trouble it becomes the reliable version, the old reliable version goes, and the
//! current version is weighed as the next candidate. Trouble rules the candidate out and it goes: a later version
//! records an error-level data issue on one of its days, the user goes back to an older version, or the user marks
//! it bad ([`crate::change`]). One that is damaged goes too, but is not ruled out; one that only does not read now
//! stays, and no role moves until it does. The user's own reliable mark holds promotion back until the user clears it.
//!
//! The roles move on at every commit (with the commit's time), at every change the user makes, and once an update has
//! checked its new version ([`crate::record_check`], then [`advance`]). Every function here takes the time as now
//! (seconds since 1970-01-01T00:00:00Z, [`date::now_seconds`]), so a test can run weeks of daily updates in a moment.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::check::read_check;
use crate::clean::{collect, in_place, uncommitted};
use crate::date;
use crate::encode::sha256_hex;
use crate::error::{At, Result, format_error};
use crate::fields;
use crate::issue_kinds::{IssueLevel, issue_level};
use crate::lock::WriteLock;
use crate::name;
use crate::read::{Store, read_manifest, read_version, version_path};
use crate::version::{CANDIDATE, Manifest, Mark, MarkedBy, RELIABLE, RuledOut, Why};
use crate::write::write_manifest;

/// How old (from its commit) the candidate must be, in days, to become the reliable version.
pub const MIN_AGE_DAYS: i64 = 7;

/// The reasons the built-in BaoStock update commits with (wequant.data.store REASONS): only versions made so can be
/// chosen automatically. Data from the expert pipeline, the user's own files or anything else is marked reliable by
/// the user alone.
pub const BUILT_IN_REASONS: &[&str] = &[
    "first_build",
    "daily_update",
    "history_backfill",
    "scope_extend",
    "members_joined",
    "late_rows",
    "stock_again",
];

// ------------------------------------------------------------------ data issues

/// One data_issues row of a version (issues/<sha256>.jsonl), its fields in the order the file's lines hold them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Issue {
    pub table: String,
    pub code: String,
    pub date: String,
    pub kind: String,
    pub action: String,
    pub detail: Option<String>,
    pub source: String,
}

impl Issue {
    /// (table, code, date, kind): the file's order, and unique within it.
    pub fn key(&self) -> (&str, &str, &str, &str) {
        (&self.table, &self.code, &self.date, &self.kind)
    }

    /// Error-level, or of a kind whose level this WeQuant does not know (so it cannot be told apart from one).
    pub fn counts_as_error(&self) -> bool {
        !matches!(
            issue_level(&self.kind),
            Some(IssueLevel::Suspicious | IssueLevel::Notice | IssueLevel::None)
        )
    }
}

impl Store {
    /// The version's data_issues rows.
    pub fn issues(&self) -> Result<Vec<Issue>> {
        let path = self.root().join(&self.doc().files[fields::ISSUES].path);
        parse_issues(&path, &self.json_bytes(fields::ISSUES)?)
    }
}

fn parse_issues(path: &Path, bytes: &[u8]) -> Result<Vec<Issue>> {
    let text = std::str::from_utf8(bytes).map_err(|_| format_error(path, "not UTF-8"))?;
    text.lines()
        .enumerate()
        .map(|(n, line)| serde_json::from_str(line).map_err(|e| format_error(path, format!("line {}: {e}", n + 1))))
        .collect()
}

/// Version id's data_issues rows, read without opening the version.
fn issues_of(root: &Path, id: u64) -> Result<Vec<Issue>> {
    let doc = read_version(root, id)?;
    let entry = doc
        .files
        .get(fields::ISSUES)
        .ok_or_else(|| format_error(&root.join(format!("versions/{id}.json")), "has no issues file"))?;
    let path = root.join(&entry.path);
    let bytes = std::fs::read(&path).at(&path)?;
    if sha256_hex(&bytes) != entry.sha256 {
        return Err(format_error(&path, "changed since it was written"));
    }
    parse_issues(&path, &bytes)
}

/// The error-level rows of after that before does not have (by table, code, date and kind): the ones recorded since.
fn new_errors<'a>(after: &'a [Issue], before: &[Issue]) -> Vec<&'a Issue> {
    let known: BTreeSet<_> = before.iter().map(Issue::key).collect();
    after
        .iter()
        .filter(|i| i.counts_as_error() && !known.contains(&i.key()))
        .collect()
}

fn describe(issues: &[&Issue]) -> String {
    let first = issues
        .iter()
        .take(3)
        .map(|i| format!("{} {} {}", i.kind, i.code, i.date))
        .collect::<Vec<_>>()
        .join(", ");
    let more = issues.len().saturating_sub(3);
    if more > 0 {
        format!("{first} and {more} more")
    } else {
        first
    }
}

// ------------------------------------------------------------------ candidacy

/// The rules a version must meet to become the candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Made by the built-in update ([`BUILT_IN_REASONS`]).
    BuiltIn,
    /// Not ruled out: never a candidate that was voided, never marked bad.
    NotRuledOut,
    /// Newer than the reliable version (and not the reliable version itself).
    NewerThanReliable,
    /// The update that made it recorded no error-level data issue (none its parent lacks; a first version: none).
    NoNewErrorIssue,
    /// A full check (hashes and values) found no error ([`crate::record_check`]).
    Checked,
}

/// One rule's outcome, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub rule: Rule,
    pub passed: bool,
    pub detail: String,
}

/// Whether a version may become the candidate, and why: one reason per rule, in the order of [`Rule`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub version: u64,
    pub qualifies: bool,
    pub reasons: Vec<Reason>,
}

/// Whether version id of root may become the candidate under manifest's roles.
pub fn candidacy(root: impl AsRef<Path>, manifest: &Manifest, id: u64) -> Result<Verdict> {
    let root = root.as_ref();
    let doc = read_version(root, id)?;
    let mut reasons = Vec::new();
    let mut add = |rule, passed, detail: String| reasons.push(Reason { rule, passed, detail });

    let code = doc.reason.code.as_str();
    let built_in = BUILT_IN_REASONS.contains(&code);
    let detail = if built_in {
        format!("made by {code}")
    } else {
        format!("made by {code}: only the user marks such data reliable")
    };
    add(Rule::BuiltIn, built_in, detail);

    match manifest.ruled_out(id) {
        Some(r) => add(Rule::NotRuledOut, false, format!("ruled out: {}", r.detail)),
        None => add(Rule::NotRuledOut, true, "not ruled out".into()),
    }

    match manifest.reliable() {
        Some(r) if r >= id => add(
            Rule::NewerThanReliable,
            false,
            format!("not newer than the reliable version {r}"),
        ),
        Some(r) => add(
            Rule::NewerThanReliable,
            true,
            format!("newer than the reliable version {r}"),
        ),
        None => add(Rule::NewerThanReliable, true, "no reliable version yet".into()),
    }

    let issues = issues_of(root, id)?;
    // The parent's rows, when it is still there; without it every error-level row counts as new.
    let before = match doc.parent {
        Some(parent) if read_version(root, parent).is_ok() => issues_of(root, parent)?,
        _ => Vec::new(),
    };
    let recorded = new_errors(&issues, &before);
    if recorded.is_empty() {
        add(Rule::NoNewErrorIssue, true, "no new error-level data issue".into());
    } else {
        let detail = format!(
            "{} new error-level data issues: {}",
            recorded.len(),
            describe(&recorded)
        );
        add(Rule::NoNewErrorIssue, false, detail);
    }

    match read_check(root, id) {
        Ok(Some(record)) if record.passed() => add(
            Rule::Checked,
            true,
            format!("checked {} without an error", record.checked_at),
        ),
        Ok(Some(record)) if !(record.hashes && record.values) => add(
            Rule::Checked,
            false,
            format!("the check of {} skipped the hashes or the values", record.checked_at),
        ),
        Ok(Some(record)) => {
            let first = record.first_errors.first().map_or("", String::as_str);
            let detail = format!(
                "the check of {} found {} errors; first: {first}",
                record.checked_at, record.errors
            );
            add(Rule::Checked, false, detail);
        }
        Ok(None) => add(Rule::Checked, false, "not checked yet".into()),
        Err(e) => add(Rule::Checked, false, format!("its check record cannot be read: {e}")),
    }

    Ok(Verdict {
        version: id,
        qualifies: reasons.iter().all(|r| r.passed),
        reasons,
    })
}

// ------------------------------------------------------------------ moving the roles on

/// What one move of the roles did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Advanced {
    /// The candidate that lost its place as its record or its issues file is damaged.
    pub damaged: Option<u64>,
    /// The candidate ruled out by a later version's error-level data issue.
    pub voided: Option<RuledOut>,
    /// The candidate that became the reliable version.
    pub promoted: Option<u64>,
    /// The version that became the candidate.
    pub chosen: Option<u64>,
    /// Without a candidate after the move: why the current version is not one.
    pub not_chosen: Option<Verdict>,
}

/// The outcome of an operation on the roles: the manifest written and how the roles moved on after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub manifest: Manifest,
    pub advanced: Advanced,
}

/// What the rules ask of the candidate.
struct Candidate {
    last_day: String,
    born: i64,
    issues: Vec<Issue>,
}

fn read_candidate(root: &Path, id: u64) -> Result<Candidate> {
    let doc = read_version(root, id)?;
    let born = date::parse_timestamp(&doc.created_at)
        .ok_or_else(|| format_error(&version_path(root, id), "created_at is not a time"))?;
    Ok(Candidate {
        last_day: doc.calendar.last.unwrap_or_default(),
        born,
        issues: issues_of(root, id)?,
    })
}

/// Move the roles on at now: drop a candidate that is damaged, rule one out when a later version recorded an
/// error-level data issue new to it and dated on or before its last trading day (any earlier day counts, not only its
/// own), promote one old enough (unless the user's reliable mark holds promotion back), and weigh the current version
/// as candidate when there is none. An error, a candidate that does not read now included, leaves m to be dropped.
fn step(root: &Path, m: &mut Manifest, now: i64) -> Result<Advanced> {
    let at = date::timestamp(now);
    let mut out = Advanced::default();
    let candidate = match m.candidate().map(|c| read_candidate(root, c)).transpose() {
        Err(error) if error.is_damage() => {
            out.damaged = m.marks.remove(CANDIDATE).map(|mark| mark.version);
            None
        }
        found => found?,
    };
    if let (Some(c), Some(candidate)) = (m.candidate(), &candidate) {
        for v in m.kept().into_iter().filter(|&v| v > c) {
            let issues = issues_of(root, v)?;
            let found: Vec<&Issue> = new_errors(&issues, &candidate.issues)
                .into_iter()
                .filter(|i| i.date <= candidate.last_day)
                .collect();
            if !found.is_empty() {
                let detail = format!(
                    "version {v} recorded error-level data issues on its days: {}",
                    describe(&found)
                );
                out.voided = Some(rule_out(m, c, Why::ErrorIssue, detail, &at));
                m.marks.remove(CANDIDATE);
                break;
            }
        }
    }
    let held_back = m.marks.get(RELIABLE).is_some_and(|r| r.by == MarkedBy::User);
    if let (Some(c), Some(candidate)) = (m.candidate(), &candidate)
        && !held_back
        && now - candidate.born >= MIN_AGE_DAYS * 86_400
    {
        m.marks.remove(CANDIDATE);
        set(m, RELIABLE, c, MarkedBy::Auto, &at);
        out.promoted = Some(c);
    }
    if m.candidate().is_none() {
        let verdict = candidacy(root, m, m.current)?;
        if verdict.qualifies {
            set(m, CANDIDATE, m.current, MarkedBy::Auto, &at);
            out.chosen = Some(m.current);
        } else {
            out.not_chosen = Some(verdict);
        }
    }
    Ok(out)
}

/// Move the roles on at now where every version they ask about reads, and leave them all where one does not; then
/// forget what no kept version needs. For a commit or a change that stands either way.
pub(crate) fn settle(root: &Path, m: &mut Manifest, now: i64) -> Advanced {
    let mut moved = m.clone();
    let advanced = step(root, &mut moved, now).ok();
    if advanced.is_some() {
        *m = moved;
    }
    forget(root, m);
    advanced.unwrap_or_default()
}

/// How many entries of versions no longer kept ruled_out remembers (the newest), so the App can say what became of a
/// candidate that went.
pub const RULED_OUT_GONE: usize = 16;

/// Forget what no kept version needs: ruled_out entries but the newest [`RULED_OUT_GONE`], rollbacks, and the names
/// given to days before the oldest one's, where all read.
fn forget(root: &Path, m: &mut Manifest) {
    let kept = m.kept();
    m.rollbacks.retain_mut(|r| {
        r.versions.retain(|id| kept.contains(id));
        !r.versions.is_empty()
    });
    let day_of = |&id: &u64| Some(name::parts(&read_version(root, id).ok()?.name)?.0.to_string());
    if let Some(days) = kept.iter().map(day_of).collect::<Option<BTreeSet<_>>>() {
        m.names.retain(|day, _| days.first() <= Some(day));
    }
    let mut gone = m.ruled_out.iter().filter(|r| !kept.contains(&r.version)).count();
    m.ruled_out.retain(|r| {
        let keep = kept.contains(&r.version) || gone <= RULED_OUT_GONE;
        if !kept.contains(&r.version) {
            gone -= 1;
        }
        keep
    });
}

pub(crate) fn set(m: &mut Manifest, role: &str, version: u64, by: MarkedBy, at: &str) {
    let mark = Mark {
        version,
        by,
        at: at.into(),
    };
    m.marks.insert(role.into(), mark);
}

/// Rule version out of automatic choice, for a reason it was not ruled out for before; what was recorded.
pub(crate) fn rule_out(m: &mut Manifest, version: u64, why: Why, detail: String, at: &str) -> RuledOut {
    let entry = RuledOut {
        version,
        why,
        detail,
        at: at.into(),
    };
    m.ruled_out.push(entry.clone());
    entry
}

/// Under the write lock: read the manifest, change it and, unless only the outcome is asked for, write it and drop what
/// no role keeps any more (versions a reader holds wait for it).
pub(crate) fn rewrite(
    root: &Path,
    write: bool,
    edit: impl FnOnce(&mut Manifest) -> Result<Advanced>,
) -> Result<Changed> {
    let _lock = match write {
        true => WriteLock::acquire(root, Duration::ZERO)?,
        false => WriteLock::take(root, Duration::ZERO)?,
    };
    in_place(root)?;
    let mut manifest = read_manifest(root)?.ok_or_else(|| uncommitted(root))?;
    let advanced = edit(&mut manifest)?;
    if write {
        write_manifest(root, &manifest)?;
        // The change is made: a clean-up that fails now leaves files for the next writer.
        let _ = collect(root, Some(&manifest));
    }
    Ok(Changed { manifest, advanced })
}

/// Move the roles on at now, after [`crate::record_check`] has checked a new version. [`Error::Locked`] while a writer
/// works; an error, with nothing changed, where a version the rules ask about does not read.
pub fn advance(root: impl AsRef<Path>, now: i64) -> Result<Changed> {
    let root = root.as_ref();
    rewrite(root, true, |m| {
        let advanced = step(root, m, now)?;
        forget(root, m);
        Ok(advanced)
    })
}
