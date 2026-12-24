//! `wq serve-stdin` answers lines of requests with lines of answers for as long as stdin is open; `wq source-check`
//! tells the end-to-end tests' launcher that no job of it can reach BaoStock.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use wq_source::fake::{Action, FakeServer, Fault};
use wq_store::Store;

/// An App folder for one test, removed when it ends.
struct App(PathBuf);

impl App {
    fn new(name: &str) -> App {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-cli-serve-{name}"));
        let _ = fs::remove_dir_all(&folder); // left by a run that crashed
        fs::create_dir_all(&folder).unwrap();
        App(folder)
    }

    /// Data that ends on 2025-12-31, the library fixture's.
    fn with_data(name: &str) -> App {
        let app = App::new(name);
        copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(DEMO).as_path(),
            &app.0.join("data"),
        );
        app
    }

    /// wq with the arguments, on the data root of this app.
    fn wq(&self, args: &[&str]) -> Command {
        let mut wq = Command::new(env!("CARGO_BIN_EXE_wq"));
        wq.args(args)
            .arg("--home")
            .arg(self.0.join("data"))
            .arg("--settings")
            .arg(self.0.join("settings.json"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        wq
    }

    fn op(&self, name: &str, body: &str) -> Output {
        let mut wq = self.wq(&["op", name]).spawn().unwrap();
        wq.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
        wq.wait_with_output().unwrap()
    }
}

const DEMO: &str = "../wq-service/tests/library-fixtures/homes/demo";

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    let entries =
        fs::read_dir(from).unwrap_or_else(|e| panic!("{}: {e}; run python -m tools.fixtures", from.display()));
    for entry in entries.map(Result::unwrap) {
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &target),
            false => drop(fs::copy(entry.path(), target).unwrap()),
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A running `wq serve-stdin`.
struct Served {
    process: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Served {
    fn start(app: &App) -> Served {
        Served::running(&mut app.wq(&["serve-stdin"]))
    }

    /// One that asks a server on this computer instead of BaoStock's.
    fn asking(app: &App, server: &FakeServer) -> Served {
        Served::running(&mut app.wq(&["serve-stdin", "--baostock", &server.address()]))
    }

    fn running(wq: &mut Command) -> Served {
        let mut process = wq.spawn().unwrap();
        let (input, output) = (process.stdin.take(), process.stdout.take().unwrap());
        Served {
            process,
            input,
            output: BufReader::new(output),
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    fn ask(&mut self, id: Value, name: &str, body: &str) {
        self.send(&json!({ "id": id, "name": name, "body": body }).to_string());
    }

    /// What an operation answers.
    fn call(&mut self, name: &str, body: &str) -> Value {
        self.ask(json!(0), name, body);
        serde_json::from_str(self.answer()["body"].as_str().unwrap()).unwrap()
    }

    /// Job 1 once it has come to a stage.
    fn job_at(&mut self, stage: &str) -> Value {
        for _ in 0..600 {
            let job = self.call("jobs_show", r#"{"id": 1}"#);
            if job["stage"] == stage {
                return job;
            }
            assert!(job["ended_at"].is_null(), "{job}");
            thread::sleep(Duration::from_millis(50));
        }
        panic!("the job does not come to {stage}");
    }

    fn answer(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// Closes stdin: the exit code, once the process has ended.
    fn close(mut self) -> i32 {
        self.input.take();
        self.process.wait().unwrap().code().unwrap()
    }
}

#[test]
fn each_line_is_answered_with_what_wq_op_answers_while_stdin_is_open() {
    let app = App::new("answers");
    let mut served = Served::start(&app);
    let requests = [
        (
            json!(7),
            "formula_check",
            r#"{"text": "MA(CLOSE, 5) > 均", "period": "day", "role": "condition"}"#,
        ),
        (json!("b"), "data_status", " "),
        (json!(null), "no_such_op", "{}"),
        (json!([1]), "labels", "{"),
    ];
    for (id, name, body) in requests {
        served.ask(id.clone(), name, body);
        let alone = app.op(name, body);
        let expected = json!({
            "id": id,
            "exit": alone.status.code().unwrap(),
            "body": String::from_utf8(alone.stdout).unwrap(),
        });
        assert_eq!(served.answer(), expected, "{name}");
    }
    assert_eq!(served.close(), 0);
}

#[test]
fn requests_sent_before_the_end_of_stdin_are_all_answered() {
    let app = App::new("end");
    let mut served = Served::start(&app);
    (0..20).for_each(|id| served.ask(json!(id), "labels", ""));
    served.input.take();
    let mut answered: Vec<i64> = (0..20).map(|_| served.answer()["id"].as_i64().unwrap()).collect();
    answered.sort_unstable();
    assert_eq!(answered, (0..20).collect::<Vec<_>>());
    assert_eq!(served.close(), 0);
}

/// The records are beside the settings file. The job of one that says it runs was cut short: nobody runs jobs there.
#[test]
fn the_app_s_jobs_are_there_which_wq_op_has_none_of() {
    let app = App::new("jobs");
    fs::create_dir(app.0.join("jobs")).unwrap();
    let record = json!({
        "id": 3, "kind": "data_update", "home": "/data", "request": {}, "state": "running", "position": null,
        "stage": "commit", "fraction": 0.9, "params": {}, "error": null, "created_at": "2026-12-23T01:00:00+00:00",
        "started_at": "2026-12-23T01:00:00+00:00", "ended_at": null, "seq": 4,
    });
    fs::write(app.0.join("jobs/3.json"), record.to_string()).unwrap();
    let mut served = Served::start(&app);
    served.ask(json!(1), "jobs_show", r#"{"id": 3}"#);
    let shown: Value = serde_json::from_str(served.answer()["body"].as_str().unwrap()).unwrap();
    assert_eq!((&shown["id"], &shown["stage"]), (&json!(3), &json!("interrupted")));
    assert_eq!(served.close(), 0);

    let alone: Value = serde_json::from_slice(&app.op("jobs_show", r#"{"id": 3}"#).stdout).unwrap();
    assert_eq!(alone["detail"][0]["code"], "no_job_queue");
}

/// The server never sends the day's rows. The record says so before anyone opens WeQuant again: the job was stopped,
/// not cut short with the process.
#[test]
fn a_job_that_runs_when_stdin_ends_is_interrupted_and_can_be_started_again() {
    let app = App::with_data("close");
    let days = wq_data::fake::after(&Store::open(app.0.join("data")).unwrap(), 2).unwrap();
    let server = FakeServer::answering(days);
    server.fault(Fault::new("query_daily_history_k_AStock", Action::Stall));
    let mut served = Served::asking(&app, &server);
    served.call("jobs_start", r#"{"kind": "data_update"}"#);
    served.job_at("update_snapshot");
    assert_eq!(served.close(), 0);
    let record: Value = serde_json::from_slice(&fs::read(app.0.join("jobs/1.json")).unwrap()).unwrap();
    assert_eq!(
        (&record["state"], &record["stage"]),
        (&json!("cancelled"), &json!("interrupted"))
    );

    let mut again = Served::asking(&app, &server);
    let left = again.call("jobs_show", r#"{"id": 1}"#);
    assert_eq!(
        (&left["state"], &left["stage"]),
        (&json!("cancelled"), &json!("interrupted"))
    );
    let next = again.call("jobs_start", r#"{"kind": "data_update"}"#);
    assert_eq!(next["id"], 2);
    assert_eq!(again.close(), 0);
}

/// Only the first version's manifest was missing; the days since are what the job is at. The next WeQuant shows what
/// came of it.
#[test]
fn a_build_whose_version_is_there_has_succeeded_when_stdin_ends() {
    let app = App::with_data("close-built");
    let data = app.0.join("data");
    let days = wq_data::fake::after(&Store::open(&data).unwrap(), 2).unwrap();
    let file = data.join("versions/1.json");
    let mut version: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    version["reason"] = json!({"code": "first_build", "params": {}});
    fs::write(&file, version.to_string()).unwrap();
    fs::remove_file(data.join("versions/2.json")).unwrap();
    fs::remove_file(data.join("manifest.json")).unwrap();
    let server = FakeServer::answering(days);
    server.fault(Fault::new("query_daily_history_k_AStock", Action::Stall));
    let mut served = Served::asking(&app, &server);
    served.call(
        "jobs_start",
        r#"{"kind": "data_build", "request": {"scope": {"all": true}}}"#,
    );
    served.job_at("update_snapshot");
    assert_eq!(served.close(), 0);

    let mut again = Served::asking(&app, &server);
    assert_eq!(again.call("jobs_show", r#"{"id": 1}"#)["state"], "succeeded");
    let result = again.call("jobs_result", r#"{"id": 1}"#);
    assert_eq!(result["status"], "built", "{result}");
    assert!(result["text"].as_str().unwrap().contains("下次更新"), "{result}");
    assert_eq!(again.close(), 0);
}

#[test]
fn a_line_that_is_no_request_ends_it_with_an_error() {
    for line in [
        "",
        "{}",
        r#"{"id": 1, "name": "labels"}"#,
        r#"{"id": 1, "name": "labels", "body": {}}"#,
    ] {
        let app = App::new("line");
        let mut served = Served::start(&app);
        served.send(line);
        assert_eq!(served.close(), 2, "{line}");
    }
}

#[test]
fn this_program_cannot_reach_baostock() {
    let output = Command::new(env!("CARGO_BIN_EXE_wq"))
        .arg("source-check")
        .output()
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({ "real_server": false })
    );
}

/// Its days are right after the data's, so the update leaves none due whatever today is.
#[test]
fn the_stand_in_for_baostock_has_days_for_an_update() {
    let app = App::with_data("stand-in");
    let mut stand_in = Command::new(env!("CARGO_BIN_EXE_wq"))
        .arg("fake-baostock")
        .arg(app.0.join("data"))
        .args(["--days", "3"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(stand_in.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();

    let update = app
        .wq(&["op", "data_update", "--baostock", address.trim()])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let update: Value = serde_json::from_slice(&update.stdout).unwrap();
    assert_eq!(
        update["days"],
        json!(["2026-01-05", "2026-01-06", "2026-01-07"]),
        "{update}"
    );
    let status: Value = serde_json::from_slice(&app.op("data_status", "").stdout).unwrap();
    assert_eq!(status["update_due"], false);

    drop(stand_in.stdin.take());
    assert!(stand_in.wait().unwrap().success());
}

/// Whatever today is: every weekday trades.
#[test]
fn the_stand_in_without_data_has_the_past_a_first_build_asks_for() {
    let app = App::new("stand-in-build");
    let mut stand_in = Command::new(env!("CARGO_BIN_EXE_wq"))
        .args(["fake-baostock", "--stocks", "6"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(stand_in.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let mut build = app
        .wq(&["op", "data_build", "--baostock", address.trim()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = br#"{"years": 1, "scope": {"all": true}}"#;
    build.stdin.take().unwrap().write_all(request).unwrap();
    let built = build.wait_with_output().unwrap();
    let built: Value = serde_json::from_slice(&built.stdout).unwrap();
    assert_eq!(
        (&built["status"], &built["stocks"]),
        (&json!("built"), &json!(6)),
        "{built}"
    );
    drop(stand_in.stdin.take());
    assert!(stand_in.wait().unwrap().success());
}

/// These addresses are for documentation: nobody has them.
#[test]
fn only_a_server_on_this_computer_stands_in_for_baostock() {
    for address in ["192.0.2.1:10030", "[2001:db8::1]:10030", "localhost:10030", "127.0.0.1"] {
        let app = App::new("elsewhere");
        let refused = app.wq(&["op", "labels", "--baostock", address]).output().unwrap();
        assert_eq!(refused.status.code(), Some(2), "{address}");
    }
}

/// A running wq whose time is what the test writes in a file.
struct Timed {
    app: App,
    server: FakeServer,
    served: Served,
}

impl Timed {
    fn at(time: &str, name: &str) -> Timed {
        let app = App::with_data(name);
        let server = FakeServer::answering(wq_data::fake::after(&Store::open(app.0.join("data")).unwrap(), 6).unwrap());
        let clock = app.0.join("clock");
        fs::write(&clock, time).unwrap();
        let mut wq = app.wq(&["serve-stdin", "--baostock", &server.address()]);
        let served = Served::running(wq.arg("--clock").arg(clock));
        Timed { app, server, served }
    }

    fn update(&mut self) {
        let updated = self.served.call("data_update", "{}");
        assert_eq!(updated["status"], "updated", "{updated}");
    }

    fn move_to(&self, time: &str) {
        fs::write(self.app.0.join("clock"), time).unwrap();
    }

    /// The version with a role, if one has it.
    fn holder(&mut self, role: &str) -> Option<Value> {
        let list = self.served.call("data_versions", "{}");
        let has = |version: &&Value| version["roles"].as_array().unwrap().contains(&json!(role));
        list["versions"].as_array().unwrap().iter().find(has).cloned()
    }
}

/// The update of 5 January makes version 3; its 7 days are over when that of the 12th makes version 4.
#[test]
fn a_test_that_moves_the_time_sees_a_version_become_the_reliable_one() {
    let mut wq = Timed::at("2026-01-05T11:00:00+00:00", "clock");
    wq.update();
    let watched = wq.holder("candidate").unwrap();
    assert!(
        watched["created_at"].as_str().unwrap().starts_with("2026-01-05T11:0"),
        "{watched}"
    );
    assert!(
        watched["full_at"].as_str().unwrap().starts_with("2026-01-12T11:0"),
        "{watched}"
    );
    assert_eq!(wq.holder("reliable"), None);

    wq.move_to("2026-01-12T12:00:00+00:00");
    wq.update();
    let reliable = wq.holder("reliable").unwrap();
    assert_eq!((&reliable["id"], &reliable["reliable_by"]), (&json!(3), &json!("auto")));
    assert_eq!(wq.served.close(), 0);
}

/// The day downloaded before going back is downloaded again, that after it is not: for the data's file has the time of
/// the test, as going back has.
#[test]
fn a_download_has_the_time_of_the_test_too() {
    let mut wq = Timed::at("2026-01-05T11:00:00+00:00", "clock-download");
    wq.update();
    let state = wq.served.call("data_versions", "{}")["state"].clone();
    wq.move_to("2026-01-05T12:00:00+00:00");
    let back = json!({"action": "use", "version": 2, "state": state}).to_string();
    assert!(wq.served.call("data_version_change", &back)["detail"].is_null());
    let days = |wq: &Timed| {
        let asked = wq.server.requests();
        asked
            .iter()
            .filter(|request| request.method() == "query_daily_history_k_AStock")
            .count()
    };
    let before = days(&wq);
    wq.move_to("2026-01-05T13:00:00+00:00");
    wq.update();
    assert_eq!(days(&wq), before + 1);
    assert_eq!(wq.served.close(), 0);
}

#[test]
fn a_clock_without_a_time_is_refused() {
    let app = App::new("clock-refused");
    fs::write(app.0.join("clock"), "2026-01-05").unwrap();
    for file in ["clock", "none"] {
        let refused = app
            .wq(&["op", "labels"])
            .arg("--clock")
            .arg(app.0.join(file))
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(2), "{file}");
        let said = String::from_utf8(refused.stderr).unwrap();
        assert!(said.contains("2026-01-05T11:00:00+00:00"), "{said}");
    }
}
