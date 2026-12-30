//! runs rerun (wequant/service/runs.py): an archived run played again on the data it read, and whether the results are
//! the same. Nothing is saved.

use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use wq_core::backtest::versions::{newer, outdated};
use wq_store::Store;

use super::diff::json_differences;
use super::opened::Opened;
use super::{located, opened};
use crate::Context;
use crate::error::usage;
use crate::models::{ErrorBody, ErrorDetail, RunComparison, RunRequest};
use crate::operations::Answer;
use crate::ops::backtest::Play;
use crate::ops::data::{kept, not_found};
use crate::ops::homes::home;
use crate::runs::{Origin, Record, Summary};
use crate::types::Loc;

const FROM_PYTHON: &str = "这条回测记录是从 Python 版转来的，桌面版没有它当时用的数据：可以看，不能重新计算";
const NOT_KEPT: &str = "这次回测用的数据版本已经清理掉了，没法重新计算；想用现在的数据再算一次，请重新回测";
const OUTDATED: &str = "这次回测以后，计算规则改过了，重新计算会得到别的结果；想要现在的规则算的，请重新回测";
const BY_NEWER: &str = "这次回测是用更新版本的 WeQuant 算的：把 WeQuant 更新到最新版，再重新计算";

/// Play an archived run again and compare every part of the two records.
pub fn runs_rerun(request: RunRequest, context: &Context) -> Answer<RunComparison> {
    let (home, _) = home(context)?;
    let refused = |why| located(why, vec!["id".into()]);
    let (run, store) = again(&home, &request.id)?;
    let play = Play {
        home: &home,
        store: &store,
        backtest: &run.backtest,
        at: &|_: Vec<Loc>| vec!["id".into()],
    };
    let again = play.record(context, Some("run_compare"))?;
    let there = run.record();
    let mut differences = IndexMap::new();
    for part in there.differs_from(&again).map_err(refused)? {
        let what = there.difference(&again, &part).map_err(refused)?;
        differences.insert(part, what);
    }
    Ok(RunComparison {
        id: request.id,
        identical: differences.is_empty(),
        differences,
        notes: notes(there, &again),
    })
}

/// The run and the data it read, to play it again; refused where the rules have changed since, or the data is gone.
pub fn again(home: &Path, id: &str) -> Answer<(Arc<Opened>, Store)> {
    let run = opened(home, id)?;
    let versions = || {
        run.summary
            .ran
            .versions
            .iter()
            .map(|(name, version)| (name.as_str(), *version))
    };
    if run.summary.made.from == Origin::App && outdated(versions()) {
        return Err(refusal(
            "run_outdated",
            "the rules it was computed by have changed since",
            OUTDATED,
        ));
    }
    if newer(versions()) {
        return Err(refusal(
            "saved_by_newer",
            "a newer WeQuant computed it, by other rules",
            BY_NEWER,
        ));
    }
    let store = data_of(home, &run.summary, "id")?;
    Ok((run, store))
}

/// The version of home's data that a run read, opened; refused at field where it is gone.
pub fn data_of(home: &Path, run: &Summary, field: &str) -> Answer<Store> {
    let made = &run.made;
    let gone = |hint: &str| {
        let message = format!(
            "run {} read store version {}, no longer kept",
            run.about.id, made.store_version
        );
        let mut refusal = not_found("version_not_kept", message, vec![field.into()]);
        refusal.detail[0].hint = Some(hint.to_string());
        refusal
    };
    if made.from == Origin::Python {
        return Err(gone(FROM_PYTHON));
    }
    let store = kept(home, Some(made.store_version))?;
    // another data root has other versions of these numbers
    let store = store.filter(|store| store.digest() == run.ran.data_key);
    store.ok_or_else(|| gone(NOT_KEPT))
}

fn refusal(code: &str, why: &str, hint: &str) -> ErrorBody {
    let detail = ErrorDetail::new(code, why.to_string(), vec!["id".into()]);
    let hint = Some(hint.to_string());
    usage(vec![ErrorDetail { hint, ..detail }], true)
}

/// What was another than when the run was archived: the program, the system, or what decides the results.
fn notes(there: &Record, again: &Record) -> Vec<String> {
    let (old, new) = (&there.summary.made, &again.summary.made);
    let mut notes = Vec::new();
    if old.code_version != new.code_version {
        notes.push(format!(
            "archived with code {}, re-run with {}",
            old.code_version, new.code_version
        ));
    }
    if (&old.os, &old.arch) != (&new.os, &new.arch) {
        let system = |os: &Option<String>, arch: &Option<String>| {
            [os, arch].map(|name| name.as_deref().unwrap_or("unknown")).join("/")
        };
        let (old, new) = (system(&old.os, &old.arch), system(&new.os, &new.arch));
        notes.push(format!("archived on {old}, re-run on {new}"));
    }
    notes.extend(json_differences(&there.inputs, &again.inputs));
    notes
}
