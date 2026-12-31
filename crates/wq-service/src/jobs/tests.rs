//! The queue with operations made for these tests, each started as the page starts it (jobs_start).

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Barrier, Mutex, mpsc};

use schemars::JsonSchema;
use serde_json::{Value, json};

use super::record::KEPT;
use super::*;
use crate::call_in;
use crate::files::tests::{Folder, folder};
use crate::models::{SetupSaveRequest, SourceKind};

type Run = fn(JsonValue, &Context) -> Result<String, ErrorBody>;

const fn operation(name: &'static str, run: Run) -> Operation {
    Operation {
        name,
        request: <SetupSaveRequest as JsonSchema>::schema_name,
        result: <SetupSaveRequest as JsonSchema>::schema_name,
        schemas: |_| (),
        run,
        ported: true,
    }
}

/// Answers with the data root it works on and its request.
static ANSWERS: Operation = operation("data_update", |request, context| {
    let home = context.home.as_ref().unwrap().display();
    Ok(json!({"home": home.to_string(), "request": request.to_json()}).to_string())
});

/// Goes on until it is stopped, telling how far it is, also after that.
static WAITS: Operation = operation("data_build", |_, context| {
    let numbers = [("done", 1_usize), ("total", 4), ("eta_seconds", 30)];
    let mut params: Params = numbers.map(|(name, n)| (name.to_string(), Some(n.into()))).into();
    params.insert("code".into(), Some("600000.SH".into()));
    context.progress.report("build_stocks", 0.25, params.clone());
    let stopped = context.progress.wait(Duration::from_secs(60));
    context.progress.report("build_stocks", 0.5, params);
    stopped.map(|()| "{}".into())
});

static FAILS: Operation = operation("backtest", |_, _| Err(failure_of_a_backtest()));

static PANICS: Operation = operation("data_relocate", |_, _| panic!("out of range"));

/// Writes a version for 0.8 seconds, whether it is to stop or not, and ends a moment later.
static COMMITS: Operation = operation("data_own_import", |_, context| {
    writes(context, 800)?;
    thread::sleep(Duration::from_millis(50));
    Ok(json!({"stopped": context.progress.check().is_err()}).to_string())
});

fn writes(context: &Context, milliseconds: u64) -> Result<(), ErrorBody> {
    let _committing = context.progress.commit()?;
    context.progress.report("own_commit", 0.9, Params::new());
    thread::sleep(Duration::from_millis(milliseconds));
    Ok(())
}

/// Hears nothing for a second.
static DEAF: Operation = operation("data_backfill", |_, context| {
    context.progress.report("build_merge", 0.5, Params::new());
    thread::sleep(Duration::from_secs(1));
    context.progress.check()?;
    Ok("{}".into())
});

fn find_made(kind: &str) -> Option<&'static Operation> {
    let made = [&ANSWERS, &WAITS, &FAILS, &PANICS, &COMMITS, &DEAF];
    made.into_iter().find(|operation| operation.name == kind)
}

fn failure_of_a_backtest() -> ErrorBody {
    let mut failure = ErrorBody::one(Exit::NotFound, "unknown_strategy", "no strategy nope");
    failure.detail[0].hint = Some("没有这个策略".into());
    failure
}

/// The App with its settings in base and the data root base/data; how long stop_all waits, in milliseconds.
fn app(base: &Path, patience: (u64, u64)) -> Context {
    let settings = base.join("settings.json");
    let (stop, commit) = patience;
    let patience = (Duration::from_millis(stop), Duration::from_millis(commit));
    Context {
        home: Some(base.join("data")),
        jobs: Some(Arc::new(Queue::new(&settings, find_made, patience))),
        settings: Some(settings),
        ..Context::default()
    }
}

/// The App in a folder of the test's own.
fn fresh(name: &str) -> (Folder, Context) {
    let base = folder(name);
    let app = app(&base, (5_000, 5_000));
    (base, app)
}

/// The same App, with the data root as its default: data_relocate is refused where it is named.
fn unnamed(app: Context) -> Context {
    Context {
        default_home: app.home.clone(),
        home: None,
        ..app
    }
}

fn queue(app: &Context) -> &Arc<Queue> {
    app.jobs.as_ref().unwrap()
}

fn start(app: &Context, kind: &str) -> i64 {
    let started = call_in(app, "jobs_start", json!({"kind": kind})).unwrap();
    started["id"].as_i64().unwrap()
}

fn show(app: &Context, id: i64) -> Value {
    call_in(app, "jobs_show", json!({"id": id})).unwrap()
}

fn cancel(app: &Context, id: i64) -> Value {
    call_in(app, "jobs_cancel", json!({"id": id})).unwrap()
}

fn code(refused: Result<Value, Value>) -> Value {
    refused.unwrap_err()["detail"][0]["code"].clone()
}

/// The job once it is so; fails after ten seconds.
fn until(app: &Context, id: i64, is: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..1000 {
        let job = show(app, id);
        if is(&job) {
            return job;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("still {}", show(app, id));
}

fn ended(app: &Context, id: i64) -> Value {
    until(app, id, |job| !job["ended_at"].is_null())
}

fn at(app: &Context, id: i64, stage: &str) -> Value {
    until(app, id, |job| job["stage"] == stage)
}

fn outcome(job: &Value) -> (&str, &str) {
    (job["state"].as_str().unwrap(), job["stage"].as_str().unwrap())
}

/// (id, state, position) of each job listed.
fn listed(app: &Context) -> Vec<(i64, String, Option<i64>)> {
    let list = call_in(app, "jobs_list", json!({})).unwrap();
    let row = |job: &Value| {
        let state = job["state"].as_str().unwrap().to_string();
        (job["id"].as_i64().unwrap(), state, job["position"].as_i64())
    };
    list["jobs"].as_array().unwrap().iter().map(row).collect()
}

/// The settings name the data root, and another one while the job waits.
#[test]
fn a_job_works_on_the_data_root_in_use_when_it_was_started() {
    let (base, app) = fresh("jobs-home");
    let app = Context { home: None, ..app };
    let choose = |name| {
        let home = json!({"home": base.join(name)});
        fs::write(base.join("settings.json"), home.to_string()).unwrap();
        call_in(&app, "setup_status", json!({})).unwrap()["home"].clone()
    };
    let home = choose("data");
    let first = start(&app, "data_build");
    let request = json!({"kind": "data_update", "request": {"years": 3}});
    let id = call_in(&app, "jobs_start", request).unwrap()["id"].as_i64().unwrap();
    assert_ne!(choose("other"), home);
    cancel(&app, first);
    let job = ended(&app, id);
    assert_eq!((&job["state"], &job["home"]), (&json!("succeeded"), &home));
    let result = call_in(&app, "jobs_result", json!({"id": id})).unwrap();
    assert_eq!(result, json!({"home": home, "request": r#"{"years":3}"#}));
}

/// The result is the operation's text as it is, its keys in its order.
#[test]
fn a_result_is_the_text_its_operation_gives() {
    let (_base, app) = fresh("jobs-text");
    let id = start(&app, "data_update");
    ended(&app, id);
    let (text, _) = crate::call_text(&app, "jobs_result", json!({"id": id}));
    let direct = (ANSWERS.run)(JsonValue::parse("{}").unwrap(), &app).unwrap();
    assert_eq!(text, direct);
}

#[test]
fn jobs_run_one_at_a_time_and_the_others_wait_numbered_in_the_order_they_came() {
    let (_base, app) = fresh("jobs-order");
    let ids = [(); 3].map(|()| start(&app, "data_build"));
    at(&app, 1, "build_stocks");
    let row = |id, state: &str, position| (id, state.to_string(), position);
    let waiting = [
        row(1, "running", None),
        row(2, "queued", Some(1)),
        row(3, "queued", Some(2)),
    ];
    assert_eq!((ids, listed(&app)), ([1, 2, 3], waiting.to_vec()));

    let before = show(&app, 3);
    assert_eq!(before["params"], json!({"position": 2}));
    cancel(&app, 1);
    at(&app, 2, "build_stocks");
    let moved = show(&app, 3);
    assert_eq!(moved["params"], json!({"position": 1}));
    assert!(
        moved["seq"].as_i64() > before["seq"].as_i64(),
        "a page takes only a newer seq"
    );
    queue(&app).stop_all();
}

#[test]
fn a_running_job_that_is_cancelled_says_so_until_it_has_stopped() {
    let (_base, app) = fresh("jobs-cancel");
    let id = start(&app, "data_backfill");
    at(&app, id, "build_merge");
    assert_eq!(outcome(&cancel(&app, id)), ("running", "cancelling"));
    let job = ended(&app, id);
    assert_eq!(outcome(&job), ("cancelled", "cancelled"));
    assert_eq!(job["error"]["name"], "INTERRUPTED");
}

/// A page that cancels a build may start the next one at once.
#[test]
fn a_job_started_while_a_cancelled_one_still_stops_waits_for_it() {
    let (_base, app) = fresh("jobs-again");
    let slow = start(&app, "data_backfill");
    at(&app, slow, "build_merge");
    cancel(&app, slow);
    let next = start(&app, "data_update");
    assert_eq!(show(&app, next)["state"], "queued");
    let (next, slow) = (ended(&app, next), show(&app, slow));
    assert_eq!(next["state"], "succeeded");
    assert!(next["started_at"].as_str() >= slow["ended_at"].as_str());
}

#[test]
fn a_queued_job_that_is_cancelled_never_starts() {
    let (_base, app) = fresh("jobs-never");
    let (first, second) = (start(&app, "data_build"), start(&app, "data_update"));
    let job = cancel(&app, second);
    assert_eq!(
        (outcome(&job), &job["started_at"]),
        (("cancelled", "cancelled"), &Value::Null)
    );
    cancel(&app, first);
    ended(&app, first);
    assert_eq!(cancel(&app, second), job, "a finished one stays as it is");
}

#[test]
fn only_a_job_that_succeeds_ends_with_all_of_it_done() {
    let (_base, app) = fresh("jobs-fraction");
    let cancelled = start(&app, "data_build");
    at(&app, cancelled, "build_stocks");
    cancel(&app, cancelled);
    let (failed, succeeded) = (start(&app, "backtest"), start(&app, "data_update"));
    for (id, fraction) in [(cancelled, 0.25), (failed, 0.0), (succeeded, 1.0)] {
        assert_eq!(ended(&app, id)["fraction"], fraction, "{id}");
    }
}

#[test]
fn a_failed_job_answers_as_its_operation_does_and_says_why() {
    let (_base, app) = fresh("jobs-failed");
    let id = start(&app, "backtest");
    let job = ended(&app, id);
    assert_eq!(
        (outcome(&job), &job["params"]),
        (("failed", "failed"), &json!({"reason": "没有这个策略"}))
    );
    let answer = call_in(&app, "jobs_result", json!({"id": id})).unwrap_err();
    assert_eq!(answer, serde_json::to_value(failure_of_a_backtest()).unwrap());
}

#[test]
fn a_job_whose_operation_panics_fails_and_the_next_one_runs() {
    let (_base, app) = fresh("jobs-panic");
    let app = unnamed(app);
    let (id, next) = (start(&app, "data_relocate"), start(&app, "data_update"));
    let job = ended(&app, id);
    assert_eq!(
        (outcome(&job), &job["error"]["name"]),
        (("failed", "crashed"), &json!("INTERNAL"))
    );
    assert_eq!(job["error"]["message"], "the job stopped: out of range");
    assert_eq!(ended(&app, next)["state"], "succeeded");
}

#[test]
fn an_unfinished_job_has_no_result_and_an_unknown_one_is_named() {
    let (_base, app) = fresh("jobs-none");
    let id = start(&app, "data_build");
    assert_eq!(code(call_in(&app, "jobs_result", json!({"id": id}))), "job_unfinished");
    for operation in ["jobs_show", "jobs_cancel", "jobs_result"] {
        let refused = call_in(&app, operation, json!({"id": 9})).unwrap_err();
        assert_eq!(
            (&refused["exit"], &refused["detail"][0]["code"]),
            (&json!(3), &json!("unknown_job"))
        );
        assert_eq!(refused["detail"][0]["loc"], json!(["id"]), "{operation}");
    }
    queue(&app).stop_all();
}

#[test]
fn a_request_is_checked_when_the_job_is_started_its_errors_under_request() {
    let (base, app) = fresh("jobs-checked");
    let request = json!({"kind": "data_update", "request": {"years": 2, "other": 1}});
    let refused = call_in(&app, "jobs_start", request).unwrap_err();
    let locs: Vec<&Value> = refused["detail"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["loc"])
        .collect();
    assert_eq!(locs, [&json!(["request", "years"]), &json!(["request", "other"])]);
    assert!(!base.join("jobs").exists(), "nothing is kept of it");
}

/// The browser tests go by the list of operations: one that needs a backtest job runs once backtest is ported. The
/// request is one no operation takes, so nothing starts.
#[test]
fn a_kind_can_be_started_exactly_when_its_operation_is_ported() {
    let base = folder("jobs-real-kinds");
    let app = Context {
        jobs: Some(Queue::beside(&base.join("settings.json"))),
        ..Context::default()
    };
    let schema = call_in(&app, "schema", json!({})).unwrap();
    let kinds = &schema["$defs"]["JobStartRequest"]["properties"]["kind"]["enum"];
    let kinds: Vec<&str> = kinds.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(kinds.contains(&"backtest"));
    for kind in kinds {
        let request = json!({"kind": kind, "request": {"no such field": 1}});
        let can_start = code(call_in(&app, "jobs_start", request)) != "not_ported";
        assert!(operations::listed().contains(&(kind, can_start)), "{kind}: {can_start}");
    }
}

#[test]
fn without_a_queue_there_are_no_jobs() {
    let app = Context::default();
    for operation in ["jobs_show", "jobs_cancel", "jobs_result"] {
        assert_eq!(
            code(call_in(&app, operation, json!({"id": 1}))),
            "no_job_queue",
            "{operation}"
        );
    }
    assert_eq!(listed(&app), []);
}

#[test]
fn closing_interrupts_every_job_and_takes_no_more() {
    let (_base, app) = fresh("jobs-closing");
    let (running, queued) = (start(&app, "data_build"), start(&app, "data_update"));
    at(&app, running, "build_stocks");
    assert_eq!(queue(&app).unfinished().len(), 2);
    assert!(queue(&app).stop_all());
    for (id, goes_on) in [(running, true), (queued, false)] {
        let job = show(&app, id);
        assert_eq!(outcome(&job), ("cancelled", "interrupted"));
        assert_eq!(job["params"]["more"] != "", goes_on, "{job}");
    }
    assert!(queue(&app).unfinished().is_empty());
    let refused = call_in(&app, "jobs_start", json!({"kind": "data_update"})).unwrap_err();
    assert_eq!(refused["detail"][0]["hint"], CLOSING);
}

/// A page offers to cancel it only while that does something, and hears of each change.
#[test]
fn a_job_can_be_cancelled_until_it_writes_a_version_or_is_to_stop() {
    let _alone = LISTENS.lock().unwrap_or_else(PoisonError::into_inner);
    let told: Arc<Mutex<Vec<JobInfo>>> = Arc::default();
    let heard = told.clone();
    events::listen(Box::new(move |job| {
        if job.home.as_deref() == Some("cancellable") {
            heard.lock().unwrap().push(job.clone());
        }
    }));
    let (_base, app) = fresh("jobs-cancellable");
    let waits = start(&app, "data_build");
    let writes = queue(&app).submit(&COMMITS, Object::new(), app.clone(), "cancellable".into(), None);
    let writes = writes.unwrap().id;
    assert_eq!(at(&app, waits, "build_stocks")["cancellable"], json!(true));
    assert_eq!(cancel(&app, waits)["cancellable"], json!(false));
    until(&app, writes, |_| {
        told.lock().unwrap().iter().any(|job| job.stage == "done")
    });
    events::stop_listening();

    let mut told = told.lock().unwrap().clone();
    told.sort_by_key(|job| job.seq);
    let mut cancellable: Vec<Option<bool>> = told.iter().map(|job| job.cancellable).collect();
    cancellable.dedup();
    assert_eq!(cancellable, [Some(true), Some(false), Some(true), None]);
    let at_once = |job: &JobInfo| job.cancellable == Some(false) && job.stage != "own_commit";
    assert!(told.iter().any(at_once), "only its next stage tells");
}

/// Its 0.8 seconds outlast the 0.5 a job is given to stop, which start anew once it is written.
#[test]
fn closing_waits_longer_for_a_version_that_is_being_written() {
    let base = folder("jobs-commit");
    let app = app(&base, (500, 5_000));
    start(&app, "data_own_import");
    at(&app, 1, "own_commit");
    assert!(queue(&app).stop_all());
    assert_eq!(show(&app, 1)["state"], "succeeded");
    assert_eq!(
        call_in(&app, "jobs_result", json!({"id": 1})),
        Ok(json!({"stopped": true}))
    );
}

#[test]
fn closing_gives_up_on_a_job_that_does_not_stop_in_time() {
    let base = folder("jobs-deaf");
    let app = app(&base, (50, 5_000));
    let id = start(&app, "data_backfill");
    at(&app, id, "build_merge");
    let asked = Instant::now();
    assert!(!queue(&app).stop_all());
    assert!(asked.elapsed() < Duration::from_millis(900), "{:?}", asked.elapsed());
    ended(&app, id); // until then it writes in the folder
}

#[test]
fn closing_waits_no_longer_for_a_job_that_goes_on_after_its_version() {
    static GOES_ON: Operation = operation("backtest", |_, context| {
        writes(context, 200)?;
        thread::sleep(Duration::from_secs(1));
        Ok("{}".into())
    });
    let base = folder("jobs-after-commit");
    let app = app(&base, (50, 5_000));
    let id = submit(&app, &GOES_ON);
    at(&app, id, "own_commit");
    let asked = Instant::now();
    assert!(!queue(&app).stop_all());
    assert!(asked.elapsed() < Duration::from_millis(1_100), "{:?}", asked.elapsed());
    ended(&app, id); // until then it writes in the folder
}

#[test]
fn a_job_that_was_cancelled_stays_so_when_the_app_closes() {
    let (_base, app) = fresh("jobs-cancel-close");
    let id = start(&app, "data_backfill");
    at(&app, id, "build_merge");
    cancel(&app, id);
    assert!(queue(&app).stop_all());
    assert_eq!(outcome(&show(&app, id)), ("cancelled", "cancelled"));
}

#[test]
fn a_job_that_is_to_stop_writes_no_version() {
    let (_base, app) = fresh("jobs-no-commit");
    static STARTED: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);
    static LATE: Operation = operation("backtest", |_, context| {
        let stopped = context.progress.wait(Duration::from_secs(60)).is_err();
        let refused = context
            .progress
            .commit()
            .is_err_and(|error| error.exit == Exit::Interrupted);
        STARTED
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .send(stopped && refused)
            .unwrap();
        context.progress.check()?;
        Ok("{}".into())
    });
    let (sender, receiver) = mpsc::channel();
    *STARTED.lock().unwrap() = Some(sender);
    let job = queue(&app)
        .submit(&LATE, Object::new(), app.clone(), "data".into(), None)
        .unwrap();
    cancel_running(&app, job.id);
    assert_eq!(receiver.recv_timeout(Duration::from_secs(10)), Ok(true));
}

fn cancel_running(app: &Context, id: i64) {
    until(app, id, |job| job["state"] == "running");
    cancel(app, id);
}

#[test]
fn an_idle_queue_closes_for_an_update_and_opens_again() {
    let (_base, app) = fresh("jobs-idle");
    let id = start(&app, "data_build");
    assert!(!queue(&app).close_if_idle());
    cancel(&app, id);
    ended(&app, id);
    start(&app, "data_update"); // it was not closed
    ended(&app, 2);
    assert!(queue(&app).close_if_idle());
    assert_eq!(
        code(call_in(&app, "jobs_start", json!({"kind": "data_update"}))),
        "no_job_queue"
    );
    queue(&app).reopen();
    assert_eq!(start(&app, "data_update"), 3);
    ended(&app, 3);
}

/// The record of a job, as a WeQuant that was killed leaves it.
fn left_running(base: &Path, id: i64) {
    let app = app(base, (0, 0));
    let job = Job {
        state: JobState::Running,
        position: None,
        ..queue(&app)
            .first_record(&Live::default(), "data_build", "data".into(), Object::new(), false)
            .unwrap()
    };
    fs::write(
        base.join(format!("jobs/{id}.json")),
        serde_json::to_vec(&Job { id, ..job }).unwrap(),
    )
    .unwrap();
}

#[test]
fn a_job_that_a_crash_cut_short_is_interrupted() {
    let (base, app) = fresh("jobs-crash");
    left_running(&base, 1);
    let job = show(&app, 1);
    assert_eq!(outcome(&job), ("cancelled", "interrupted"));
    let kept: Value = serde_json::from_slice(&fs::read(base.join("jobs/1.json")).unwrap()).unwrap();
    assert_eq!(kept["ended_at"], job["ended_at"], "the record says so too");
}

#[test]
fn a_job_that_a_crash_cut_short_is_interrupted_also_while_a_new_one_runs() {
    let (base, app) = fresh("jobs-crash-running");
    left_running(&base, 1);
    let id = start(&app, "data_build");
    at(&app, id, "build_stocks");
    assert_eq!(outcome(&show(&app, 1)), ("cancelled", "interrupted"));
    queue(&app).stop_all();
}

#[test]
fn a_number_is_never_given_twice() {
    let (base, app) = fresh("jobs-numbers");
    fs::create_dir(base.join("jobs")).unwrap();
    for name in [
        "7.json",
        "9.result.json",
        "x.json",
        "012.json",
        "11.txt",
        "9999999999999999.json", // no JavaScript number holds each of 16 digits
    ] {
        fs::write(base.join("jobs").join(name), "damaged").unwrap();
    }
    assert_eq!(start(&app, "data_update"), 10);
    ended(&app, 10);
    assert_eq!(listed(&app), [(10, "succeeded".to_string(), None)]);
    fs::remove_dir_all(base.join("jobs")).unwrap();
    assert_eq!(start(&app, "data_build"), 11, "the record of a finished job is gone");
    at(&app, 11, "build_stocks"); // its record is not written again
    fs::remove_file(base.join("jobs/11.json")).unwrap();
    assert_eq!(start(&app, "data_update"), 12, "that of an unfinished one is");
    queue(&app).stop_all();
}

#[test]
fn only_the_newest_finished_jobs_are_kept() {
    let (base, app) = fresh("jobs-kept");
    let blocker = start(&app, "data_build");
    let last = 1 + KEPT as i64;
    for _ in 1..last {
        start(&app, "data_update");
    }
    cancel(&app, blocker);
    ended(&app, last);
    assert_eq!(start(&app, "data_update"), last + 1);
    ended(&app, last + 1);
    let ids: Vec<i64> = listed(&app).iter().map(|(id, ..)| *id).collect();
    assert_eq!(ids, (3..=last + 1).rev().collect::<Vec<i64>>());
    assert!(!base.join("jobs/2.result.json").exists() && base.join("jobs/3.result.json").exists());
    assert_eq!(code(call_in(&app, "jobs_show", json!({"id": 2}))), "unknown_job");
}

#[test]
fn the_finished_jobs_of_another_data_root_are_not_listed() {
    let (base, app) = fresh("jobs-other-home");
    start(&app, "data_update");
    ended(&app, 1);
    let elsewhere = Context {
        home: Some(base.join("other")),
        ..app.clone()
    };
    start(&app, "data_build");
    assert_eq!(listed(&elsewhere).iter().map(|(id, ..)| *id).collect::<Vec<_>>(), [2]);
    assert_eq!(listed(&app).iter().map(|(id, ..)| *id).collect::<Vec<_>>(), [2, 1]);
    queue(&app).stop_all();
}

/// A folder in the way of a file keeps it from being written.
#[test]
fn a_job_the_disk_does_not_take_is_known_as_long_as_the_app_is_open() {
    let (base, app) = fresh("jobs-disk");
    let blocker = start(&app, "data_build");
    let ids = [(); 2].map(|()| start(&app, "data_update"));
    fs::create_dir(base.join("jobs/2.result.json")).unwrap();
    fs::remove_file(base.join("jobs/3.json")).unwrap();
    fs::create_dir(base.join("jobs/3.json")).unwrap();
    cancel(&app, blocker);
    for id in ids {
        assert_eq!(ended(&app, id)["state"], "succeeded", "{id}");
        assert!(call_in(&app, "jobs_result", json!({"id": id})).is_ok(), "{id}");
    }
    assert_eq!(listed(&app).len(), 3);
}

#[test]
fn a_job_whose_result_the_disk_did_not_take_is_still_done_when_the_app_opens_again() {
    let (base, app) = fresh("jobs-disk-reopened");
    let blocker = start(&app, "data_build");
    let id = start(&app, "data_update");
    fs::create_dir(base.join(format!("jobs/{id}.result.json"))).unwrap();
    cancel(&app, blocker);
    let done = ended(&app, id);

    let reopened = self::app(&base, (0, 0));
    assert_eq!(outcome(&done), ("succeeded", "done"));
    assert_eq!(show(&reopened, id), done);
    assert_eq!(
        code(call_in(&reopened, "jobs_result", json!({"id": id}))),
        "job_result_unreadable"
    );
}

/// A result is asked for right after its job: a page goes on with it.
#[test]
fn a_result_is_kept_while_the_app_is_open_and_after_that_its_file_has_to_read() {
    let (base, app) = fresh("jobs-reopened");
    let done = [(); 3].map(|()| start(&app, "data_update"));
    let failed = start(&app, "backtest");
    ended(&app, failed);
    fs::write(base.join("jobs/2.result.json"), r#"{"home": "/da"#).unwrap();
    fs::remove_file(base.join("jobs/3.result.json")).unwrap();
    let result = |app: &Context, id: i64| call_in(app, "jobs_result", json!({"id": id}));
    let known = done.map(|id| result(&app, id).unwrap());

    let reopened = self::app(&base, (0, 0));
    assert_eq!(result(&reopened, 1).unwrap(), known[0]);
    for id in [2, 3] {
        let refused = result(&reopened, id).unwrap_err();
        let first = &refused["detail"][0];
        assert_eq!(
            (&refused["exit"], &first["code"], &first["loc"]),
            (&json!(3), &json!("job_result_unreadable"), &json!(["id"])),
        );
        assert_eq!(show(&reopened, id)["state"], "succeeded");
    }
    assert_eq!(result(&reopened, failed), result(&app, failed));
}

#[test]
fn a_stage_says_how_far_it_is_and_how_long_it_takes() {
    let (_base, app) = fresh("jobs-stage");
    let id = start(&app, "data_build");
    let job = at(&app, id, "build_stocks");
    assert_eq!((&job["fraction"], &job["eta_seconds"]), (&json!(0.25), &json!(30.0)));
    assert_eq!(job["text"], "正在下载 600000.SH 的行情（已完成 1/4 只）");
    assert_eq!(job["params"], json!({"done": 1, "total": 4, "code": "600000.SH"}));
    queue(&app).stop_all();
}

/// Kept by a test that listens: the listener is the process's.
pub(crate) static LISTENS: Mutex<()> = Mutex::new(());

#[test]
fn every_change_is_told_and_success_only_once_the_result_can_be_read() {
    let _alone = LISTENS.lock().unwrap_or_else(PoisonError::into_inner);
    let (base, app) = fresh("jobs-told");
    let home = json!(base.join("data").display().to_string());
    type Changes = BTreeMap<i64, Vec<(i64, String, bool)>>; // of each job: seq, stage, its result is on the disk
    let told: Arc<Mutex<Changes>> = Arc::default();
    let (record, result) = (base.join("jobs"), told.clone());
    events::listen(Box::new(move |job| {
        if json!(job.home) == home {
            let kept = record.join(format!("{}.result.json", job.id)).exists();
            let change = (job.seq, job.stage.clone(), kept);
            result.lock().unwrap().entry(job.id).or_default().push(change);
        }
    }));
    let first = start(&app, "data_build");
    at(&app, first, "build_stocks");
    let second = start(&app, "data_update");
    cancel(&app, first);
    let done = |id| {
        told.lock()
            .unwrap()
            .get(&id)
            .is_some_and(|told| told.iter().any(|(_, stage, _)| stage == "done"))
    };
    until(&app, second, |_| done(second)); // it is told a moment after jobs_show knows it
    events::stop_listening();
    let mut told = told.lock().unwrap().clone();
    told.values_mut().for_each(|changes| changes.sort());
    let stages = |id: i64| {
        told[&id]
            .iter()
            .map(|(_, stage, kept)| (stage.as_str(), *kept))
            .collect::<Vec<_>>()
    };
    let cancelled = ["queued", "start", "build_stocks", "cancelling", "cancelled"];
    assert_eq!(stages(first), cancelled.map(|stage| (stage, false)));
    assert_eq!(stages(second), [("queued", false), ("start", false), ("done", true)]);
}

/// Another WeQuant in base: this test program again, as a process of its own that runs one job until it is killed.
fn another_process(base: &Path) -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "jobs::tests::as_another_process", "--nocapture"])
        .env("WQ_JOBS_IN", base)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.map_while(Result::ok).any(|line| line.ends_with("it runs")));
    child
}

#[test]
fn as_another_process() {
    if let Some(base) = std::env::var_os("WQ_JOBS_IN") {
        let app = app(Path::new(&base), (0, 0));
        let id = start(&app, "data_build");
        at(&app, id, "build_stocks");
        println!("it runs");
        thread::sleep(Duration::from_secs(60)); // no longer, if this test's own process dies
    }
}

#[test]
fn a_start_waits_while_another_wequant_marks_interrupted_jobs() {
    let (base, app) = fresh("jobs-moment");
    let marking = Records(base.join("jobs")).lock().unwrap();
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            drop(marking);
        });
        ended(&app, start(&app, "data_update"));
    });
}

/// Its record cannot be written: the folder takes no new file.
#[cfg(unix)]
#[test]
fn a_start_that_fails_does_not_keep_another_wequant_out() {
    use std::os::unix::fs::PermissionsExt;
    let base = folder("jobs-refused");
    let [app, other] = [(); 2].map(|()| self::app(&base, (0, 0)));
    ended(&app, start(&app, "data_update"));
    let mode = |mode| fs::set_permissions(base.join("jobs"), fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    let refused = call_in(&app, "jobs_start", json!({"kind": "data_update"}));
    mode(0o755);
    if refused.is_err() {
        ended(&other, start(&other, "data_update")); // root writes anywhere
    }
}

fn busy() -> ErrorBody {
    ErrorBody::one(Exit::Locked, "store_busy", "a job runs")
}

#[test]
fn a_job_started_while_an_operation_has_the_queue_runs_after_it() {
    let (_base, app) = fresh("jobs-between");
    let between = queue(&app).between_jobs(busy).unwrap();
    let (first, second) = (start(&app, "data_update"), start(&app, "data_update"));
    thread::sleep(Duration::from_millis(200));
    let waiting = [
        (first, "queued".to_string(), Some(1)),
        (second, "queued".to_string(), Some(2)),
    ];
    assert_eq!(listed(&app), waiting);
    drop(between);
    for id in [first, second] {
        assert_eq!(ended(&app, id)["state"], "succeeded");
    }
}

/// The other window's start is not kept for later; once the operation is over it succeeds.
#[test]
fn another_wequant_starts_no_job_while_an_operation_has_the_queue() {
    let base = folder("jobs-between-two");
    let [app, other] = [(); 2].map(|()| self::app(&base, (5_000, 5_000)));
    let between = queue(&app).between_jobs(busy).unwrap();
    // a job that comes and goes meanwhile does not let the other one in
    cancel(&app, start(&app, "data_update"));
    let started = call_in(&other, "jobs_start", json!({"kind": "data_update"}));
    assert_eq!(code(started), "no_job_queue");
    assert_eq!(listed(&other).len(), 1, "no record of the job that was not taken");
    drop(between);
    assert_eq!(ended(&other, start(&other, "data_update"))["state"], "succeeded");
    assert_eq!(listed(&app).len(), 2);
}

#[test]
fn an_operation_has_the_queue_only_while_there_is_no_job() {
    let base = folder("jobs-between-busy");
    let [app, other] = [(); 2].map(|()| self::app(&base, (5_000, 5_000)));
    let running = start(&app, "data_build");
    at(&app, running, "build_stocks");
    for app in [&app, &other] {
        assert_eq!(queue(app).between_jobs(busy).unwrap_err(), busy());
    }
    assert_eq!(show(&app, running)["state"], "running");
    cancel(&app, running);
    ended(&app, running);
    let between = queue(&other).between_jobs(busy).unwrap();
    for app in [&app, &other] {
        assert_eq!(queue(app).between_jobs(busy).unwrap_err(), busy(), "one at a time");
    }
    drop(between);
    drop(queue(&app).between_jobs(busy).unwrap());
}

/// Before the window goes, and before an update is installed.
#[test]
fn closing_waits_for_the_operation_that_has_the_queue_and_that_hears_it() {
    let ways: [fn(&Queue) -> bool; 2] = [Queue::stop_all, Queue::close_if_idle];
    for (n, close) in ways.into_iter().enumerate() {
        let (_base, app) = fresh(&format!("jobs-between-closing-{n}"));
        let between = queue(&app).between_jobs(busy).unwrap();
        thread::scope(|scope| {
            let ended = scope.spawn(|| {
                while !queue(&app).is_closed() {
                    thread::sleep(Duration::from_millis(5));
                }
                thread::sleep(Duration::from_millis(300));
                let ended = Instant::now(); // before the closing one can hear of it
                drop(between);
                ended
            });
            assert!(close(queue(&app)));
            assert!(Instant::now() >= ended.join().unwrap());
        });
        assert_eq!(queue(&app).between_jobs(busy).unwrap_err(), closing());
    }
}

#[test]
fn an_update_that_starts_by_itself_waits_for_a_build_and_not_for_history_or_a_backtest() {
    let (_base, app) = fresh("jobs-ahead");
    let ahead = || queue(&app).ahead_of_update("data");
    assert!(ahead() == Ahead::Nothing);
    let build = start(&app, "data_build");
    assert!(ahead() == Ahead::Busy);
    cancel(&app, build);
    ended(&app, build);
    let history = start(&app, "data_backfill");
    start(&app, "backtest");
    assert!(ahead() == Ahead::Nothing);
    ended(&app, history);
}

/// Both start a job at the same moment, time and again.
#[test]
fn of_two_wequants_that_start_a_job_at_once_one_does() {
    let base = folder("jobs-race");
    let apps = [(); 2].map(|()| app(&base, (5_000, 5_000)));
    for round in [1, 4, 7, 10] {
        let ready = Barrier::new(2);
        let started = thread::scope(|scope| {
            let both = apps.each_ref().map(|app| {
                let ready = &ready;
                scope.spawn(move || {
                    ready.wait();
                    call_in(app, "jobs_start", json!({"kind": "data_build"}))
                })
            });
            both.map(|one| one.join().unwrap())
        });
        let winner = started.iter().position(Result::is_ok).expect("one starts");
        let (won, lost) = (&started[winner], &started[1 - winner]);
        assert_eq!(won.as_ref().unwrap()["id"], round);
        assert_eq!(lost.as_ref().unwrap_err()["detail"][0]["hint"], ANOTHER);
        cancel(&apps[winner], round);
        ended(&apps[winner], round);
        ended(&apps[winner], start(&apps[winner], "data_update"));
        ended(&apps[1 - winner], start(&apps[1 - winner], "data_update"));
    }
}

#[test]
fn two_wequants_at_once_keep_out_of_each_other_s_jobs() {
    let (base, app) = fresh("jobs-two");
    let mut other = another_process(&base);
    assert_eq!((listed(&app), queue(&app).unfinished().len()), (vec![], 0));
    assert_eq!(outcome(&show(&app, 1)), ("running", "start"), "as its record has it");
    for (operation, request) in [
        ("jobs_start", json!({"kind": "data_update"})),
        ("jobs_cancel", json!({"id": 1})),
    ] {
        let refused = call_in(&app, operation, request).unwrap_err();
        assert_eq!(refused["detail"][0]["hint"], ANOTHER, "{operation}");
    }
    assert!(queue(&app).close_if_idle() && queue(&app).stop_all());
    assert_eq!(show(&app, 1)["state"], "running");

    queue(&app).reopen();
    other.kill().unwrap();
    other.wait().unwrap();
    let job = at(&app, 1, "interrupted"); // Windows may free the lock of a process a moment after its end
    assert_eq!(job["state"], "cancelled");
    assert_eq!(start(&app, "data_update"), 2);
    assert_eq!(ended(&app, 2)["state"], "succeeded");
}

/// Adds history to its data root, where each run leaves a file: the first one goes on until it is stopped, and then
/// for 0.3 seconds more; the next one ends.
static EXTENDS: Operation = operation("data_extend", |_, context| {
    let runs = context.home.as_ref().unwrap();
    let first = !runs.exists();
    fs::create_dir_all(runs).unwrap();
    fs::write(runs.join(runs_of(runs).to_string()), "").unwrap();
    for done in [0.0, 0.4, 0.5] {
        context.progress.report("build_stocks", done, Params::new());
    }
    if first && context.progress.wait(Duration::from_secs(60)).is_err() {
        thread::sleep(Duration::from_millis(300));
        context.progress.check()?;
    }
    Ok("{}".into())
});

/// An update, a backtest, one that is computed again and one with several values, each going on until it is stopped.
static UPDATES: Operation = operation("data_update", waits);
static BACKTESTS: Operation = operation("backtest", waits);
static RERUNS: Operation = operation("runs_rerun", waits);
static SWEEPS: Operation = operation("backtest_sweep", waits);

fn waits(_: JsonValue, context: &Context) -> Result<String, ErrorBody> {
    context.progress.wait(Duration::from_secs(60)).map(|()| "{}".into())
}

fn runs_of(root: &Path) -> usize {
    root.read_dir().unwrap().count()
}

fn submit(app: &Context, operation: &'static Operation) -> i64 {
    let job = queue(app).submit(operation, Object::new(), app.clone(), "data".into(), None);
    job.unwrap().id
}

/// The App and a job that adds history, half done, in a folder of the test's own.
fn adding_history(name: &str) -> (Folder, Context, i64) {
    let (base, app) = fresh(name);
    let id = submit(&app, &EXTENDS);
    until(&app, id, |job| job["fraction"] == 0.5);
    (base, app, id)
}

/// Every change of the job is heard: it never starts anew, and what the next run does is the rest of its progress.
#[test]
fn history_gives_way_to_an_update_and_goes_on_after_it_where_it_was() {
    let _alone = LISTENS.lock().unwrap_or_else(PoisonError::into_inner);
    let told: Arc<Mutex<Vec<JobInfo>>> = Arc::default();
    let heard = told.clone();
    events::listen(Box::new(move |job| {
        if job.kind == "data_extend" && job.home.as_deref() == Some("told") {
            heard.lock().unwrap().push(job.clone());
        }
    }));
    let (_base, app) = fresh("jobs-gives-way");
    let history = queue(&app).submit(&EXTENDS, Object::new(), app.clone(), "told".into(), None);
    let id = history.unwrap().id;
    until(&app, id, |job| job["fraction"] == 0.5);
    let update = start(&app, "data_update");
    until(&app, id, |_| told.lock().unwrap().iter().any(|job| job.stage == "done"));
    events::stop_listening();

    let mut told = told.lock().unwrap().clone();
    told.sort_by_key(|job| job.seq);
    let mut states: Vec<(JobState, &str)> = told.iter().map(|job| (job.state, job.stage.as_str())).collect();
    states.dedup();
    let run = [(JobState::Running, "start"), (JobState::Running, "build_stocks")];
    let way = [(JobState::Running, "giving_way"), (JobState::Queued, "giving_way")];
    let ends = [(JobState::Succeeded, "done")];
    assert_eq!(
        states,
        [&[(JobState::Queued, "queued")], &run[..], &way, &run, &ends].concat()
    );
    let mut percents: Vec<f64> = told.iter().map(|job| (job.fraction * 100.0).round()).collect();
    percents.dedup();
    assert_eq!(percents, [0.0, 40.0, 50.0, 70.0, 75.0, 100.0]);
    let waiting = told
        .iter()
        .find(|job| job.state == JobState::Queued && job.stage == "giving_way");
    let waiting = serde_json::to_value(waiting).unwrap();
    assert_eq!(
        (&waiting["params"], &waiting["eta_seconds"]),
        (&json!({"first": "更新到今天", "what": "扩大"}), &Value::Null)
    );
    let ends = [update, id].map(|id| show(&app, id)["ended_at"].as_str().unwrap().to_string());
    assert!(ends.is_sorted(), "{ends:?}");
}

/// An update asked for later runs after it, and the history last.
#[test]
fn history_gives_way_to_a_backtest_as_to_an_update() {
    for (operation, way) in [
        (&BACKTESTS, "先回测，做完接着扩大"),
        (&RERUNS, "先重新回测，做完接着扩大"),
        (&SWEEPS, "先试几组参数，做完接着扩大"),
    ] {
        let (_base, app, history) = adding_history(&format!("jobs-way-{}", operation.name));
        let backtest = submit(&app, operation);
        until(&app, history, |job| job["state"] == "queued");
        let update = submit(&app, &UPDATES);
        assert_eq!(show(&app, history)["text"], way);
        let jobs: Vec<i64> = listed(&app).into_iter().map(|(id, ..)| id).collect();
        assert_eq!(jobs, [backtest, update, history]);
        for first in [backtest, update] {
            cancel(&app, first);
        }
        assert_eq!(ended(&app, history)["state"], "succeeded");
    }
}

#[test]
fn a_job_that_goes_on_started_when_it_first_did() {
    let (_base, app) = fresh("jobs-first-start");
    let live = Live::default();
    let job = queue(&app).first_record(&live, "data_extend", "data".into(), Object::new(), false);
    let first = Some("2026-01-12T01:00:00+00:00".to_string());
    let mut job = Job {
        started_at: first.clone(),
        ..job.unwrap()
    };
    job.start();
    assert_eq!(job.started_at, first);
}

/// By number it would be the first.
#[test]
fn history_that_waits_is_listed_behind_the_updates_it_waits_for() {
    let (_base, app, history) = adding_history("jobs-way-listed");
    let updates = [(); 2].map(|()| submit(&app, &UPDATES));
    until(&app, updates[0], |job| job["state"] == "running");
    let expected = [
        (updates[0], "running".to_string(), None),
        (updates[1], "queued".to_string(), Some(1)),
        (history, "queued".to_string(), Some(2)),
    ];
    assert_eq!(listed(&app), expected);
    queue(&app).stop_all();
}

/// Another WeQuant reads the records alone.
#[test]
fn the_record_of_history_that_gave_way_says_that_it_waits() {
    let (base, app, id) = adding_history("jobs-way-record");
    submit(&app, &UPDATES);
    until(&app, id, |job| job["state"] == "queued");
    let record = fs::read(base.join(format!("jobs/{id}.json"))).unwrap();
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(outcome(&record), ("queued", "giving_way"));
    queue(&app).stop_all();
}

#[test]
fn history_goes_on_after_the_last_of_several_updates() {
    let (base, app, id) = adding_history("jobs-two-updates");
    let updates = [(); 2].map(|()| start(&app, "data_update"));
    let row = |id, state: &str, position| (id, state.to_string(), position);
    let waiting = [
        row(id, "running", None),
        row(updates[0], "queued", Some(1)),
        row(updates[1], "queued", Some(2)),
    ];
    assert_eq!(listed(&app), waiting);
    ended(&app, id);
    let ends = [updates[0], updates[1], id].map(|id| show(&app, id)["ended_at"].as_str().unwrap().to_string());
    assert!(ends.is_sorted(), "{ends:?}");
    assert_eq!(runs_of(&base.join("data")), 2);
}

#[test]
fn an_update_goes_ahead_of_waiting_history_and_of_no_other_job() {
    let (_base, app) = fresh("jobs-ahead");
    let app = unnamed(app);
    let build = start(&app, "data_build");
    at(&app, build, "build_stocks");
    let (relocation, history, last) = (
        start(&app, "data_relocate"),
        submit(&app, &EXTENDS),
        start(&app, "data_build"),
    );
    let started = call_in(&app, "jobs_start", json!({"kind": "data_update"})).unwrap();
    assert_eq!(started["position"], 2);
    let update = started["id"].as_i64().unwrap();
    let place = |id| show(&app, id)["position"].as_i64();
    assert_eq!([relocation, update, history, last].map(place), [1, 2, 3, 4].map(Some));
    assert_eq!(show(&app, build)["stage"], "build_stocks");
    queue(&app).stop_all();
}

/// While it still stops, and once it waits.
#[test]
fn history_that_gives_way_and_is_cancelled_does_not_go_on() {
    for waits in [false, true] {
        let (base, app, id) = adding_history(&format!("jobs-way-cancelled-{waits}"));
        let update = submit(&app, &UPDATES);
        if waits {
            until(&app, id, |job| job["state"] == "queued");
        }
        let expected = if waits {
            ("cancelled", "cancelled")
        } else {
            ("running", "cancelling")
        };
        assert_eq!(outcome(&cancel(&app, id)), expected);
        assert_eq!(outcome(&ended(&app, id)), ("cancelled", "cancelled"));
        assert_eq!(at(&app, update, "start")["state"], "running");
        cancel(&app, update);
        ended(&app, update);
        assert_eq!(runs_of(&base.join("data")), 1);
    }
}

#[test]
fn closing_interrupts_history_that_gives_way_and_it_can_go_on() {
    for waits in [false, true] {
        let (base, app, id) = adding_history(&format!("jobs-way-closed-{waits}"));
        submit(&app, &UPDATES);
        if waits {
            until(&app, id, |job| job["state"] == "queued");
        }
        assert!(queue(&app).stop_all());
        let job = show(&app, id);
        assert_eq!(outcome(&job), ("cancelled", "interrupted"));
        assert_ne!(job["params"]["more"], "");
        assert_eq!(runs_of(&base.join("data")), 1);
    }
}

/// Also history that had not started; another job goes on.
#[test]
fn history_does_not_go_on_after_an_update_that_bars_it() {
    static BARS: Operation = operation("data_update", |_, context| {
        context
            .progress
            .bar(failure_of_a_backtest(), wrong_with_baostock(SourceKind::Blocked).0);
        Ok("{}".into())
    });
    let (base, app, id) = adding_history("jobs-barred");
    let (other, last) = (submit(&app, &EXTENDS), start(&app, "data_build"));
    let update = submit(&app, &BARS);
    for history in [id, other] {
        let job = ended(&app, history);
        assert_eq!(outcome(&job), ("failed", "failed"));
        assert_eq!(job["error"], serde_json::to_value(failure_of_a_backtest()).unwrap());
        assert_eq!(job["source"]["kind"], "blocked");
    }
    assert_eq!(show(&app, update)["state"], "succeeded");
    at(&app, last, "build_stocks");
    assert_eq!(runs_of(&base.join("data")), 1);
    queue(&app).stop_all();
}

#[test]
fn history_that_is_all_there_before_it_could_stop_is_done() {
    static LAST_PIECE: Operation = operation("data_backfill", |_, context| {
        context.progress.report("build_merge", 0.9, Params::new());
        let _ = context.progress.wait(Duration::from_secs(60));
        Ok("{}".into())
    });
    let (_base, app) = fresh("jobs-way-done");
    let id = submit(&app, &LAST_PIECE);
    at(&app, id, "build_merge");
    let update = start(&app, "data_update");
    for job in [id, update] {
        assert_eq!(ended(&app, job)["state"], "succeeded");
    }
}

/// As a job shows it while it waits, and what is there by then.
fn wrong_with_baostock(kind: SourceKind) -> (SourceState, Kept) {
    let at = |time: &str| Some(format!("2026-01-12T{time}+00:00"));
    let source = SourceState {
        kind,
        number: None,
        next_at: at("11:01:00"),
        until: at("23:00:00"),
        tries: 1,
        missing: None,
    };
    let kept = Kept {
        stocks: Some(3),
        of: Some(5),
        first_day: None,
        last_day: None,
    };
    (source, kept)
}

/// Waits a minute for BaoStock in its first run, and answers how many it had.
fn waits_for_baostock(kind: SourceKind, context: &Context) -> Result<String, ErrorBody> {
    let root = context.home.as_ref().unwrap();
    fs::create_dir_all(root).unwrap();
    let runs = runs_of(root) + 1;
    fs::write(root.join(runs.to_string()), "").unwrap();
    let progress = &context.progress;
    progress.report("update_join", 0.5, Params::new());
    if runs == 1 {
        let words = [("why", "BaoStock 没有回答"), ("wait", "1 分钟")];
        let waited = progress.hold(Duration::from_secs(60), wrong_with_baostock(kind), &words);
        waited.ok_or_else(interrupted)?;
    }
    progress.report("update_join", 0.7, Params::new());
    Ok(json!({"runs": runs}).to_string())
}

static NO_ANSWER: Operation = operation("data_update", |_, context| {
    waits_for_baostock(SourceKind::NoAnswer, context)
});
static MANY_LOGINS: Operation = operation("data_update", |_, context| {
    waits_for_baostock(SourceKind::ManyLogins, context)
});

fn try_now(app: &Context, id: i64) -> Value {
    call_in(app, "jobs_try_now", json!({"id": id})).unwrap()
}

#[test]
fn a_job_that_waits_for_baostock_says_why_until_the_user_has_it_tried_now() {
    let (_base, app) = fresh("jobs-tried-now");
    let id = submit(&app, &NO_ANSWER);
    let job = at(&app, id, "source_wait");
    assert_eq!((&job["state"], &job["fraction"]), (&json!("running"), &json!(0.5)));
    assert_eq!(job["text"], "BaoStock 没有回答，1 分钟后再试；已经下载的不会丢");
    let (source, kept) = wrong_with_baostock(SourceKind::NoAnswer);
    assert_eq!(job["source"], serde_json::to_value(source).unwrap());
    assert_eq!(job["kept"], serde_json::to_value(kept).unwrap());
    try_now(&app, id);
    let job = ended(&app, id);
    assert_eq!(job["state"], "succeeded");
    assert_eq!((job.get("source"), job.get("kept")), (None, None));
    assert_eq!(try_now(&app, id), job, "no more than asked for how it is");
}

/// The rest between the logins protects the computer from the blacklist. A job cancelled meanwhile shows what is wrong,
/// and is not tried again.
#[test]
fn a_job_that_rests_from_too_many_logins_is_not_hurried_but_can_be_cancelled() {
    let (_base, app) = fresh("jobs-not-hurried");
    let id = submit(&app, &MANY_LOGINS);
    at(&app, id, "source_wait");
    try_now(&app, id);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(show(&app, id)["stage"], "source_wait");
    cancel(&app, id);
    let job = ended(&app, id);
    assert_eq!(outcome(&job), ("cancelled", "cancelled"));
    assert_eq!(job["source"]["kind"], "many_logins");
    assert_eq!(
        (&job["source"]["next_at"], &job["source"]["until"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(job["kept"]["stocks"], 3);
}

/// Of a backtest asked for before the wait and one after it. The build behind the update needs BaoStock too and stays
/// there.
#[test]
fn an_update_that_waits_for_baostock_lets_backtests_go_first_and_goes_on_after_them() {
    for asked_before in [true, false] {
        let (_base, app) = fresh(&format!("jobs-update-way-{asked_before}"));
        let first = submit(&app, &UPDATES);
        let update = submit(&app, &NO_ANSWER);
        let build = start(&app, "data_build");
        let early = asked_before.then(|| submit(&app, &BACKTESTS));
        cancel(&app, first);
        let backtest = early.unwrap_or_else(|| {
            at(&app, update, "source_wait");
            submit(&app, &BACKTESTS)
        });
        until(&app, backtest, |job| job["state"] == "running");
        let waiting = show(&app, update);
        assert_eq!((&waiting["state"], waiting.get("source")), (&json!("queued"), None));
        assert_eq!(waiting["text"], "先回测，做完接着更新");
        let jobs: Vec<i64> = listed(&app).into_iter().map(|(id, ..)| id).collect();
        assert_eq!(jobs[..3], [backtest, update, build]);
        cancel(&app, backtest);
        assert_eq!(ended(&app, update)["state"], "succeeded");
        assert_eq!(call_in(&app, "jobs_result", json!({"id": update})).unwrap()["runs"], 2);
        at(&app, build, "build_stocks");
        queue(&app).stop_all();
    }
}
