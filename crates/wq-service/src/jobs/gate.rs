//! Who works in the data root while it gets another place (ops::relocate). Pages read on while the data is copied.
//! What saves there waits while the last files are copied and the new place is taken into use, so that nothing is saved
//! at the old one; and while the folder gets its new name, everything waits: an operation opens its files one after
//! the other, and Windows renames no folder with an open file.

use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::models::{ErrorBody, ErrorDetail};
use crate::operations::Answer;
use crate::types::Exit;

/// How long an operation waits before it is refused: a page that waits longer looks as if it had stopped.
const PATIENCE: Duration = Duration::from_secs(10);

/// What saves the user's own in the data root, or deletes it, without its write lock.
pub(crate) const SAVES: [&str; 13] = [
    "backtest",
    "strategy_save",
    "strategy_archive",
    "strategy_import",
    "pools_save",
    "pools_delete",
    "pools_import",
    "settings_update",
    "runs_pin",
    "runs_rename",
    "runs_delete",
    "runs_import",
    "storage_cleanup",
];
/// What else changes the data root, or queues a job that does.
const CHANGES: [&str; 4] = [
    "data_version_change",
    "data_rebuild_manifest",
    "data_use_home",
    "jobs_start",
];
/// What opens nothing in the data root: a page follows the job with it, and cancels it. And what changes the place, or
/// is about BaoStock alone.
const FREE: [&str; 7] = [
    "jobs_list",
    "jobs_show",
    "jobs_cancel",
    "jobs_try_now",
    "jobs_result",
    "data_relocate",
    "source_check",
];

/// Whether the operation called name saves in the data root without its write lock.
pub(crate) fn saves_unlocked(name: &str) -> bool {
    SAVES.contains(&name)
}

/// Whom the gate keeps out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Whom {
    Saves,
    All,
}

#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    closed_to: Option<Whom>,
    /// The operations that go on, by their number, and whether each saves.
    inside: BTreeMap<u64, bool>,
    last: u64,
}

/// An operation goes on in the data root, until this is dropped.
#[must_use]
pub(crate) struct Inside<'a> {
    gate: &'a Gate,
    number: u64,
}

/// The gate is closed, until this is dropped.
#[must_use]
pub(crate) struct Closed<'a>(&'a Gate);

impl State {
    fn keeps_out(&self, saves: bool) -> bool {
        self.closed_to.is_some_and(|whom| saves || whom == Whom::All)
    }

    fn has(&self, whom: Whom) -> bool {
        self.inside.values().any(|&saves| saves || whom == Whom::All)
    }
}

impl Gate {
    /// Lets the operation called name in, once the gate is open to it; None for one that needs no gate. Refused where
    /// that takes long.
    pub fn enter(&self, name: &str) -> Answer<Option<Inside<'_>>> {
        self.enter_within(name, PATIENCE)
    }

    pub fn enter_within(&self, name: &str, time: Duration) -> Answer<Option<Inside<'_>>> {
        if FREE.contains(&name) {
            return Ok(None);
        }
        let saves = SAVES.contains(&name) || CHANGES.contains(&name);
        let mut state = self.wait_while(time, |state| state.keeps_out(saves)).ok_or_else(busy)?;
        state.last += 1;
        let number = state.last;
        state.inside.insert(number, saves);
        Ok(Some(Inside { gate: self, number }))
    }

    /// Keeps them out, once those inside have ended; None where that takes longer than time, and the gate is open.
    pub fn close(&self, whom: Whom, time: Duration) -> Option<Closed<'_>> {
        self.state().closed_to = Some(whom);
        let closed = Closed(self);
        self.wait_while(time, |state| state.has(whom)).map(|_| closed)
    }

    /// Waits for those inside now to end, but no longer than time; others may come in meanwhile.
    pub fn until_left(&self, time: Duration) {
        let last = self.state().last;
        let _ = self.wait_while(time, |state| state.inside.range(..=last).next().is_some());
    }

    /// None where it holds for longer than time.
    fn wait_while(&self, time: Duration, holds: impl Fn(&State) -> bool) -> Option<MutexGuard<'_, State>> {
        let waited = self
            .changed
            .wait_timeout_while(self.state(), time, |state| holds(state));
        let (state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        (!holds(&state)).then_some(state)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.gate.state().inside.remove(&self.number);
        self.gate.changed.notify_all();
    }
}

impl Drop for Closed<'_> {
    fn drop(&mut self) {
        self.0.state().closed_to = None;
        self.0.changed.notify_all();
    }
}

fn busy() -> ErrorBody {
    let message = "the data is just getting another place";
    let detail = ErrorDetail {
        hint: Some("正在切换到新的数据文件夹，这一步没有做，也没有保存。请过几秒再试".into()),
        ..ErrorDetail::new("store_busy", message, vec![])
    };
    ErrorBody::new(Exit::Locked, message, vec![detail], true)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_secs(20);

    /// Whether an operation gets in at once.
    fn is_open(gate: &Gate, name: &str) -> bool {
        gate.enter_within(name, Duration::ZERO).is_ok()
    }

    /// A name that is misspelled here would let its operation through.
    #[test]
    fn the_gate_knows_only_the_app_s_operations() {
        for name in SAVES.iter().chain(&CHANGES).chain(&FREE) {
            assert!(crate::operations::ported(name).is_some(), "{name}");
        }
    }

    /// What saves with the write lock, which nobody gets while the data goes to its new place.
    const WITH_THE_LOCK: [&str; 7] = [
        "data_update",
        "data_build",
        "data_backfill",
        "data_extend",
        "data_fill",
        "data_refetch",
        "data_own_import",
    ];
    /// What saves nothing in the data root, or a new file no copy goes over (strategy_export, runs_export,
    /// runs_table_export).
    const READS: [&str; 59] = [
        "data_own_check",
        "data_status",
        "data_calendar",
        "data_securities",
        "data_bars",
        "data_issues",
        "data_delistings",
        "data_index_bars",
        "setup_status",
        "setup_save",
        "data_build_estimate",
        "data_extend_estimate",
        "data_fill_estimate",
        "data_resolve_list",
        "expr_check",
        "expr_eval",
        "expr_indicators",
        "formula_check",
        "formula_trial",
        "formula_format",
        "formula_vocab",
        "strategy_validate",
        "strategy_summary",
        "strategy_numbers",
        "strategy_schema",
        "strategy_list",
        "strategy_versions",
        "strategy_show",
        "strategy_export",
        "strategy_import_preview",
        "strategy_schedule",
        "strategy_templates",
        "strategy_code_check",
        "strategy_code_reference",
        "screen",
        "explain",
        "backtest_sweep",
        "pools_list",
        "pools_show",
        "pools_parse",
        "pools_from_index",
        "pools_export",
        "runs_list",
        "runs_show",
        "runs_report",
        "runs_rerun",
        "runs_diff",
        "runs_orders",
        "runs_day",
        "runs_anomalies",
        "runs_trades",
        "runs_export",
        "runs_table_export",
        "storage_usage",
        "settings_show",
        "labels",
        "schema",
        "folder_check",
        "data_versions",
    ];

    /// One that saves and is in no table would be let in while the data goes to its new place, and not be asked whether
    /// it may save there.
    #[test]
    fn of_every_operation_it_is_said_whether_it_saves() {
        let said: Vec<&str> = [&SAVES[..], &CHANGES, &FREE, &WITH_THE_LOCK, &READS].concat();
        let ported = crate::operations::OPERATIONS
            .iter()
            .filter(|operation| operation.ported);
        for name in ported.map(|operation| operation.name) {
            let times = said.iter().filter(|said| **said == name).count();
            assert_eq!(times, 1, "{name}: say in one of the tables here whether it saves");
        }
    }

    #[test]
    fn the_gate_keeps_saves_out_or_all_but_those_who_follow_the_job() {
        let gate = Gate::default();
        for (whom, saves, reads) in [(Whom::Saves, false, true), (Whom::All, false, false)] {
            let closed = gate.close(whom, SHORT).unwrap();
            let asked = ["pools_save", "storage_cleanup", "data_bars", "jobs_show"];
            let found = asked.map(|name| is_open(&gate, name));
            assert_eq!(found, [saves, saves, reads, true], "{whom:?}");
            drop(closed);
            assert!(is_open(&gate, "pools_save") && is_open(&gate, "data_bars"));
        }
    }

    /// Those it would keep out are waited for; open again, the gate can be tried once more.
    #[test]
    fn the_gate_closes_once_those_inside_have_left_or_stays_open() {
        let gate = Gate::default();
        for (name, whom) in [("pools_save", Whom::Saves), ("data_bars", Whom::All)] {
            let inside = gate.enter(name).unwrap();
            assert!(gate.close(whom, SHORT).is_none());
            assert!(is_open(&gate, name), "{name}");
            thread::scope(|threads| {
                threads.spawn(|| {
                    thread::sleep(SHORT);
                    drop(inside);
                });
                assert!(gate.close(whom, LONG).is_some());
            });
        }
        let _reads = gate.enter("data_bars").unwrap();
        assert!(gate.close(Whom::Saves, SHORT).is_some(), "a read is in nobody's way");
    }

    #[test]
    fn who_is_kept_out_goes_on_once_the_gate_opens_or_is_refused_after_a_while() {
        let gate = Gate::default();
        let closed = gate.close(Whom::Saves, SHORT).unwrap();
        let refused = gate.enter_within("pools_save", SHORT).err().unwrap();
        assert_eq!(
            (refused.exit, refused.detail[0].code.as_str()),
            (Exit::Locked, "store_busy")
        );
        thread::scope(|threads| {
            let waits = threads.spawn(|| gate.enter_within("pools_save", LONG).is_ok());
            thread::sleep(SHORT);
            drop(closed);
            assert!(waits.join().unwrap());
        });
    }

    #[test]
    fn only_those_inside_already_are_waited_for_to_leave() {
        let gate = Gate::default();
        let (early, late) = (gate.enter("data_bars").unwrap(), mpsc::channel());
        thread::scope(|threads| {
            let gate = &gate;
            let left = late.0;
            threads.spawn(move || {
                gate.until_left(2 * LONG);
                left.send(()).unwrap();
            });
            thread::sleep(SHORT);
            let _late = gate.enter("data_bars").unwrap();
            assert!(late.1.recv_timeout(SHORT).is_err());
            drop(early);
            late.1.recv_timeout(LONG).unwrap();
        });
    }
}
