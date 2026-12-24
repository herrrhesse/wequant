//! manifest.json and versions/<id>.json.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::encode::sha256_hex;
use crate::fields;
use crate::name;
use crate::scope::DataScope;

/// manifest.json's format. 2: marks (the candidate and reliable versions), ruled_out and last_id.
pub const MANIFEST_FORMAT: u32 = 2;

/// The role of the newest version that qualified automatically: it becomes the reliable version after
/// [`crate::roles::MIN_AGE_DAYS`] days without trouble.
pub const CANDIDATE: &str = "candidate";

/// The role of the version kept to fall back on: promoted from candidate, or marked by the user.
pub const RELIABLE: &str = "reliable";

/// The format of a version: of versions/<id>.json and of everything it lists (the tables' columns, the grid fields,
/// meta/securities, which repeats the number). Any change to what a version holds takes the next number, and readers
/// refuse a version of another number by name rather than by whatever field it lacks. 2: meta/securities gained
/// list_days_bound. 3: the grid gained preclose_source. 4: meta/securities gained delisting. 5: the version file
/// gained scope. 6: the version file gained name. No migration: formats 4 and 5 were the desktop App's before its
/// release.
pub const VERSION_FORMAT: u32 = 6;

/// manifest.json: the version readers open, the one before it, and the versions marked for a further role
/// (candidate, reliable). Every version one of them names is kept; no other is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub current: u64,
    pub previous: Option<u64>,
    /// Further roles, by name: [`CANDIDATE`] and [`RELIABLE`]. A role a writer does not know still keeps its version,
    /// and the writer carries its mark over unchanged.
    pub marks: BTreeMap<String, Mark>,
    /// Versions that may never become the candidate or the reliable version automatically, each with every reason why:
    /// every kept one, and the newest few that are gone (what became of a candidate).
    pub ruled_out: Vec<RuledOut>,
    /// The highest id ever committed here: a dropped version's id is never given to another, so a run that names a
    /// version never finds other data under that id.
    pub last_id: u64,
    /// The times the user went back that a kept version goes on from, oldest first; left out when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rollbacks: Vec<Rollback>,
    /// The highest number a version of each day (YYYYMMDD) was given, dropped versions' included, from the day of the
    /// oldest one kept on: a name is never given twice. Left out when there is none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, u32>,
}

impl Manifest {
    /// A manifest with no marks.
    pub fn new(current: u64, previous: Option<u64>) -> Manifest {
        Manifest {
            format: MANIFEST_FORMAT,
            current,
            previous,
            marks: BTreeMap::new(),
            ruled_out: Vec::new(),
            last_id: current.max(previous.unwrap_or(0)),
            rollbacks: Vec::new(),
            names: BTreeMap::new(),
        }
    }

    /// A short mark of all it says: whoever saw another one saw other versions or roles.
    pub fn state(&self) -> String {
        let text = serde_json::to_vec(self).expect("a manifest is plain data");
        sha256_hex(&text)[..16].to_string()
    }

    /// Every version a role keeps (fewer than the roles when roles share a version).
    pub fn kept(&self) -> BTreeSet<u64> {
        self.roles().into_iter().collect()
    }

    /// The kept versions in the order a reader cares about: current, previous, then the marked ones (each once).
    pub fn roles(&self) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        let marked = [CANDIDATE, RELIABLE]
            .iter()
            .filter_map(|role| self.marked(role))
            .chain(self.marks.values().map(|m| m.version));
        for id in std::iter::once(self.current).chain(self.previous).chain(marked) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// The version marked for role.
    pub fn marked(&self, role: &str) -> Option<u64> {
        self.marks.get(role).map(|m| m.version)
    }

    pub fn candidate(&self) -> Option<u64> {
        self.marked(CANDIDATE)
    }

    /// The reliable version; None when there is none (before the first promotion, or after the reliable version was
    /// marked bad until the next one): no other version stands in for it.
    pub fn reliable(&self) -> Option<u64> {
        self.marked(RELIABLE)
    }

    /// Why version id may not become the candidate, if it was ruled out: the first reason.
    pub fn ruled_out(&self, id: u64) -> Option<&RuledOut> {
        self.ruled_out.iter().find(|r| r.version == id)
    }

    /// Whether version id was ruled out for this reason, among others.
    pub fn is_ruled_out_as(&self, id: u64, why: Why) -> bool {
        self.ruled_out.iter().any(|r| r.version == id && r.why == why)
    }

    /// The times the user went back that version id goes on from.
    pub fn rollbacks_of(&self, id: u64) -> impl Iterator<Item = &Rollback> {
        self.rollbacks.iter().filter(move |r| r.versions.contains(&id))
    }

    /// Whether the kept version id holds what the older version older added: not where the user went back behind that
    /// one before id was made.
    pub fn is_built_on(&self, id: u64, older: u64) -> bool {
        older < id && !self.rollbacks_of(id).any(|r| r.to < older && older <= r.last_id)
    }

    /// Record that the user went back to version to, whose last day is after. An earlier time to the same version says
    /// nothing more of it, but may of those made from it.
    pub(crate) fn went_back(&mut self, to: u64, after: String, at: &str) {
        for earlier in &mut self.rollbacks {
            if to == earlier.to && earlier.at.as_str() <= at {
                earlier.versions.remove(&to);
            }
        }
        self.rollbacks.push(Rollback {
            to,
            last_id: self.last_id,
            after,
            at: at.into(),
            versions: BTreeSet::from([to]),
        });
    }

    /// The manifest once version id, made from the current one, is committed: the roles, and what is known of versions
    /// gone, carry over.
    pub(crate) fn followed_by(&self, id: u64) -> Manifest {
        let mut next = self.clone();
        (next.current, next.previous, next.last_id) = (id, Some(self.current), id);
        for rollback in &mut next.rollbacks {
            if rollback.versions.contains(&self.current) {
                rollback.versions.insert(id);
            }
        }
        next
    }

    /// Record a version's name as given.
    pub(crate) fn give(&mut self, name: &str) {
        if let Some((day, number)) = name::parts(name) {
            let highest = self.names.entry(day.into()).or_default();
            *highest = number.max(*highest);
        }
    }
}

/// The user went back to an older version. The versions that go on from there hold nothing of those made in between
/// (to, last_id], and nothing downloaded until then about the days after it is used for them again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollback {
    /// The version gone back to.
    pub to: u64,
    /// The highest id given until then.
    pub last_id: u64,
    /// The last trading day of to.
    pub after: String,
    /// When, UTC. An answer downloaded in that second counts as from before.
    pub at: String,
    /// The kept versions this holds for: to, and those made from it since.
    pub versions: BTreeSet<u64>,
}

/// A version marked for a role, and by whom.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub version: u64,
    pub by: MarkedBy,
    /// When, UTC, as 2026-12-12T20:00:00+00:00.
    pub at: String,
}

/// Who set a mark: the user's reliable mark stands, and holds promotion back, until the user clears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkedBy {
    User,
    Auto,
}

/// A version taken out of automatic choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuledOut {
    pub version: u64,
    pub why: Why,
    /// The particulars, in words for the user.
    pub detail: String,
    /// When, UTC.
    pub at: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// As the candidate, a later version recorded an error-level data issue on one of its days.
    ErrorIssue,
    /// As the candidate, the user rolled back to an older version.
    RolledBack,
    /// The user marked it as having problems.
    MarkedBad,
}

/// A whole file of a version: an axis, a table or a JSON file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    /// Records of a table file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}

/// One year of one grid field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockEntry {
    pub year: i32,
    /// The block's first trading day, YYYY-MM-DD (the header holds it as days since 1970-01-01).
    pub start: String,
    pub rows: u64,
    pub cols: u64,
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridEntry {
    pub dtype: String,
    pub blocks: Vec<BlockEntry>,
}

/// Why a version was made: a reason code and its parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub code: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInfo {
    pub days: u64,
    pub first: Option<String>,
    pub last: Option<String>,
}

/// versions/<id>.json: everything a version holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionDoc {
    pub format: u32,
    pub id: u64,
    /// The display name, YYYYMMDD.N ([`crate::name`]): written once, never changed, one among the kept versions.
    pub name: String,
    /// The current version when this one was committed.
    pub parent: Option<u64>,
    pub created_at: String,
    pub reason: Reason,
    /// Where the data came from: the writer's own record (the Python store version exported, the BaoStock run...).
    #[serde(default)]
    pub source: Value,
    /// What the derived fields were computed with: rule-book digest, limit format...
    #[serde(default)]
    pub derived: Value,
    /// The stocks the version holds bars for ([`crate::scope`]); None (no key, or a falsy one): every stock from its
    /// first trading day.
    #[serde(
        default,
        deserialize_with = "crate::scope::read_key",
        skip_serializing_if = "Option::is_none"
    )]
    pub scope: Option<DataScope>,
    pub calendar: CalendarInfo,
    pub codes: u64,
    /// axis/calendar, axis/codes, meta/securities, meta/factors, meta/members, meta/index_bars, issues.
    pub files: BTreeMap<String, FileEntry>,
    /// One entry per grid field, its blocks by year.
    pub grid: BTreeMap<String, GridEntry>,
}

impl VersionDoc {
    /// Every file the version needs, as (path, sha256, bytes).
    pub fn all_files(&self) -> Vec<(&str, &str, u64)> {
        let whole = self
            .files
            .values()
            .map(|f| (f.path.as_str(), f.sha256.as_str(), f.bytes));
        let blocks = self
            .grid
            .values()
            .flat_map(|g| g.blocks.iter().map(|b| (b.path.as_str(), b.sha256.as_str(), b.bytes)));
        whole.chain(blocks).collect()
    }

    /// The files a merge makes the next version from, as (path, sha256): the tables and every field not derived.
    pub fn sources(&self) -> Vec<(&str, &str)> {
        let tables = self.files.values().map(|f| (f.path.as_str(), f.sha256.as_str()));
        let derived = |name: &str| fields::spec(name).is_some_and(|field| field.derived);
        let grids = self.grid.iter().filter(|(name, _)| !derived(name));
        let blocks = grids.flat_map(|(_, grid)| &grid.blocks);
        tables
            .chain(blocks.map(|b| (b.path.as_str(), b.sha256.as_str())))
            .collect()
    }
}
