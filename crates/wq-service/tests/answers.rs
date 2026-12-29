//! What the operations answer: requests in tests/answers, asked one after another of the same data root, each with the
//! answer the program gives today. A change of any answer shows here; when it is meant, write the files anew with
//! `WQ_SERVICE_BLESS=1 cargo test -p wq-service --test answers` and read the difference.

mod common;

use std::cell::Cell;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use common::{call, files, folder, homes};
use serde_json::{Value, json};
use wq_service::jobs::Queue;
use wq_service::{Context, Fresh, call_body};

thread_local!(static IDS: Cell<u32> = const { Cell::new(0) });

/// The data root of a file of asks, on Thursday 2026-01-01, new ids counted from 00000001. An answer has {home} for its
/// path, {version} for the program's, and {run 1} for the id of its newest run, which hangs on when the data was made; a
/// request may name its home and runs so too.
struct App {
    context: Context,
    home: PathBuf,
    runs: Vec<String>,
}

impl App {
    fn on(home: PathBuf) -> App {
        fs::create_dir_all(&home).unwrap();
        IDS.set(0);
        let context = Context {
            jobs: Some(Queue::beside(&home.join("app").join("settings.json"))),
            home: Some(home.clone()),
            fresh: Fresh {
                now: || "2026-01-01T09:00:00+00:00".into(),
                token: || {
                    IDS.set(IDS.get() + 1);
                    format!("{:08x}", IDS.get())
                },
            },
            ..Context::default()
        };
        let listed = call(&context, "runs_list", &json!({}));
        let id = |run: &Value| run["id"].as_str().unwrap().to_string();
        let runs = listed["rows"].as_array().unwrap().iter().map(id).collect();
        App { context, home, runs }
    }

    /// The answer to [operation, request], a request that is no JSON object given as its text. Two asks are no
    /// operations: ["write", path, text] writes a file, and ["files", folder] answers what is in a folder.
    fn answer(&self, ask: &Value) -> Value {
        let at = |path: &Value| self.home.join(path.as_str().unwrap());
        match ask[0].as_str().unwrap() {
            "write" => {
                common::write(&at(&ask[1]), ask[2].as_str().unwrap().as_bytes());
                let file = fs::File::options().write(true).open(at(&ask[1])).unwrap();
                let written = UNIX_EPOCH + Duration::from_secs(1_767_225_600); // 2026-01-01T00:00:00
                file.set_modified(written).unwrap();
                Value::Null
            }
            "files" => {
                let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
                let found = files(&at(&ask[1])).into_iter();
                json!(found.map(|(name, bytes)| (name, text(bytes))).collect::<Vec<_>>())
            }
            operation => {
                let request = match &ask[1] {
                    Value::String(text) => text.clone(),
                    request => request.to_string(),
                };
                let (answer, _) = call_body(&self.context, operation, self.read(&request).as_bytes());
                serde_json::from_str(&self.told(&answer)).unwrap()
            }
        }
    }

    fn read(&self, request: &str) -> String {
        let runs = self.runs.iter().zip(1..);
        let request = runs.fold(request.to_string(), |text, (id, n)| {
            text.replace(&format!("{{run {n}}}"), id)
        });
        request.replace("{home}", &quoted(&self.home))
    }

    fn told(&self, answer: &str) -> String {
        let runs = self.runs.iter().zip(1..);
        let answer = runs.fold(answer.to_string(), |text, (id, n)| {
            text.replace(id, &format!("{{run {n}}}"))
        });
        let answer = answer.replace(env!("CARGO_PKG_VERSION"), "{version}");
        let home = quoted(&self.home);
        let mut parts = answer.split(&home);
        let mut told = parts.next().unwrap().to_string();
        for part in parts {
            // the path goes on to a blank, a quote or a colon, on Windows with its own separator
            let end = part.find(|c: char| c.is_whitespace() || matches!(c, '"' | ':' | '：'));
            let (path, rest) = part.split_at(end.unwrap_or(part.len()));
            told += &format!("{{home}}{}{rest}", path.replace("\\\\", "/"));
        }
        told
    }
}

/// A path as a JSON text has it.
fn quoted(path: &Path) -> String {
    let text = json!(path).to_string();
    text[1..text.len() - 1].to_string()
}

/// Compares the answer to every ask of a file with the one beside it, but for what different names, the pointers of
/// what is another each time.
fn compare(name: &str, app: &App, different: &[&str]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("answers")
        .join(name);
    let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let answer = |case: &Value| {
        let mut answer = app.answer(&case["ask"]);
        without(&mut answer, different);
        answer
    };
    let found: Vec<Value> = cases.iter().map(answer).collect();
    if std::env::var_os("WQ_SERVICE_BLESS").is_some() {
        let mut text = String::new();
        for (case, answer) in cases.iter().zip(&found) {
            let open = if text.is_empty() { "[\n" } else { ",\n" };
            write!(text, "{open}{{\"ask\": {},\n \"answer\": {answer}}}", case["ask"]).unwrap();
        }
        fs::write(&path, text + "\n]\n").unwrap();
        return;
    }
    let mut changed = String::new();
    for (case, answer) in cases.iter().zip(&found) {
        if !same(answer, &case["answer"]) {
            let (ask, before) = (&case["ask"], &case["answer"]);
            write!(changed, "\n{ask}\n  before: {before}\n  now:    {answer}").unwrap();
        }
    }
    assert!(changed.is_empty(), "{name}: answers changed:{changed}");
}

/// The mathematics library of another system may give a number other last digits.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(name, a)| b.get(name).is_some_and(|b| same(a, b)))
        }
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
        }
        _ => a == b,
    }
}

/// The fields of these names, wherever they are, as "another each time".
fn without(value: &mut Value, names: &[&str]) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| without(item, names)),
        Value::Object(fields) => {
            for (name, field) in fields {
                match names.contains(&name.as_str()) && !field.is_null() {
                    true => *field = json!("another each time"),
                    false => without(field, names),
                }
            }
        }
        _ => {}
    }
}

/// What the data says of the market, of expressions and formulas on it, and of itself.
#[test]
fn data() {
    let app = App::on(homes::demo("answers-data"));
    compare(
        "data.json",
        &app,
        &["created_at", "full_at", "state", "free_bytes", "data_bytes"],
    );
}

#[test]
fn runs() {
    let app = App::on(homes::demo("answers-runs"));
    compare("runs.json", &app, &["run_id", "bytes"]);
}

/// The strategies, pools and settings a user saves, and the files they become: those of today must read tomorrow.
#[test]
fn library() {
    compare("library.json", &App::on(folder("answers-library")), &[]);
}

/// Requests that are none, or whose fields are not what the operation takes.
#[test]
fn requests() {
    compare("requests.json", &App::on(folder("answers-requests")), &[]);
}
