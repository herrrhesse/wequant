//! What the user changes about the versions kept: which one is in use, and which are reliable or have problems
//! (docs/app-format.md, 用户操作). The user's change stands also where a version does not read and the roles therefore
//! do not move on after it: a damaged current version must not keep the user from leaving it.

use std::path::Path;

use crate::date;
use crate::error::{Error, Refusal, Result, format_error};
use crate::read::read_version;
use crate::roles::{Changed, rewrite, rule_out, set, settle};
use crate::validate::trouble;
use crate::version::{CANDIDATE, Manifest, MarkedBy, RELIABLE, Why};

/// What to do with a kept version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Make it current; the current one becomes the previous one, and the old previous one goes unless another role
    /// keeps it. One older than the candidate rules the candidate out (the data from it on is not trusted). Nothing
    /// downloaded until now about the days after its last is used for it again ([`crate::version::Rollback`]), unless
    /// it is the newest version made: going there undoes the last time the user went back.
    Use,
    /// Make it the reliable version until the user clears that; the reliable version before loses the role. A
    /// candidate stays but is not promoted meanwhile; marked itself, it is the candidate no longer.
    MarkReliable,
    /// Take the user's reliable mark away: automatic choice resumes, and a candidate old enough becomes the reliable
    /// version at once.
    ClearReliable,
    /// Never choose it automatically; as the candidate or the reliable version it loses the role.
    MarkBad,
}

/// A change the user asks for.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    pub action: Action,
    pub version: u64,
    /// The state ([`Manifest::state`]) of the versions the user saw.
    pub seen: &'a str,
    /// Only say what would come of it.
    pub dry_run: bool,
}

/// Make the change at now, then move the roles on. [`Error::Refused`], with nothing changed, where the versions are not
/// those the user saw or the version cannot be changed so; [`Error::Locked`] while a writer works.
pub fn change(root: impl AsRef<Path>, change: Change, now: i64) -> Result<Changed> {
    let root = root.as_ref();
    let refused = |why| Error::Refused { root: root.into(), why };
    rewrite(root, !change.dry_run, |m| {
        if m.state() != change.seen {
            return Err(refused(Refusal::VersionsChanged));
        }
        if !m.kept().contains(&change.version) {
            return Err(refused(Refusal::NotKept));
        }
        if let Some(why) = refusal(m, change.action, change.version) {
            return Err(refused(why));
        }
        if matches!(change.action, Action::Use | Action::MarkReliable) {
            readable(root, change.version)?;
        }
        make(root, m, change, &date::timestamp(now))?;
        Ok(settle(root, m, now))
    })
}

/// Why a kept version cannot be changed so.
fn refusal(m: &Manifest, action: Action, version: u64) -> Option<Refusal> {
    let reliable = m.marks.get(RELIABLE).filter(|mark| mark.version == version);
    let by_user = reliable.is_some_and(|mark| mark.by == MarkedBy::User);
    match action {
        Action::Use | Action::MarkBad if version == m.current => Some(Refusal::InUse),
        Action::MarkReliable if by_user => Some(Refusal::Already),
        Action::MarkBad if m.is_ruled_out_as(version, Why::MarkedBad) => Some(Refusal::Already),
        Action::ClearReliable if reliable.is_none() => Some(Refusal::NotReliable),
        Action::ClearReliable if !by_user => Some(Refusal::ChosenAutomatically),
        _ => None,
    }
}

/// An error where a reader could not use the version.
fn readable(root: &Path, version: u64) -> Result<()> {
    match trouble(root, version) {
        Some(problem) => Err(format_error(&root.join(problem.path), problem.message)),
        None => Ok(()),
    }
}

fn make(root: &Path, m: &mut Manifest, change: Change, at: &str) -> Result<()> {
    let version = change.version;
    match change.action {
        Action::Use => make_use(root, m, version, at)?,
        Action::MarkReliable => {
            lose(m, CANDIDATE, version);
            m.ruled_out.retain(|r| (r.version, r.why) != (version, Why::MarkedBad));
            set(m, RELIABLE, version, MarkedBy::User, at);
        }
        Action::ClearReliable => lose(m, RELIABLE, version),
        Action::MarkBad => {
            rule_out(m, version, Why::MarkedBad, "marked bad by the user".into(), at);
            lose(m, CANDIDATE, version);
            lose(m, RELIABLE, version);
        }
    }
    Ok(())
}

/// The version becomes the current one, and the one that was the previous.
pub(crate) fn make_use(root: &Path, m: &mut Manifest, version: u64, at: &str) -> Result<()> {
    if let Some(candidate) = m.candidate()
        && version < candidate
    {
        let detail = format!("the user went back to version {version}, older than this candidate");
        rule_out(m, candidate, Why::RolledBack, detail, at);
        m.marks.remove(CANDIDATE);
    }
    if version < m.last_id {
        let after = read_version(root, version)?.calendar.last.unwrap_or_default();
        m.went_back(version, after, at);
    }
    m.previous = Some(m.current);
    m.current = version;
    Ok(())
}

/// Take a role from version, where it has it.
fn lose(m: &mut Manifest, role: &str, version: u64) {
    if m.marked(role) == Some(version) {
        m.marks.remove(role);
    }
}
