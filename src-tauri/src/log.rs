//! The app's log: why it crashed and why operations failed, for a user who reports a fault. One file in the app's log
//! folder, wequant.log; at 1 MB it becomes wequant.old.log, in place of the one before. It stays on this computer:
//! nothing sends it. 关于 says where it is and opens its folder ([`show`]).
//!
//! It never holds a strategy: a refusal of what the user wrote (USAGE and the like) quotes it, so of those only the
//! operation and the error codes are written. The user's home folder is written `~`, since a log sent along with a
//! report would name the user.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::panic::{self, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime};
use wq_service::models::{ErrorBody, JobInfo, JobState};
use wq_service::types::Exit;
use wq_store::date::utc_now;

const FILE: &str = "wequant.log";
const OLD: &str = "wequant.old.log";
/// How large the file may grow.
const FULL: u64 = 1 << 20;
/// How much of one entry is kept.
const ENTRY: usize = 4000;
/// Where faults are reported.
const ISSUES: &str = "https://github.com/herrrhesse/wequant/issues";
/// Where BaoStock says which addresses it blocks and why.
const BLOCKED: &str = "https://www.baostock.com/blacklist";

/// This process's log; none before the app knows its folders.
static LOG: OnceLock<Log> = OnceLock::new();

struct Log {
    folder: PathBuf,
    home: Option<PathBuf>,
    full: u64,
    /// The last entry written: the same one again is left out, as when a page asks again every second.
    last: Mutex<String>,
}

impl Log {
    fn new(folder: PathBuf, home: Option<PathBuf>, full: u64) -> Log {
        Log {
            folder,
            home,
            full,
            last: Mutex::default(),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// Writes an entry. A log that cannot be written is no fault of its own: nothing is said.
    fn write(&self, entry: &str) {
        let entry = self.without_home(&entry.chars().take(ENTRY).collect::<String>());
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if *last == entry {
            return;
        }
        let line = format!("{} {}\n", utc_now(), entry.replace('\n', "\n    "));
        let _ = self.append(&line);
        *last = entry;
    }

    fn append(&self, line: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let file = self.file();
        if fs::metadata(&file).is_ok_and(|now| now.len() + line.len() as u64 > self.full) {
            fs::rename(&file, self.folder.join(OLD))?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(line.as_bytes())
    }

    /// The text with the home folder as `~`, also where its path was written with its backslashes doubled.
    fn without_home(&self, text: &str) -> String {
        let Some(home) = self.home.as_ref().and_then(|home| home.to_str()) else {
            return text.to_string();
        };
        if home.len() < 2 {
            return text.to_string(); // "/", which every path begins with
        }
        text.replace(&home.replace('\\', "\\\\"), "~").replace(home, "~")
    }
}

/// Opens the log as the app starts, before its window: a window that cannot be opened is written too.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("log")
        .setup(|app, _| {
            if let Ok(folder) = app.path().app_log_dir() {
                let log = Log::new(folder, app.path().home_dir().ok(), FULL);
                if LOG.set(log).is_ok() {
                    let version = &app.package_info().version;
                    write(&format!("启动 WeQuant {version}，{}", std::env::consts::OS));
                    write_panics();
                }
            }
            Ok(())
        })
        .build()
}

fn write(entry: &str) {
    if let Some(log) = LOG.get() {
        log.write(entry);
    }
}

/// From now on what a panic says is written, and then printed as before.
fn write_panics() {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        write(&crash(info));
        before(info);
    }));
}

fn crash(info: &PanicHookInfo<'_>) -> String {
    let said = info.payload();
    let said = said.downcast_ref::<String>().map(String::as_str);
    let said = said.or_else(|| info.payload().downcast_ref::<&str>().copied());
    let place = info.location().map(ToString::to_string).unwrap_or_default();
    format!("崩溃 {place}：{}", said.unwrap_or("没有说明"))
}

/// Writes that an operation failed, given its ErrorBody's JSON text.
pub fn failed(operation: &str, error: &str) {
    if LOG.get().is_none() {
        return;
    }
    if let Some(why) = serde_json::from_str(error).ok().as_ref().and_then(why) {
        write(&format!("操作失败 {operation} {why}"));
    }
}

/// Writes that a background job failed; other changes of a job are none of the log's.
pub fn job(job: &JobInfo) {
    if job.state == JobState::Failed
        && let Some(why) = job.error.as_ref().and_then(why)
    {
        write(&format!("任务失败 {} {why}", job.kind));
    }
}

/// Writes what a download says of BaoStock: a request that failed, a new connection, a stock put off, a stop.
pub fn download(line: &str) {
    write(&format!("下载 {line}"));
}

/// Why it failed; None where the user stopped it. The words only of a failure that is not about what the user wrote.
fn why(error: &ErrorBody) -> Option<String> {
    let codes: Vec<&str> = error.detail.iter().map(|detail| detail.code.as_str()).collect();
    let codes = match codes.is_empty() {
        true => String::new(),
        false => format!(" [{}]", codes.join(", ")),
    };
    let words = match error.exit {
        Exit::Interrupted => return None,
        Exit::Internal | Exit::Unreachable | Exit::Locked => format!("：{}", error.message),
        _ => String::new(),
    };
    Some(format!("{}{codes}{words}", error.name))
}

/// `invoke("log_path")`: where the log is, for 关于; null when the app has none.
#[tauri::command]
pub fn log_path() -> Option<String> {
    LOG.get().map(|log| log.file().display().to_string())
}

/// `invoke("page_failed", {text})`: a script of the page stopped; text is the browser's account of it.
#[tauri::command]
pub fn page_failed(text: &str) {
    write(&format!("页面出错 {text}"));
}

/// What [`show`] opens. The page names one of these and never a path or an address.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The log's folder, in the system's file manager.
    Log,
    /// The page where faults are reported, in the browser.
    Issues,
    /// BaoStock's page about the addresses it blocks, in the browser.
    Blocked,
}

/// `invoke("show", {what})`: opens it in the system's own program. Fails when the system could not; the page shows the
/// path and the address, to copy.
#[tauri::command]
pub async fn show(what: What) -> Result<(), String> {
    let target = match what {
        What::Log => LOG.get().map(|log| log.folder.clone()).ok_or("no log")?,
        What::Issues => PathBuf::from(ISSUES),
        What::Blocked => PathBuf::from(BLOCKED),
    };
    tauri::async_runtime::spawn_blocking(move || open(&target))
        .await
        .map_err(|error| error.to_string())?
}

/// The system's program that opens a folder or an address.
fn opener(target: &Path) -> Command {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(windows))]
    let mut command = Command::new("xdg-open");
    command.arg(target);
    command
}

fn open(target: &Path) -> Result<(), String> {
    let mut child = opener(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    // It fails at once or not at all: where the browser was not open yet, xdg-open may last as long as it does.
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(status) => return opened(status),
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
    thread::spawn(move || child.wait());
    Ok(())
}

fn opened(status: ExitStatus) -> Result<(), String> {
    match status.success() {
        true => Ok(()),
        false => Err(format!("the system's program ended with {status}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A log in a folder of this test's own that is not there yet.
    fn log(name: &str, full: u64) -> Log {
        let folder = std::env::temp_dir().join(format!("wq-app-log-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Log::new(folder.join("logs"), Some(PathBuf::from("/home/小明")), full)
    }

    fn read(log: &Log, file: &str) -> String {
        fs::read_to_string(log.folder.join(file)).unwrap_or_default()
    }

    fn body(exit: Exit, message: &str, codes: &[&str]) -> ErrorBody {
        let detail: Vec<_> = codes
            .iter()
            .map(|code| json!({"code": code, "message": message}))
            .collect();
        serde_json::from_value(json!({
            "exit": exit.code(), "name": exit.name(), "message": message, "detail": detail
        }))
        .expect("an ErrorBody")
    }

    #[test]
    fn entries_are_lines_and_the_same_one_again_is_left_out() {
        let log = log("lines", FULL);
        log.write("操作失败 data_status NOT_FOUND");
        log.write("操作失败 data_status NOT_FOUND");
        log.write("崩溃 a.rs:1:1：one\ntwo");
        let text = read(&log, FILE);
        let entries: Vec<&str> = text.lines().map(|line| line.split_once(' ').unwrap().1).collect();
        assert_eq!(
            entries,
            ["操作失败 data_status NOT_FOUND", "崩溃 a.rs:1:1：one", "   two"]
        );
        fs::remove_dir_all(log.folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_full_file_makes_room_and_one_old_one_is_kept() {
        let log = log("full", 200);
        for n in 0..20 {
            log.write(&format!("entry {n} of a log that is soon full"));
        }
        let (now, old) = (read(&log, FILE), read(&log, OLD));
        assert!(now.contains("entry 19 ") && !now.contains("entry 15 "), "{now}");
        assert!(old.contains("entry 17 ") && !old.contains("entry 19 "), "{old}");
        assert!(now.len() <= 200 && old.len() <= 200);
        assert_eq!(fs::read_dir(&log.folder).unwrap().count(), 2);
        fs::remove_dir_all(log.folder.parent().unwrap()).unwrap();
    }

    /// No room, no right to write, a file where the folder should be: the app goes on and says nothing.
    #[test]
    fn a_log_that_cannot_be_written_stops_nothing() {
        let log = log("refused", FULL);
        fs::create_dir_all(log.folder.parent().unwrap()).unwrap();
        fs::write(&log.folder, "a file").unwrap();
        log.write("操作失败 data_status NOT_FOUND");
        assert_eq!(fs::read_to_string(&log.folder).unwrap(), "a file");
        fs::remove_dir_all(log.folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_home_folder_is_not_named() {
        let mut log = log("home", FULL);
        assert_eq!(log.without_home("/home/小明/WeQuant/meta"), "~/WeQuant/meta");
        log.home = Some(PathBuf::from(r"C:\Users\小明"));
        assert_eq!(
            log.without_home(r#"C:\Users\小明\WeQuant and "C:\\Users\\小明\\WeQuant""#),
            r#"~\WeQuant and "~\\WeQuant""#
        );
    }

    #[test]
    fn what_the_user_wrote_is_not_in_it() {
        let formula = "BUY: CROSS(C, MA(C, 5));";
        let refused = body(Exit::Usage, formula, &["syntax", "unknown_name"]);
        assert_eq!(why(&refused).unwrap(), "USAGE [syntax, unknown_name]");
        let missing = body(Exit::NotFound, "no strategy my-secret", &[]);
        assert_eq!(why(&missing).unwrap(), "NOT_FOUND");
        let down = body(Exit::Unreachable, "connection refused", &["source_no_connection"]);
        assert_eq!(
            why(&down).unwrap(),
            "UNREACHABLE [source_no_connection]：connection refused"
        );
        assert_eq!(why(&body(Exit::Interrupted, "cancelled", &[])), None);
    }

    #[test]
    fn the_page_names_what_to_open_and_nothing_else() {
        let read = |what: &str| serde_json::from_value::<What>(json!(what));
        assert_eq!(read("log").unwrap(), What::Log);
        assert_eq!(read("issues").unwrap(), What::Issues);
        assert_eq!(read("blocked").unwrap(), What::Blocked);
        assert!(read("https://example.com").is_err());
    }
}
