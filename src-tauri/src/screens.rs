//! CI only (feature `screens`): the app opens its own pages one after another so that the desktop workflow can capture
//! each of them in the real webview, WebKitGTK on Linux and WebView2 on Windows, and differences between the two show
//! up early; built with the pages embedded (tauri/custom-protocol, as `cargo tauri build` does), it also proves that
//! they work under the CSP of tauri.conf.json, which Tauri does not apply to the dev server's pages. Release builds
//! don't have this.
//!
//! WQ_SCREENS lists the pages as `name=#/hash` pairs joined by `;` (`today=#/;data=#/data`). The app appends its
//! progress to the file WQ_SCREENS_OUT names (it has no console on Windows):
//!   `window <x> <y> <width> <height>`: the page area on the screen in physical pixels, once the window has its fixed
//!   size and sits at the screen's top left corner;
//!   `origin <protocol>//<host>`: where the page came from once it has loaded: the app's own (tauri://localhost,
//!   http://tauri.localhost) or the dev server's;
//!   `ready <name>`: the page is open and has settled; the app goes on once a file `<name>.done` appears beside
//!   WQ_SCREENS_OUT, which the workflow writes after its capture;
//!   `slow <name>`: the page still showed a loading text or spinner after SETTLE_MAX (its `ready` follows anyway);
//!   `blank <name>`: the app's root was gone when the page was ready (React unmounted it on an error; `ready` follows);
//!   `ipc <outcome>`, after the last page: what the page got from the app's one command through the real IPC
//!   (`invoke("op", {name: "labels"})`): `answered` (labels is ported) when it got raw bytes, an ArrayBuffer, that are
//!   call_text's text (src/ops.rs); `answered numbers` (the bytes as an array of numbers: Tauri wrote them into a
//!   script), `answered <type>`, or `answered other bytes ...` otherwise; else the ErrorBody's first code or
//!   `refused <why>`;
//!   `event <outcome>`: `heard` when the page, listening to `wq:job` through the IPC, got the change of a job that
//!   wq-service told its listener (src/jobs.rs) and then stopped listening; else what went wrong;
//!   `update <outcome>`: what the page got from `invoke("update_check")`: `answered` (a version, newer or not), `failed
//!   <code>` (the app's own reason, e.g. `no_release` while GitHub has no release, `network` offline), or
//!   `refused <why>` (the command or its permission missing);
//!   `csp <count>`: the CSP violations the page met from its first load until here, recorded by an init script that
//!   runs before the page's own (CSP_WATCH); then one `blocked <JSON>` line for each of the first 20 of them;
//!   `csp unwatched` if the init script did not run;
//!   `csp-probe <outcome>`: whether the CSP is in force: an inline script is added to the page, which
//!   `script-src 'self'` forbids: `blocked` (refused, and the watch saw the violation), `allowed` (no CSP, as on the
//!   dev server), or `unseen` (refused, but the watch saw nothing). Not an eval: WebView2 lets a script the app runs
//!   through window.eval evaluate strings under any CSP, so an eval there says nothing about the page's CSP;
//!   `queue <outcome>`: whether the operations the page asked for got the app's job queue: `there` when all did, from the
//!   first one, asked while the page loaded (the dev window's page talks HTTP and asks for one in the IPC check);
//!   `missing at <operation>`; or `not asked`;
//!   then the app closes its window as the user does. With WQ_SCREENS_CLOSE, keys joined by `,` (`enter,escape,stop`),
//!   its queue pretends to run a job, and the app asks before it closes, once for each key:
//!   `dialog <key>`: the app asks; it goes on once the workflow has seen the dialog and written `dialog-<key>.done`;
//!   `again <key>`: the window was asked to close once more under the open dialog; the workflow presses the key there
//!   (tools/desktop/screens.py);
//!   `kept <key>`: the dialog is gone and none has followed it, the window stays and no job was asked to stop;
//!   `stopping <title>`: the jobs were asked to stop, under this window title;
//!   `held`: the window, asked to close once more while they stop, is still there;
//!   `done`: the app ends because its last window has closed; or `error <what>`, and the app exits with 1.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, RunEvent, Runtime, WebviewWindow};
use wq_service::jobs::Queue;
use wq_service::models::JobInfo;
use wq_service::{Context, events};

use crate::closing::{Closing, Phase};
use crate::jobs::{self, Jobs};
use crate::ops;

/// The window's size in every capture: the default config's.
const SIZE: LogicalSize<f64> = LogicalSize::new(1440.0, 960.0);
/// The first page load, which waits for the Vite dev server to compile the app.
const LOAD_MAX: Duration = Duration::from_secs(180);
/// After a page is opened, before asking whether it has settled.
const SETTLE_MIN: Duration = Duration::from_millis(1500);
const SETTLE_MAX: Duration = Duration::from_secs(60);
/// After it has settled, for the charts' animations.
const AFTER: Duration = Duration::from_millis(1000);
const POLL: Duration = Duration::from_millis(500);
/// How long the webview may take to answer a script.
const ANSWER_MAX: Duration = Duration::from_secs(5);
/// How long the workflow may take to capture a page.
const CAPTURE_MAX: Duration = Duration::from_secs(300);
/// How long each step of the IPC check may take.
const IPC_MAX: Duration = Duration::from_secs(20);
/// How long the dialog may take to open, and the app to end once its window may close.
const CLOSE_MAX: Duration = Duration::from_secs(30);
/// How long the window is watched after a request to close that must change nothing.
const CLOSE_WATCH: Duration = Duration::from_secs(2);

/// The app is on screen: the page has loaded and React has mounted it.
const LOADED: &str = r#"document.readyState === "complete" && document.querySelector(".app") !== null"#;
/// React's tree is still there (an error without an error boundary unmounts all of it).
const SHOWN: &str = r#"document.querySelector(".app") !== null"#;
/// Where the page came from.
const ORIGIN: &str = r#"location.protocol + "//" + location.host"#;
/// The init script: counts the page's CSP violations in window.__wqCsp and keeps the first 20, from before the page's
/// own scripts run.
const CSP_WATCH: &str = r#"(() => {
  const csp = (window.__wqCsp = { count: 0, seen: [], probe: null });
  document.addEventListener("securitypolicyviolation", (e) => {
    csp.count += 1;
    if (csp.seen.length < 20) {
      const at = e.sourceFile ? e.sourceFile + ":" + e.lineNumber : "";
      csp.seen.push({ page: location.hash, directive: e.effectiveDirective, blocked: e.blockedURI, at, sample: e.sample });
    }
  }, true);
})();"#;
/// The violations so far, or null without the watch.
const CSP_SEEN: &str = r#"window.__wqCsp ? { count: window.__wqCsp.count, seen: window.__wqCsp.seen } : null"#;
/// Add an inline script to the page, which `script-src 'self'` forbids (it has neither a hash nor Tauri's nonce), and
/// remember the count before it and whether it ran: an inline script runs as it is added, or is refused.
const CSP_PROBE: &str = r#"(() => {
  const csp = window.__wqCsp;
  csp.probe = { before: csp.count, ran: false };
  const script = document.createElement("script");
  script.textContent = "window.__wqCsp.probe.ran = true;";
  document.head.appendChild(script);
  script.remove();
  return true;
})()"#;
/// The probe has run (it does all of it at once); its inline script ran; its violation has been recorded.
const CSP_PROBED: &str = r#"window.__wqCsp.probe !== null"#;
const CSP_PROBE_RAN: &str = r#"window.__wqCsp.probe.ran === true"#;
const CSP_PROBE_SEEN: &str = r#"window.__wqCsp.count > window.__wqCsp.probe.before"#;
/// The page has settled: no loading text (正在读取…, 正在检查…, 正在更新预览…) and no spinner.
const SETTLED: &str = r#"(() => {
  const text = document.body ? document.body.innerText : "";
  return document.readyState === "complete" && document.querySelector(".app") !== null
    && !/正在(读取|检查|更新预览|试算|统计)/.test(text) && document.querySelector(".spinner") === null;
})()"#;
/// The IPC check, as the page's IPC transport does it (frontend/src/api/ipc.ts) but through window.__TAURI_INTERNALS__,
/// since the dev window's page talks HTTP: call `op`, listen to `wq:job` and check for updates as frontend/src/update
/// does; the outcomes go to window.__wqIpc, with op's answer as text (`text`) for the app to compare.
const IPC_START: &str = r#"(() => {
  const tauri = window.__TAURI_INTERNALS__;
  const check = (window.__wqIpc = { op: null, listening: null, heard: false, unlistened: null, update: null });
  if (!tauri) {
    check.op = check.listening = check.update = "refused no __TAURI_INTERNALS__";
    return true;
  }
  const failed = (e) => "refused " + (typeof e === "string" ? e : JSON.stringify(e));
  const read = (e) => { try { return JSON.parse(e); } catch { return null; } };
  const code = (e) => {
    const body = typeof e === "string" ? read(e) : null; // op rejects with the ErrorBody's JSON text
    return body && typeof body.exit === "number" && Array.isArray(body.detail) && body.detail[0] ? body.detail[0].code : failed(e);
  };
  tauri.invoke("op", { name: "labels", request: {} }).then((raw) => {
    const bytes = raw instanceof ArrayBuffer || Array.isArray(raw);
    check.text = bytes ? new TextDecoder().decode(new Uint8Array(raw)) : null;
    check.op = raw instanceof ArrayBuffer ? "answered" : "answered " + (Array.isArray(raw) ? "numbers" : typeof raw);
  }, (e) => (check.op = code(e)));
  tauri.invoke("update_check").then(() => (check.update = "answered"),
    (e) => (check.update = e && typeof e.code === "string" && typeof e.message === "string" ? "failed " + e.code : failed(e)));
  const handler = tauri.transformCallback((event) => (check.heard = check.heard || (event.payload && event.payload.id === 0)));
  tauri.invoke("plugin:event|listen", { event: "wq:job", target: { kind: "Any" }, handler })
    .then((id) => (check.listening = id), (e) => (check.listening = failed(e)));
  return true;
})()"#;
/// All three have answered (update_check waits at most 10 s for its endpoint).
const IPC_STARTED: &str = r#"!!window.__wqIpc && window.__wqIpc.op !== null && window.__wqIpc.listening !== null
  && window.__wqIpc.update !== null"#;
/// The job's change has arrived.
const IPC_HEARD: &str = r#"!!window.__wqIpc && window.__wqIpc.heard === true"#;
/// Stop listening.
const IPC_UNLISTEN: &str = r#"(() => {
  const check = window.__wqIpc;
  window.__TAURI_INTERNALS__.invoke("plugin:event|unlisten", { event: "wq:job", eventId: check.listening })
    .then(() => (check.unlistened = "ok"), (e) => (check.unlistened = "refused " + String(e)));
  return true;
})()"#;
const IPC_UNLISTENED: &str = r#"!!window.__wqIpc && window.__wqIpc.unlistened !== null"#;

/// The page has asked for an operation; the first one that did not get the app's queue.
static ASKED: AtomicBool = AtomicBool::new(false);
static WITHOUT_QUEUE: OnceLock<String> = OnceLock::new();
/// The queue pretends to run a job; how often it was asked for its jobs since, which is how often the user was asked.
static BUSY: AtomicBool = AtomicBool::new(false);
static TIMES: AtomicUsize = AtomicUsize::new(0);

/// The plugin whose init script is CSP_WATCH, and which says how the app ends; it has no commands, so no capability
/// names it.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("wq-screens")
        .js_init_script(CSP_WATCH)
        .on_event(|_, event| {
            // Without a code nobody called exit(): the last window has closed.
            if let (RunEvent::ExitRequested { code: None, .. }, Some(out)) = (event, out()) {
                say(&out, "done");
            }
        })
        .build()
}

/// The page asks for an operation, which gets this context.
pub fn asked(name: &str, context: &Context) {
    ASKED.store(true, Ordering::SeqCst);
    if context.jobs.is_none() {
        WITHOUT_QUEUE.get_or_init(|| name.to_owned());
    }
}

/// The app's queue as closing the window sees it.
pub fn queue<R: Runtime>(app: &AppHandle<R>, queue: Arc<Queue>) -> Arc<dyn Jobs> {
    let app = app.clone();
    Arc::new(StandIn { app, queue })
}

/// The app's own queue, which runs no job here, or while BUSY one that says it does.
struct StandIn<R: Runtime> {
    app: AppHandle<R>,
    queue: Arc<Queue>,
}

impl<R: Runtime> Jobs for StandIn<R> {
    fn unfinished(&self) -> Vec<JobInfo> {
        match BUSY.load(Ordering::SeqCst) {
            true => {
                TIMES.fetch_add(1, Ordering::SeqCst);
                vec![jobs::sample("data_backfill")]
            }
            false => self.queue.unfinished(),
        }
    }

    fn stop_all(&self) -> bool {
        let window = || self.app.get_webview_window("main");
        if let (Some(shown), Some(out)) = (window(), out()) {
            say(&out, &format!("stopping {}", shown.title().unwrap_or_default()));
            let asked = shown.close();
            thread::sleep(CLOSE_WATCH);
            if asked.is_ok() && window().is_some() {
                say(&out, "held");
            }
        }
        self.queue.stop_all()
    }

    fn close_if_idle(&self) -> bool {
        self.queue.close_if_idle()
    }

    fn reopen(&self) {
        self.queue.reopen();
    }
}

/// The file WQ_SCREENS_OUT names.
fn out() -> Option<PathBuf> {
    std::env::var_os("WQ_SCREENS_OUT").map(PathBuf::from)
}

/// Start walking the pages in the background if WQ_SCREENS asks for it; otherwise the app runs as usual. The walk ends
/// with the window closed, and the app with it.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let (Ok(pages), Some(out)) = (std::env::var("WQ_SCREENS"), out()) else {
        return;
    };
    let keys = std::env::var("WQ_SCREENS_CLOSE").unwrap_or_default();
    let app = app.clone();
    thread::spawn(move || {
        let walked = walk(&app, &parse(&pages), &out).and_then(|window| close(&app, &window, &keys, &out));
        if let Err(error) = walked {
            say(&out, &format!("error {error}"));
            app.exit(1);
        }
    });
}

/// `name=#/hash` pairs joined by `;`, in order; an item without a name or `=` is skipped.
fn parse(pages: &str) -> Vec<(String, String)> {
    pages
        .split(';')
        .filter_map(|item| item.split_once('='))
        .map(|(name, hash)| (name.trim().to_owned(), hash.trim().to_owned()))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

fn walk<R: Runtime>(app: &AppHandle<R>, pages: &[(String, String)], out: &Path) -> Result<WebviewWindow<R>, String> {
    let window = main_window(app)?;
    fix(&window, out)?;
    if !wait(&window, LOADED, LOAD_MAX, 1) {
        return Err(format!("the page did not load in {} s", LOAD_MAX.as_secs()));
    }
    say(out, &format!("origin {}", text(&value(&window, ORIGIN)?)));
    for (name, hash) in pages {
        // A JSON string is a JavaScript string literal.
        let open = format!("location.hash = {}", serde_json::Value::from(hash.as_str()));
        window.eval(open).map_err(|e| e.to_string())?;
        thread::sleep(SETTLE_MIN);
        // Settled twice in a row, POLL apart: a page that loads in steps is not caught between two of them.
        if !wait(&window, SETTLED, SETTLE_MAX, 2) {
            say(out, &format!("slow {name}"));
        }
        thread::sleep(AFTER);
        if !ask(&window, SHOWN) {
            say(out, &format!("blank {name}"));
        }
        say(out, &format!("ready {name}"));
        captured(&out.with_file_name(format!("{name}.done")))?;
    }
    ipc(app, &window, out)?;
    csp(&window, out)?;
    let queue = match WITHOUT_QUEUE.get() {
        Some(name) => format!("missing at {name}"),
        None if ASKED.load(Ordering::SeqCst) => "there".to_owned(),
        None => "not asked".to_owned(),
    };
    say(out, &format!("queue {queue}"));
    Ok(window)
}

/// Close the window as the user does, first once for each key with a job running, once more under the open dialog, and
/// the dialog answered with that key; the app ends within CLOSE_MAX of the last one, this thread with it.
fn close<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, keys: &str, out: &Path) -> Result<(), String> {
    let closing = app.state::<Closing>();
    let until = |phase: &dyn Fn(Phase) -> bool, max: Duration| {
        let end = Instant::now() + max;
        while !phase(closing.phase()) && Instant::now() < end {
            thread::sleep(Duration::from_millis(100));
        }
        phase(closing.phase())
    };
    let keys: Vec<&str> = keys.split(',').filter(|key| !key.is_empty()).collect();
    BUSY.store(!keys.is_empty(), Ordering::SeqCst);
    for (asked, key) in (1..).zip(&keys) {
        let again = || TIMES.load(Ordering::SeqCst) > asked;
        window.close().map_err(|e| e.to_string())?;
        if !until(&|phase| phase == Phase::Asking, CLOSE_MAX) {
            return Err(format!("no dialog in {} s", CLOSE_MAX.as_secs()));
        }
        say(out, &format!("dialog {key}"));
        captured(&out.with_file_name(format!("dialog-{key}.done")))?;
        window.close().map_err(|e| e.to_string())?;
        say(out, &format!("again {key}"));
        if !until(&|phase| phase != Phase::Asking || again(), CAPTURE_MAX) {
            return Err(format!("the dialog did not take {key}"));
        }
        if closing.phase() == Phase::Stopping {
            break;
        }
        thread::sleep(CLOSE_WATCH);
        if again() {
            return Err(format!("the user was asked once more after {key}"));
        }
        if app.get_webview_window("main").is_none() {
            return Err(format!("the window closed after {key}"));
        }
        say(out, &format!("kept {key}"));
    }
    if keys.is_empty() {
        window.close().map_err(|e| e.to_string())?;
    }
    thread::sleep(CLOSE_MAX);
    Err(format!(
        "the app went on {} s after its window was to close",
        CLOSE_MAX.as_secs()
    ))
}

/// The page calls the app's operations command and update_check and listens to job events through the real IPC, which
/// proves the commands, the capability and the IPC channel in this webview; wq-service tells its listener of one change
/// of a job (id 0), as the queue does, and the page stops listening. The outcomes go to the progress file (`ipc ...`, `update ...`, `event ...`); the workflow
/// judges them.
fn ipc<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, out: &Path) -> Result<(), String> {
    window.eval(IPC_START).map_err(|e| e.to_string())?;
    if !wait(window, IPC_STARTED, IPC_MAX, 1) {
        return Err(format!("the IPC check got no answer in {} s", IPC_MAX.as_secs()));
    }
    let check = state(window)?;
    say(out, &format!("ipc {}", op_outcome(app, &check)));
    say(out, &format!("update {}", text(&check["update"])));
    let event = if check["listening"].is_u64() {
        events::notify(&jobs::sample("data_backfill"));
        let heard = wait(window, IPC_HEARD, IPC_MAX, 1);
        window.eval(IPC_UNLISTEN).map_err(|e| e.to_string())?;
        let unlistened = if wait(window, IPC_UNLISTENED, IPC_MAX, 1) {
            text(&state(window)?["unlistened"])
        } else {
            "no answer".to_owned()
        };
        match (heard, unlistened.as_str()) {
            (true, "ok") => "heard".to_owned(),
            (true, _) => format!("heard, unlisten {unlistened}"),
            (false, _) => format!("not heard in {} s, unlisten {unlistened}", IPC_MAX.as_secs()),
        }
    } else {
        text(&check["listening"])
    };
    say(out, &format!("event {event}"));
    Ok(())
}

/// The `ipc` line: `answered` only if the page's text of op's answer is call_text's, the bytes the app means to send.
fn op_outcome<R: Runtime>(app: &AppHandle<R>, check: &Value) -> String {
    let outcome = text(&check["op"]);
    if outcome != "answered" {
        return outcome;
    }
    let (expected, _) = ops::answer(&ops::context(app), "labels", json!({}));
    match check["text"].as_str() {
        Some(got) if got == expected => outcome,
        got => format!(
            "answered other bytes than call_text's: {} chars, expected {}",
            got.map_or(0, |got| got.chars().count()),
            expected.chars().count()
        ),
    }
}

/// The CSP violations the page met (`csp`, `blocked`), then whether the CSP is in force (`csp-probe`). The workflow
/// judges them.
fn csp<R: Runtime>(window: &WebviewWindow<R>, out: &Path) -> Result<(), String> {
    let seen = value(window, CSP_SEEN)?;
    if seen.is_null() {
        say(out, "csp unwatched");
        return Ok(());
    }
    say(out, &format!("csp {}", seen["count"]));
    for one in seen["seen"].as_array().into_iter().flatten() {
        say(out, &format!("blocked {one}"));
    }
    window.eval(CSP_PROBE).map_err(|e| e.to_string())?;
    if !wait(window, CSP_PROBED, ANSWER_MAX, 1) {
        return Err(format!("the CSP probe did not run in {} s", ANSWER_MAX.as_secs()));
    }
    let outcome = if ask(window, CSP_PROBE_RAN) {
        "allowed"
    } else if wait(window, CSP_PROBE_SEEN, ANSWER_MAX, 1) {
        "blocked"
    } else {
        "unseen"
    };
    say(out, &format!("csp-probe {outcome}"));
    Ok(())
}

/// window.__wqIpc as the page holds it.
fn state<R: Runtime>(window: &WebviewWindow<R>) -> Result<Value, String> {
    value(window, "window.__wqIpc")
}

/// The script's answer as JSON.
fn value<R: Runtime>(window: &WebviewWindow<R>, script: &str) -> Result<Value, String> {
    let answer = answer(window, script).ok_or("no answer from the page")?;
    serde_json::from_str(&answer).map_err(|e| format!("the page answered {answer:?}: {e}"))
}

/// A string as itself, anything else as JSON.
fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    let end = Instant::now() + LOAD_MAX;
    loop {
        if let Some(window) = app.get_webview_window("main") {
            return Ok(window);
        }
        if Instant::now() >= end {
            return Err("no main window".into());
        }
        thread::sleep(POLL);
    }
}

/// The window at its fixed size in the screen's top left corner and above other windows, so that a capture of the
/// screen holds all of it; says where its page area is.
fn fix<R: Runtime>(window: &WebviewWindow<R>, out: &Path) -> Result<(), String> {
    let text = |e: tauri::Error| e.to_string();
    window.set_size(SIZE).map_err(text)?;
    window.set_position(PhysicalPosition::new(0, 0)).map_err(text)?;
    window.set_always_on_top(true).map_err(text)?;
    thread::sleep(Duration::from_secs(1));
    let at = window.inner_position().map_err(text)?;
    let size = window.inner_size().map_err(text)?;
    say(out, &format!("window {} {} {} {}", at.x, at.y, size.width, size.height));
    Ok(())
}

/// Whether the script answered `true` `times` times in a row, POLL apart, within `max`.
fn wait<R: Runtime>(window: &WebviewWindow<R>, script: &str, max: Duration, times: u32) -> bool {
    let end = Instant::now() + max;
    let mut row = 0;
    while Instant::now() < end {
        row = if ask(window, script) { row + 1 } else { 0 };
        if row >= times {
            return true;
        }
        thread::sleep(POLL);
    }
    false
}

/// The script's answer is `true`.
fn ask<R: Runtime>(window: &WebviewWindow<R>, script: &str) -> bool {
    answer(window, script).is_some_and(|answer| answer.trim() == "true")
}

/// The script's answer as JSON, if it came within ANSWER_MAX. WebKitGTK drops the answer of a script run before the
/// page's first load commits: the sender goes with it, and that counts as none.
fn answer<R: Runtime>(window: &WebviewWindow<R>, script: &str) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    let asked = window.eval_with_callback(script, move |answer: String| {
        let _ = tx.send(answer);
    });
    asked.ok()?;
    rx.recv_timeout(ANSWER_MAX).ok()
}

/// Wait for the workflow's `<name>.done`.
fn captured(done: &Path) -> Result<(), String> {
    let end = Instant::now() + CAPTURE_MAX;
    while !done.exists() {
        if Instant::now() >= end {
            return Err(format!("no {} after {} s", done.display(), CAPTURE_MAX.as_secs()));
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// One line to the file WQ_SCREENS_OUT names.
fn say(out: &Path, line: &str) {
    let file = std::fs::OpenOptions::new().create(true).append(true).open(out);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{line}");
    }
}
