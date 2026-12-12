//! CI only (feature `screens`): the app opens its own pages one after another so that the desktop workflow can capture
//! each of them in the real webview, WebKitGTK on Linux and WebView2 on Windows, and differences between the two show
//! up early. Release builds don't have this.
//!
//! WQ_SCREENS lists the pages as `name=#/hash` pairs joined by `;` (`today=#/;data=#/data`). The app appends its
//! progress to the file WQ_SCREENS_OUT names (it has no console on Windows):
//!   `window <x> <y> <width> <height>`: the page area on the screen in physical pixels, once the window has its fixed
//!   size and sits at the screen's top left corner;
//!   `ready <name>`: the page is open and has settled; the app goes on once a file `<name>.done` appears beside
//!   WQ_SCREENS_OUT, which the workflow writes after its capture;
//!   `slow <name>`: the page still showed a loading text or spinner after SETTLE_MAX (its `ready` follows anyway);
//!   `done` after the last page, then the app exits; or `error <what>`, and the app exits with 1.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewWindow};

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

/// The app is on screen: the page has loaded and React has mounted it.
const LOADED: &str = r#"document.readyState === "complete" && document.querySelector(".app") !== null"#;
/// The page has settled: no loading text (正在读取…, 正在检查…, 正在更新预览…) and no spinner.
const SETTLED: &str = r#"(() => {
  const text = document.body ? document.body.innerText : "";
  return document.readyState === "complete" && document.querySelector(".app") !== null
    && !/正在(读取|检查|更新预览|试算|统计)/.test(text) && document.querySelector(".spinner") === null;
})()"#;

/// Start walking the pages in the background if WQ_SCREENS asks for it; otherwise the app runs as usual.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let (Ok(pages), Ok(out)) = (std::env::var("WQ_SCREENS"), std::env::var("WQ_SCREENS_OUT")) else {
        return;
    };
    let app = app.clone();
    thread::spawn(move || {
        let out = PathBuf::from(out);
        let code = match walk(&app, &parse(&pages), &out) {
            Ok(()) => {
                say(&out, "done");
                0
            }
            Err(error) => {
                say(&out, &format!("error {error}"));
                1
            }
        };
        app.exit(code);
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

fn walk<R: Runtime>(app: &AppHandle<R>, pages: &[(String, String)], out: &Path) -> Result<(), String> {
    let window = main_window(app)?;
    fix(&window, out)?;
    if !wait(&window, LOADED, LOAD_MAX, 1) {
        return Err(format!("the page did not load in {} s", LOAD_MAX.as_secs()));
    }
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
        say(out, &format!("ready {name}"));
        captured(&out.with_file_name(format!("{name}.done")))?;
    }
    Ok(())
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

/// The script's answer is `true`. WebKitGTK drops the answer of a script run before the page's first load commits:
/// the sender goes with it, and that counts as no.
fn ask<R: Runtime>(window: &WebviewWindow<R>, script: &str) -> bool {
    let (tx, rx) = mpsc::channel();
    let asked = window.eval_with_callback(script, move |answer: String| {
        let _ = tx.send(answer);
    });
    asked.is_ok() && rx.recv_timeout(ANSWER_MAX).is_ok_and(|answer| answer.trim() == "true")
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
