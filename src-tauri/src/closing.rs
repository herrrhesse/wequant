//! Closing the window while background jobs go on: the app ends with its window, and a download of hours with it, so
//! the user is asked first. Without a job the window closes at once, and neither a dialog nor the page is asked: a
//! page that hangs does not keep its window open. Nor is the user asked for an update that started by itself and only
//! waits for BaoStock: nothing is lost with it, and without a network it would be asked on every day.
//!
//! After the user's yes the window stays, its title saying why, until the jobs have stopped or the queue has waited
//! long enough (Queue::stop_all; the next start then finds the job interrupted). A second request to close changes
//! nothing meanwhile, nor does one while the user is being asked.
//!
//! Nobody is asked when the system shuts down or when the app restarts into an update, which is installed only without
//! jobs (src/updates.rs).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde_json::json;
use tauri::{Manager, Runtime, Window, WindowEvent};
use wq_service::models::JobInfo;

use crate::jobs::Jobs;

/// The dialog's title; GTK shows it above the words too.
pub const TITLE: &str = "要关闭 WeQuant 吗？";
const KEEP: &str = "先不关闭";
const STOP: &str = "停下并关闭";
/// The window's title while the jobs stop.
const STOPPING: &str = "WeQuant 正在停下后台任务…";

/// How long the event loop may take over what waits in it (Shown::settle).
const SETTLE_MAX: Duration = Duration::from_secs(5);

/// The kinds of job that keep what they downloaded; data_relocate keeps what it copied, and the others start again.
const PAUSED: [&str; 4] = ["data_build", "data_backfill", "data_extend", "data_fill"];
/// What closing does to the jobs of each sort, and what comes of it.
const SAID: [(&str, &str); 3] = [
    ("暂停", "已经下载的部分保留，下次打开后可以继续"),
    ("停下", "数据仍在原来的位置，下次可以接着做"),
    ("停下", "下次要重新开始"),
];

/// How far closing the window has come, and the jobs it waits for.
pub struct Closing {
    jobs: Arc<dyn Jobs>,
    phase: Mutex<Phase>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Phase {
    /// Nobody has asked to close it, or the user said no.
    Open,
    /// The dialog is open.
    Asking,
    /// The user said yes.
    Stopping,
}

/// What a request to close comes to.
#[derive(PartialEq, Eq, Debug)]
enum Request {
    /// No job is in the way.
    Close,
    /// Stop the jobs without asking.
    Stop,
    /// Ask the user, with these words.
    Ask(String),
    /// The user is being asked, or has said yes.
    Wait,
}

/// The window, for [`Closing::go_on`]; the tests have their own.
trait Shown {
    /// Asks the user and waits for the answer: whether to stop the jobs.
    fn ask(&self, words: &str) -> bool;
    /// Returns once the requests to close made until now have been handled.
    fn settle(&self);
    fn say_stopping(&self);
    fn close(&self);
}

impl Closing {
    pub fn of(jobs: Arc<dyn Jobs>) -> Closing {
        Closing {
            jobs,
            phase: Mutex::new(Phase::Open),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(any(test, feature = "screens"))]
    pub(crate) fn phase(&self) -> Phase {
        *self.lock()
    }

    fn requested(&self) -> Request {
        let mut phase = self.lock();
        if *phase != Phase::Open {
            return Request::Wait;
        }
        let jobs = self.jobs.unfinished();
        if jobs.is_empty() {
            return Request::Close;
        }
        let kinds: Vec<String> = jobs
            .into_iter()
            .filter(|job| !only_waits(job))
            .map(|job| job.kind)
            .collect();
        if kinds.is_empty() {
            *phase = Phase::Stopping;
            return Request::Stop;
        }
        *phase = Phase::Asking;
        Request::Ask(words(&kinds))
    }

    /// Asks the user, then does as they say.
    fn go_on(&self, window: &impl Shown, words: &str) {
        if !window.ask(words) {
            window.settle(); // one made while the dialog was open is no new one: it would ask again at once
            *self.lock() = Phase::Open;
            return;
        }
        *self.lock() = Phase::Stopping;
        self.stop(window);
    }

    fn stop(&self, window: &impl Shown) {
        window.say_stopping();
        self.jobs.stop_all();
        window.close();
    }
}

/// An update that started by itself and waits until it may ask BaoStock again: it has nothing to save, and starts again
/// when WeQuant is opened.
fn only_waits(job: &JobInfo) -> bool {
    job.auto == Some(true) && job.stage == "source_wait"
}

/// The window's events: a request to close is held back while there are jobs.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let Some(closing) = window.try_state::<Closing>() else {
        return;
    };
    match closing.requested() {
        Request::Close => {}
        Request::Wait => api.prevent_close(),
        Request::Stop => {
            api.prevent_close();
            let window = window.clone();
            thread::spawn(move || window.state::<Closing>().stop(&window));
        }
        Request::Ask(words) => {
            api.prevent_close();
            let window = window.clone();
            thread::spawn(move || window.state::<Closing>().go_on(&window, &words));
        }
    }
}

impl<R: Runtime> Shown for Window<R> {
    /// 先不关闭 comes first, which makes it the default, and only a press on 停下并关闭 is a yes: Enter, Esc and closing
    /// the dialog all keep the window. That needs rfd itself, and its waiting show(): the dialog plugin, and on Linux
    /// rfd's other show() as well, report Esc as the second button.
    ///
    /// On Linux the dialog runs inside the app's own event loop: until it is answered the jobs go on, but the page
    /// stands still, and then catches up.
    fn ask(&self, words: &str) -> bool {
        let answer = MessageDialog::new()
            .set_level(MessageLevel::Warning)
            .set_title(TITLE)
            .set_description(words)
            .set_buttons(MessageButtons::OkCancelCustom(KEEP.into(), STOP.into()))
            .set_parent(self)
            .show();
        answer == MessageDialogResult::Custom(STOP.into())
    }

    /// On Linux the event loop stood still while the dialog was open, and a request to close waits in it. It takes its
    /// events in order, so what is asked of it now comes after that.
    fn settle(&self) {
        let (handled, wait) = mpsc::channel::<()>();
        if self.run_on_main_thread(move || drop(handled)).is_ok() {
            let _ = wait.recv_timeout(SETTLE_MAX);
        }
    }

    fn say_stopping(&self) {
        let _ = self.set_title(STOPPING);
    }

    /// Without another request to close.
    fn close(&self) {
        let _ = self.destroy();
    }
}

/// What the dialog says of the unfinished jobs, given their kinds in queue order.
fn words(kinds: &[String]) -> String {
    let sort = |kind: &str| match kind {
        kind if PAUSED.contains(&kind) => 0,
        "data_relocate" => 1,
        _ => 2,
    };
    let of = |n| names(&kinds.iter().filter(|kind| sort(kind) == n).collect::<Vec<_>>());
    let sorts = [0, 1, 2].map(of);
    let alone = sorts.iter().filter(|names| !names.is_empty()).count() == 1; // then they are named once
    let mut words = format!("还有后台任务没有做完：{}。", sorts.concat().join("、"));
    for (names, (stops, then)) in sorts.iter().zip(SAID) {
        let them = match (alone, names.len()) {
            (_, 0) => continue,
            (false, _) => names.join("、"),
            (true, 1) => "它".to_owned(),
            (true, _) => "它们".to_owned(),
        };
        words += &format!("关闭会{stops}{them}，{then}。");
    }
    words
}

/// The kinds' names as the pages show them, each once.
fn names(kinds: &[&String]) -> Vec<String> {
    let labels = wq_service::call("labels", json!({})).unwrap_or_default();
    let known = labels["job_kinds"].as_array().cloned().unwrap_or_default();
    let mut names: Vec<String> = vec![];
    for kind in kinds {
        let label = known.iter().find(|label| label["code"] == ***kind);
        let name = label.and_then(|label| label["label"].as_str()).unwrap_or(kind);
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::fake::Fake;

    /// A window whose user answers yes or no, and what happened to it and the queue, in order.
    struct Desk {
        yes: bool,
        queue: Arc<Fake>,
        asked: Mutex<Vec<String>>,
    }

    impl Desk {
        fn note(&self, what: &'static str) {
            self.queue.done.lock().unwrap().push(what);
        }
    }

    impl Shown for Desk {
        fn ask(&self, words: &str) -> bool {
            self.asked.lock().unwrap().push(words.to_owned());
            self.yes
        }

        fn settle(&self) {}

        fn say_stopping(&self) {
            self.note("title");
        }

        fn close(&self) {
            self.note("close");
        }
    }

    fn desk(yes: bool, queue: Fake) -> (Closing, Desk) {
        let queue = Arc::new(queue);
        let closing = Closing::of(queue.clone());
        let asked = Mutex::default();
        (closing, Desk { yes, queue, asked })
    }

    /// Asks to close, and lets the user answer.
    fn ask(closing: &Closing, desk: &Desk) {
        match closing.requested() {
            Request::Ask(words) => closing.go_on(desk, &words),
            other => panic!("the user was not asked: {other:?}"),
        }
    }

    #[test]
    fn without_jobs_the_window_closes_at_once() {
        let (closing, desk) = desk(true, Fake::of(&[]));
        assert_eq!(closing.requested(), Request::Close);
        assert_eq!(desk.queue.done(), [""; 0]);
    }

    #[test]
    fn a_no_leaves_the_jobs_and_the_window() {
        let (closing, desk) = desk(false, Fake::of(&["data_backfill"]));
        ask(&closing, &desk);
        assert_eq!(desk.queue.done(), [""; 0]);
        ask(&closing, &desk); // the next request asks again
        assert_eq!(desk.asked.lock().unwrap().len(), 2);
        desk.queue.jobs.lock().unwrap().clear();
        assert_eq!(closing.requested(), Request::Close);
    }

    #[test]
    fn a_yes_stops_the_jobs_then_closes() {
        let (closing, desk) = desk(true, Fake::of(&["data_update"]));
        ask(&closing, &desk);
        assert_eq!(desk.queue.done(), ["title", "stop_all", "close"]);
    }

    #[test]
    fn an_update_that_started_by_itself_and_only_waits_is_stopped_without_a_word() {
        let waits = |auto: bool, stage: &str| {
            let queue = Fake::of(&["data_update"]);
            let mut jobs = queue.jobs.lock().unwrap();
            jobs[0].auto = auto.then_some(true);
            jobs[0].stage = stage.into();
            drop(jobs);
            queue
        };
        let (closing, desk) = desk(true, waits(true, "source_wait"));
        assert_eq!(closing.requested(), Request::Stop);
        assert_eq!(closing.requested(), Request::Wait);
        closing.stop(&desk);
        assert_eq!(desk.queue.done(), ["title", "stop_all", "close"]);
        // While it downloads, or where the user started it, they are asked; so they are for a job beside it, by its name alone.
        for queue in [waits(true, "update_snapshot"), waits(false, "source_wait")] {
            assert!(matches!(Closing::of(Arc::new(queue)).requested(), Request::Ask(_)));
        }
        let both = waits(true, "source_wait");
        both.jobs.lock().unwrap().push(crate::jobs::sample("backtest"));
        assert_eq!(
            Closing::of(Arc::new(both)).requested(),
            Request::Ask(said(&["backtest"]))
        );
    }

    #[test]
    fn jobs_that_do_not_stop_in_time_do_not_keep_the_window() {
        let queue = Fake {
            stops: false,
            ..Fake::of(&["data_update"])
        };
        let (closing, desk) = desk(true, queue);
        ask(&closing, &desk);
        assert_eq!(desk.queue.done(), ["title", "stop_all", "close"]);
    }

    #[test]
    fn one_dialog_at_a_time_and_none_while_the_jobs_stop() {
        /// Asks to close again at every step; its user answers yes or no.
        struct Again<'a>(&'a Closing, Mutex<Vec<Request>>, bool);
        impl Again<'_> {
            fn request(&self) {
                self.1.lock().unwrap().push(self.0.requested());
            }
        }
        impl Shown for Again<'_> {
            fn ask(&self, _: &str) -> bool {
                self.request();
                self.2
            }
            fn settle(&self) {
                self.request();
            }
            fn say_stopping(&self) {
                self.request();
            }
            fn close(&self) {
                self.request();
            }
        }
        // Yes: while asking, stopping and closing. No: while asking, and until what was asked meanwhile is handled.
        for (yes, times, left) in [(true, 3, Phase::Stopping), (false, 2, Phase::Open)] {
            let (closing, _) = desk(yes, Fake::of(&["backtest"]));
            let Request::Ask(words) = closing.requested() else {
                panic!("the user was not asked");
            };
            let window = Again(&closing, Mutex::default(), yes);
            closing.go_on(&window, &words);
            let seen = window.1.into_inner().unwrap();
            assert_eq!(seen.len(), times);
            assert!(seen.iter().all(|request| *request == Request::Wait), "{seen:?}");
            assert_eq!(closing.phase(), left);
        }
    }

    fn said(kinds: &[&str]) -> String {
        words(&kinds.iter().map(|kind| (*kind).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn a_download_is_paused_and_goes_on_later() {
        for (kind, name) in [
            ("data_build", "首次建库"),
            ("data_backfill", "补齐历史"),
            ("data_extend", "扩大数据范围"),
        ] {
            let words = format!("还有后台任务没有做完：{name}。关闭会暂停它，已经下载的部分保留，下次打开后可以继续。");
            assert_eq!(said(&[kind]), words);
        }
    }

    #[test]
    fn data_on_its_way_stays_where_it_was_and_goes_on_later() {
        assert_eq!(
            said(&["data_relocate"]),
            "还有后台任务没有做完：更换数据目录。关闭会停下它，数据仍在原来的位置，下次可以接着做。"
        );
    }

    #[test]
    fn any_other_job_is_stopped_and_starts_again() {
        for (kind, name) in [
            ("backtest", "回测"),
            ("data_update", "每日更新"),
            ("data_own_import", "导入自己的数据"),
            ("a_kind_to_come", "a_kind_to_come"),
        ] {
            let words = format!("还有后台任务没有做完：{name}。关闭会停下它，下次要重新开始。");
            assert_eq!(said(&[kind]), words);
        }
    }

    #[test]
    fn several_jobs_are_named_once_each() {
        assert_eq!(
            said(&["data_build", "data_backfill"]),
            "还有后台任务没有做完：首次建库、补齐历史。关闭会暂停它们，已经下载的部分保留，下次打开后可以继续。"
        );
        assert_eq!(
            said(&["backtest", "backtest"]),
            "还有后台任务没有做完：回测。关闭会停下它，下次要重新开始。"
        );
        assert_eq!(
            said(&["backtest", "data_backfill", "data_relocate", "data_update"]),
            "还有后台任务没有做完：补齐历史、更换数据目录、回测、每日更新。\
             关闭会暂停补齐历史，已经下载的部分保留，下次打开后可以继续。\
             关闭会停下更换数据目录，数据仍在原来的位置，下次可以接着做。关闭会停下回测、每日更新，下次要重新开始。"
        );
    }
}
