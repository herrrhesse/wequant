//! `wq serve-stdin` answers lines of requests with lines of answers for as long as stdin is open; `wq source-check`
//! tells the end-to-end tests' launcher that no job of it can reach BaoStock.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use serde_json::{Value, json};

/// An App folder for one test, removed when it ends.
struct App(PathBuf);

impl App {
    fn new(name: &str) -> App {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-cli-serve-{name}"));
        let _ = fs::remove_dir_all(&folder); // left by a run that crashed
        fs::create_dir_all(&folder).unwrap();
        App(folder)
    }

    /// wq with the arguments, on a data root that does not exist.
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
        let mut process = app.wq(&["serve-stdin"]).spawn().unwrap();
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
