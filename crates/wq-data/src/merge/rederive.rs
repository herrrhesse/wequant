//! The rederive: the current version's derived fields again, from its own data, the program's rules and the overrides
//! file as it is now, as a new version (reason rederive). The next merge does the same; this is for not waiting.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::json;
use wq_store::delistings::Delisting;
use wq_store::version::Reason;
use wq_store::{Security, Store};

use crate::derive::overrides::Loaded;

use super::error::{Result, Stop};
use super::grid::{Grids, Onto};
use super::{Base, Merged, Plan, Written, conclude, derived_with, indexes, joining, members, stored_factors};

/// Whether store's derived fields were computed with the program's rules and the overrides file as they are now. An
/// export names more than those.
pub fn is_current(store: &Store) -> Result<bool> {
    let overrides = Loaded::read(store.root()).map_err(|e| Stop::Overrides { problem: e.0 })?;
    let today = derived_with(overrides.digest.as_deref());
    let today = today.as_object().expect("an object");
    Ok(today.iter().all(|(key, value)| store.doc().derived[key] == *value))
}

/// The plan of store's version rederived; Stop::Overrides when the overrides file cannot be used.
pub fn rederive(store: &Store) -> Result<Plan> {
    store.check_sources()?;
    let overrides = Loaded::read(store.root()).map_err(|e| Stop::Overrides { problem: e.0 })?;
    let (calendar, axis) = (store.calendar().to_vec(), store.codes().to_vec());
    let every: Vec<usize> = (0..calendar.len()).collect();
    let onto = Onto {
        rows: &every,
        calendar: &calendar,
        cols: axis.len(),
    };
    let grids = Grids::read(store, onto)?;
    let merged = Merged {
        securities: store.securities()?.to_vec(),
        factors: stored_factors(store, axis.len())?,
        bar_rows: (0..axis.len()).map(|c| grids.bar_rows(c).collect()).collect(),
        index_bars: indexes::stored(store)?,
        members: members::stored(store)?,
        calendar,
        axis,
        grids,
        overrides,
    };
    let reason = Reason {
        code: "rederive".into(),
        params: json!({}),
    };
    let mut meta = json!({ "kind": "rederive", "base_version": store.id() });
    joining::carry(&mut meta, joining::joining_since(store.doc()));
    let written = Written {
        rows: &[],
        ranges: None,
        dropped: &HashSet::new(),
    };
    conclude(Base::of(store)?, merged, Vec::new(), written, None, (reason, meta))
}

impl Plan {
    /// The version the plan was made from: the new version's parent.
    pub fn base(&self) -> u64 {
        self.base
    }

    /// Why the version is made.
    pub fn reason(&self) -> &Reason {
        &self.reason
    }

    /// Say something more of where the version's data came from (its source).
    pub(crate) fn note(&mut self, name: &str, value: serde_json::Value) {
        self.record[name] = value;
    }

    /// How many data_issues rows the version has.
    pub fn issues(&self) -> usize {
        self.issues.len()
    }

    /// How many bars of each index base has not.
    pub fn index_bars_added(&self, base: &Store) -> Result<BTreeMap<String, usize>> {
        let before = indexes::stored(base)?;
        let mut added = BTreeMap::new();
        for (index, _) in self.index_bars.keys().filter(|key| !before.contains_key(*key)) {
            *added.entry(index.clone()).or_default() += 1;
        }
        Ok(added)
    }

    /// The indexes that have bars, but none on the version's last day.
    pub fn indexes_behind(&self) -> Vec<String> {
        let mut last: BTreeMap<&str, i32> = BTreeMap::new();
        last.extend(self.index_bars.keys().map(|(index, day)| (index.as_str(), *day)));
        let behind = last.into_iter().filter(|(_, day)| Some(day) != self.calendar.last());
        behind.map(|(index, _)| index.to_string()).collect()
    }

    /// How many codes the plan gives another delisting than base does (a code new to the axis counts when it has one).
    pub fn delistings_changed(&self, base: &Store) -> wq_store::Result<usize> {
        let before: HashMap<&str, Option<&Delisting>> = base
            .codes()
            .iter()
            .zip(base.securities()?)
            .map(|(code, s)| (code.as_str(), delisting(s)))
            .collect();
        Ok(self
            .axis
            .iter()
            .zip(&self.securities)
            .filter(|(code, s)| before.get(code.as_str()).copied().flatten() != delisting(s))
            .count())
    }
}

fn delisting(security: &Option<Security>) -> Option<&Delisting> {
    security.as_ref().and_then(|s| s.delisting.as_ref())
}
