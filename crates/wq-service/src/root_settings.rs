//! The data root's settings, <home>/settings.json (wequant/storage/settings.py), in the file and under the lock the
//! Python version has them. Two of them are the App's too: the run archive's limit and the pinned runs. The App keeps
//! versions by their roles (wq_store::roles), so Python's others mean nothing to it: they stay in the file as they are,
//! and so does what neither knows, such as a setting of a newer WeQuant. One is the App's alone (auto_update): the file
//! has it once the user chose.

use std::collections::HashSet;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::error::Closed;
use crate::files::{self, NotWritten};
use crate::lock::{Lock, NotLocked};
use crate::models::ErrorBody;
use crate::pyjson::{self, PyValue};
use crate::runs::is_run_id;

const FILE: &str = "settings.json";
const LOCK: &str = ".settings.lock";
const LIMIT: &str = "runs_limit_gb";
const PINNED_RUNS: &str = "pinned_runs";
const KEEP_VERSIONS: &str = "keep_versions";
const VERSION_IN_USE: &str = "version_in_use";
const AUTO_UPDATE: &str = "auto_update";
/// Every setting, in the order they are written.
const NAMES: [&str; 6] = [
    LIMIT,
    KEEP_VERSIONS,
    VERSION_IN_USE,
    "pinned_versions",
    PINNED_RUNS,
    AUTO_UPDATE,
];
const DEFAULT_LIMIT: f64 = 2.0;
const GB: f64 = (1u64 << 30) as f64;
const TOO_LARGE: &str = "too large";
/// How long a change waits for another one to end, and between two looks.
const PATIENCE: Duration = Duration::from_millis(1500);
const PAUSE: Duration = Duration::from_millis(50);

/// The settings, each its default unless the file gives another.
#[derive(Default)]
pub struct Settings {
    /// By name, as the file has them: a value that is none of its kind stays until that setting is changed.
    values: Vec<(String, PyValue)>,
    /// What is no setting, each `"key": value` as it is written.
    others: Vec<String>,
}

/// What the file holds.
#[derive(Default)]
pub struct Loaded {
    pub settings: Settings,
    pub problems: Vec<Problem>,
    /// The file is no JSON object.
    damaged: bool,
}

impl Loaded {
    /// What a clean-up of the run archive goes by: its limit in bytes and the runs that stay. Where one of them is
    /// written and does not read, why, in Chinese: by its default, runs would go that the user keeps.
    pub fn retention(&self) -> Result<(u64, HashSet<String>), String> {
        let unread = |name| self.settings.get(name).and_then(|value| problem(name, value));
        let why = match self.damaged {
            true => self.problems.first().map(|problem| problem.hint.clone()),
            false => unread(LIMIT)
                .or_else(|| unread(PINNED_RUNS))
                .map(|problem| problem.hint),
        };
        match why {
            Some(why) => Err(why),
            None => Ok((
                self.settings.runs_limit(),
                self.settings.pinned_runs().into_iter().collect(),
            )),
        }
    }
}

/// Why a value reads as its default, or is not used.
pub struct Problem {
    /// As Python says it.
    pub text: String,
    /// In Chinese: which setting, and how it reads now.
    pub hint: String,
}

/// Why the settings were not changed; the file is as it was.
pub enum NotChanged {
    /// The system does not let the file be read.
    Closed(Closed),
    /// Another program is changing them: StoreLocked's message.
    Locked(String),
    Failed(NotWritten),
    /// What was to change them no longer may.
    Refused(ErrorBody),
}

impl From<Closed> for NotChanged {
    fn from(what: Closed) -> Self {
        NotChanged::Closed(what)
    }
}

impl From<NotWritten> for NotChanged {
    fn from(why: NotWritten) -> Self {
        NotChanged::Failed(why)
    }
}

impl Settings {
    /// The run archive's size limit in GB.
    pub fn runs_limit_gb(&self) -> f64 {
        self.get(LIMIT)
            .and_then(|value| limit(value).ok())
            .unwrap_or(DEFAULT_LIMIT)
    }

    /// The run archive's size limit in bytes.
    pub fn runs_limit(&self) -> u64 {
        (self.runs_limit_gb() * GB) as u64
    }

    pub fn set_runs_limit_gb(&mut self, limit: f64) {
        self.set(LIMIT, PyValue::Float(limit));
    }

    pub fn pinned_runs(&self) -> Vec<String> {
        self.get(PINNED_RUNS).and_then(run_ids).unwrap_or_default()
    }

    /// Pin the run id, or unpin it. Of a list that does not read, the runs it does name stay pinned.
    pub fn pin_run(&mut self, id: &str, pinned: bool) {
        let mut runs: Vec<&str> = self.get(PINNED_RUNS).map(run_ids_in).unwrap_or_default();
        match pinned {
            true => {
                runs.push(id);
                runs.sort_unstable();
                runs.dedup();
            }
            false => runs.retain(|run| *run != id),
        }
        let runs = runs.into_iter().map(|run| PyValue::Str(run.to_string())).collect();
        self.set(PINNED_RUNS, PyValue::List(runs));
    }

    /// Whether WeQuant updates the data by itself.
    pub fn auto_update(&self) -> bool {
        matches!(self.get(AUTO_UPDATE), Some(PyValue::Bool(true)))
    }

    pub fn set_auto_update(&mut self, on: bool) {
        self.set(AUTO_UPDATE, PyValue::Bool(on));
    }

    fn get(&self, name: &str) -> Option<&PyValue> {
        self.values.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    fn set(&mut self, name: &str, value: PyValue) {
        self.values.retain(|(key, _)| key != name);
        self.values.push((name.to_string(), value));
    }

    /// The file's text: every setting of Python's as that writes them, then the App's own and the others as they were.
    fn text(&self) -> String {
        let value = |name: &str| self.get(name).cloned().unwrap_or_else(|| default(name));
        let names = NAMES
            .iter()
            .filter(|&&name| name != AUTO_UPDATE || self.get(name).is_some());
        let settings = names.map(|name| (name.to_string(), value(name))).collect();
        let settings = pyjson::dumps(&PyValue::Dict(settings), 1);
        let others: String = self.others.iter().map(|other| format!(",\n {other}")).collect();
        format!("{}{others}\n}}\n", settings.trim_end_matches("\n}"))
    }
}

/// What Python writes for a setting the file does not have.
fn default(name: &str) -> PyValue {
    match name {
        LIMIT => PyValue::Float(DEFAULT_LIMIT),
        KEEP_VERSIONS => PyValue::Int(5),
        VERSION_IN_USE => PyValue::Null,
        _ => PyValue::List(Vec::new()),
    }
}

/// home's settings; an error where the file is there and the system does not let it be read.
pub fn load(home: &Path) -> Result<Loaded, Closed> {
    let path = home.join(FILE);
    let bytes = match files::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if files::is_absent(&error) => return Ok(Loaded::default()),
        Err(error) => return Err(Closed::file(&path, error)),
    };
    Ok(object(&bytes).unwrap_or_else(|why| Loaded {
        problems: vec![Problem {
            text: format!("{FILE} is not {why}; every setting reads as its default"),
            hint: format!("{FILE} 读不出来，现在每一项都按默认值，也不清理回测记录；下次保存设置时，原来的文件会改名保留，上限和保留的回测记录都要重新设置"),
        }],
        damaged: true,
        ..Loaded::default()
    }))
}

/// Write home's settings as change leaves them. A file that is no JSON object is kept beside the new one
/// (files::Prepared::put_beside_damaged): what the user pinned may still be read in it. The new one has no limit until
/// the user sets it, so that no run goes that was pinned. Nothing is written where change refuses: it is called under
/// the lock, so what a clean-up deletes is gone by then.
pub fn change(
    home: &Path,
    now: &str,
    change: impl FnOnce(&mut Settings) -> Result<(), ErrorBody>,
) -> Result<(), NotChanged> {
    load(home)?; // refused before a lock file is made
    let _lock = lock(home, now)?;
    let mut found = load(home)?;
    if found.damaged {
        found.settings.set(LIMIT, PyValue::Null); // unless change sets it
    }
    change(&mut found.settings).map_err(NotChanged::Refused)?;
    let prepared = files::prepare(&home.join(FILE), found.settings.text().as_bytes())?;
    match found.damaged {
        true => prepared.put_beside_damaged()?,
        false => prepared.put()?,
    }
    Ok(())
}

/// The settings' own lock, not the data's: an update that runs for minutes stops no setting from being saved. While it
/// is held no run is pinned or unpinned.
pub fn lock(home: &Path, now: &str) -> Result<Lock, NotChanged> {
    let path = home.join(LOCK);
    files::make_folder(home).map_err(|error| files::not_written(&path, files::folder_failure(error)))?;
    let until = Instant::now() + PATIENCE;
    loop {
        match Lock::take(&path, now) {
            Ok(lock) => return Ok(lock),
            Err(NotLocked::Held(_)) if Instant::now() < until => sleep(PAUSE),
            Err(NotLocked::Held(message)) => return Err(NotChanged::Locked(message)),
            Err(NotLocked::Io(error)) => return Err(files::not_written(&path, files::failure(error)).into()),
        }
    }
}

/// What the JSON object bytes are says, read as Python reads a text file; else what they are not.
fn object(bytes: &[u8]) -> Result<Loaded, String> {
    let written = pyjson::utf8(bytes).map_err(|why| format!("JSON ({why})"))?;
    let text = written.replace("\r\n", "\n").replace('\r', "\n");
    let PyValue::Dict(pairs) = &pyjson::loads(&text).map_err(|why| format!("JSON ({why})"))? else {
        return Err("a JSON object".to_string());
    };
    let others = pyjson::members(&written).unwrap_or_default().into_iter();
    let others = others.filter(|(key, _)| !NAMES.contains(&key.as_str()));
    Ok(Loaded {
        problems: pairs.iter().filter_map(|(key, value)| problem(key, value)).collect(),
        settings: Settings {
            values: pairs.clone(),
            others: others.map(|(_, member)| member).collect(),
        },
        damaged: false,
    })
}

/// Why a setting reads as its default, or key is none. What only Python uses is none whatever its value.
fn problem(key: &str, value: &PyValue) -> Option<Problem> {
    let (what, default, hint) = match key {
        LIMIT => match limit(value).err()? {
            what if matches!(value, PyValue::Null) => (
                what,
                "2.0",
                "原来的 settings.json 读不出来，已经改名保留，上限和保留的回测记录都要重新设置：请先把要留的回测重新保留，再设置一次上限；\
                 在那以前不清理回测记录",
            ),
            what @ TOO_LARGE => (
                what,
                "2.0",
                "回测记录上限（runs_limit_gb）太大了，现在按 2 GB 算，也不清理回测记录：请重新设置上限",
            ),
            what => (
                what,
                "2.0",
                "回测记录上限（runs_limit_gb）不是大于 0 的数，现在按 2 GB 算，也不清理回测记录：请重新设置上限",
            ),
        },
        PINNED_RUNS if run_ids(value).is_none() => (
            "not a list of run ids",
            "()",
            "保留的回测记录（pinned_runs）写得不对，现在当作一个都没有保留，也不清理回测记录；原来写的内容还在 settings.json 里",
        ),
        AUTO_UPDATE if !matches!(value, PyValue::Bool(_)) => (
            "not true or false",
            "False",
            "自动更新的开关（auto_update）写得不对，现在当作关着：要自动更新的话，请重新打开",
        ),
        _ if NAMES.contains(&key) => return None,
        _ => {
            return Some(Problem {
                text: format!("{key} is not a setting; it is ignored"),
                hint: format!("{FILE} 里的“{key}”不是设置项，没有用到；保存设置时会原样留着"),
            });
        }
    };
    let value = pyjson::form(value).repr();
    Some(Problem {
        text: format!("{key} = {value} is {what}; it reads as {default}"),
        hint: hint.to_string(),
    })
}

/// A number above 0 that a float holds, else what value is instead.
fn limit(value: &PyValue) -> Result<f64, &'static str> {
    let number = match value {
        PyValue::Int(n) => *n as f64,
        PyValue::BigInt(digits) => digits.parse().unwrap_or(f64::NAN),
        PyValue::Float(x) => *x,
        _ => f64::NAN,
    };
    match number {
        f64::INFINITY => Err(TOO_LARGE),
        _ if number > 0.0 => Ok(number),
        _ => Err("not a number above 0"),
    }
}

/// A list of runs' ids and nothing else.
fn run_ids(value: &PyValue) -> Option<Vec<String>> {
    let PyValue::List(items) = value else { return None };
    let ids = run_ids_in(value);
    (ids.len() == items.len()).then(|| ids.into_iter().map(str::to_string).collect())
}

/// The runs' ids in a list, whatever else it has.
fn run_ids_in(value: &PyValue) -> Vec<&str> {
    let PyValue::List(items) = value else { return Vec::new() };
    let ids = items.iter().filter_map(|item| match item {
        PyValue::Str(id) if is_run_id(id) => Some(id.as_str()),
        _ => None,
    });
    ids.collect()
}
