//! The rederive: the current version's derived fields again, from its own data, the program's rules and the overrides
//! file as it is now, as a new version (reason rederive). The next merge does the same; this is for not waiting.

use std::collections::{HashMap, HashSet};

use serde_json::json;
use wq_store::delistings::Delisting;
use wq_store::version::Reason;
use wq_store::{Security, Store};

use crate::derive::overrides::Loaded;

use super::error::{Result, Stop};
use super::grid::Grids;
use super::{Base, Merged, Plan, Written, conclude, indexes, joining, members, stored_factors};

/// The plan of store's version rederived; Stop::Overrides when the overrides file cannot be used.
pub fn rederive(store: &Store) -> Result<Plan> {
    let overrides = Loaded::read(store.root()).map_err(|e| Stop::Overrides { problem: e.0 })?;
    let (calendar, axis) = (store.calendar().to_vec(), store.codes().to_vec());
    let every: Vec<usize> = (0..calendar.len()).collect();
    let grids = Grids::read(store, &every, calendar.len(), axis.len())?;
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
