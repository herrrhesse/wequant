//! strategy export (wequant/service/strategy_files.py, wequant/storage/files.py; S4.10): saved strategies as one plain
//! JSON file, which strategy import and a person read.

use std::ffi::OsString;
use std::path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf};

use wq_store::date;

use crate::Context;
use crate::error::{closed, not_written, usage};
use crate::files;
use crate::library::{Entry, Library, NotRead, Version};
use crate::models::{ErrorBody, ErrorDetail, ExportStrategyRequest, Exported, StrategyMode};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::strategies::{library, located};
use crate::pyjson::{self, PyValue};
use crate::types::{Exit, Loc};

/// Under the data root: the files exports write where no path is given.
const EXPORTS: &str = "exports";
/// China Standard Time, which has no daylight saving.
const SHANGHAI: i64 = 8 * 3600;

/// Write saved strategies to one plain JSON file.
pub fn strategy_export(request: ExportStrategyRequest, context: &Context) -> Answer<Exported> {
    let (home, _) = home(context)?;
    let library = library(&home);
    let mut ids: Vec<&str> = Vec::new();
    for id in &request.ids {
        if !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    let entry = |(k, id): (usize, &&str)| library.whole(id).map_err(|why| not_found(why, k)); // its name, its notes
    let entries = ids.iter().enumerate().map(entry).collect::<Answer<Vec<Entry>>>()?;
    let text = text(&library, &entries, request.history)?;
    let path = match request.path.as_deref() {
        None | Some("") => home.join(EXPORTS).join(file_name(&entries, request.history, context)),
        Some(given) => as_given(given),
    };
    files::write(&path, text.as_bytes()).map_err(|error| not_written(&error, vec!["path".into()]))?;
    Ok(Exported {
        path: path.display().to_string(),
        bytes: text.len() as i64,
    })
}

/// The file's text: one strategy without history as itself, a strategy written as code as its text byte for byte; else
/// an array of {name, mode, note, strategy, history}, history oldest first.
fn text(library: &Library, entries: &[Entry], history: bool) -> Answer<String> {
    let refused = |k: usize| move |why| unreadable(why, k);
    if let ([entry], false) = (entries, history) {
        let current = entry.current();
        return match library.code(entry, current.n).map_err(refused(0))? {
            Some(code) if code.ends_with('\n') => Ok(code),
            Some(code) => Ok(code + "\n"),
            None => Ok(pyjson::dumps(&written(library, entry, current).map_err(refused(0))?, 2) + "\n"),
        };
    }
    let mut wrapped = Vec::new();
    for (k, entry) in entries.iter().enumerate() {
        wrapped.push(wrapper(library, entry, history, k)?);
    }
    Ok(pyjson::dumps(&PyValue::List(wrapped), 2) + "\n")
}

/// The k-th strategy with its name, mode and note, and its earlier versions when history is asked for.
fn wrapper(library: &Library, entry: &Entry, history: bool, k: usize) -> Answer<PyValue> {
    let current = entry.current();
    let strategy = written(library, entry, current).map_err(|why| unreadable(why, k))?;
    let mode = match library.mode(&entry.id, current.n) {
        StrategyMode::Code => "code",
        StrategyMode::Form => "form",
    };
    let mut found = vec![
        ("name".to_string(), PyValue::Str(entry.name.clone())),
        ("mode".to_string(), PyValue::Str(mode.to_string())),
    ];
    found.extend(noted(current, strategy));
    if history {
        let mut earlier = Vec::new();
        for version in &entry.versions[..entry.versions.len() - 1] {
            let strategy = written(library, entry, version).map_err(|_| no_history(entry, &version.n, k))?;
            earlier.push(PyValue::Dict(noted(version, strategy)));
        }
        if let Some(n) = entry.lost.first() {
            return Err(no_history(entry, n, k));
        }
        if !earlier.is_empty() {
            found.push(("history".to_string(), PyValue::List(earlier)));
        }
    }
    Ok(PyValue::Dict(found))
}

fn noted(version: &Version, strategy: PyValue) -> Vec<(String, PyValue)> {
    let note = version.note.as_ref().filter(|note| !note.is_empty());
    let note = note.map(|note| ("note".to_string(), PyValue::Str(note.clone())));
    note.into_iter().chain([("strategy".to_string(), strategy)]).collect()
}

/// A version as the file writes it: the object its code reads as, else its form without the trees its formulas' text
/// compiles to.
fn written(library: &Library, entry: &Entry, version: &Version) -> Result<PyValue, NotRead> {
    if let Some(code) = library.code(entry, version.n)? {
        let code = code.strip_prefix('\u{feff}').unwrap_or(&code);
        return pyjson::loads_file(code).ok_or_else(|| library.refusal(entry, version.n));
    }
    let (_, _, strategy) = library.load(&entry.id, Some(version.n))?;
    Ok(without_trees(&pyjson::value(&strategy.form())))
}

fn without_trees(value: &PyValue) -> PyValue {
    match value {
        PyValue::Dict(pairs) => {
            let formula = value.get("text").is_some();
            let kept = pairs.iter().filter(|(key, _)| !(formula && key == "tree"));
            PyValue::Dict(kept.map(|(key, value)| (key.clone(), without_trees(value))).collect())
        }
        PyValue::List(items) => PyValue::List(items.iter().map(without_trees).collect()),
        scalar => scalar.clone(),
    }
}

/// No strategy to export at ids[k]: unknown_strategy for an id that is none too, as Python; one that cannot be opened
/// is refused as strategy_show refuses it.
fn not_found(why: NotRead, k: usize) -> ErrorBody {
    let message = match &why {
        NotRead::NotSaved(_, message) => message.clone(),
        NotRead::Spec(error) if error.code == "bad_ref" => error.to_string(),
        _ => return unreadable(why, k),
    };
    let detail = ErrorDetail::new("unknown_strategy", message.clone(), at(k));
    ErrorBody::new(Exit::NotFound, message, vec![detail], true)
}

/// strategy_show's refusal, at ids[k].
fn unreadable(why: NotRead, k: usize) -> ErrorBody {
    if let NotRead::Closed(path, error) = why {
        return closed(&path, error, at(k));
    }
    let ErrorBody {
        mut detail, complete, ..
    } = located(why, &[]);
    for detail in &mut detail {
        detail.loc = at(k);
    }
    usage(detail, complete)
}

fn no_history(entry: &Entry, n: &dyn std::fmt::Display, k: usize) -> ErrorBody {
    let message = format!("{}@{n} cannot be read: its history cannot be exported", entry.id);
    let mut detail = ErrorDetail::new("hash_mismatch", message, at(k));
    detail.hint = Some(format!("第 {n} 版读不出来，没法连历史一起导出；可以只导出当前版本"));
    usage(vec![detail], true)
}

fn at(k: usize) -> Vec<Loc> {
    vec!["ids".into(), k.into()]
}

/// A path as Python's Path keeps it: without "." parts and doubled separators. Its text is put together here, as
/// PathBuf takes a part "c:x" for one on drive C, which on Windows replaces all before it.
fn as_given(path: &str) -> PathBuf {
    let mut kept = OsString::new();
    let mut after_name = false;
    for part in Path::new(path).components().filter(|part| *part != Component::CurDir) {
        let name = matches!(part, Component::Normal(_) | Component::ParentDir);
        if kept.is_empty() && name && on_drive(part) {
            kept.push("."); // ".\c:x" is no "c:x"
            after_name = true;
        }
        if name && after_name {
            kept.push(MAIN_SEPARATOR_STR);
        }
        kept.push(part);
        after_name = name;
    }
    match kept.is_empty() {
        true => ".".into(),
        false => kept.into(),
    }
}

/// Whether part alone would be read as a path on a drive.
fn on_drive(part: Component) -> bool {
    let first = Path::new(part.as_os_str()).components().next();
    matches!(first, Some(Component::Prefix(_)))
}

/// <name>.json for one strategy without history, else 策略-<today>.json.
fn file_name(entries: &[Entry], history: bool, context: &Context) -> String {
    match entries {
        [entry] if !history => format!("{}.json", files::safe_name(&entry.name)),
        _ => {
            let now = date::parse_timestamp(&(context.fresh.now)()).expect("the time now reads");
            let today = date::iso((now + SHANGHAI).div_euclid(86_400) as i32);
            format!("策略-{today}.json")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each path with str(PurePosixPath(path)), or on Windows str(PureWindowsPath(path)).
    #[cfg(not(windows))]
    const PATHS: &[(&str, &str)] = &[
        ("/a//./b/../x.json", "/a/b/../x.json"),
        ("./x.json", "x.json"),
        ("c:x.json", "c:x.json"),
        ("a/c:x.json/", "a/c:x.json"),
        ("../x.json", "../x.json"),
        ("/", "/"),
        ("./", "."),
    ];
    #[cfg(windows)]
    const PATHS: &[(&str, &str)] = &[
        (r"C:\a\c:x.json", r"C:\a\c:x.json"),
        (r"C:/a//./b\..\x.json", r"C:\a\b\..\x.json"),
        (r".\c:x.json", r".\c:x.json"),
        (r"a\c:x.json", r"a\c:x.json"),
        (r"c:x.json", r"c:x.json"),
        (r"C:.\x.json", r"C:x.json"),
        (r"\x.json", r"\x.json"),
        (r"\\server\share\x.json", r"\\server\share\x.json"),
        (r".\", "."),
    ];

    #[test]
    fn a_path_is_kept_as_pythons_path_keeps_it() {
        for (given, kept) in PATHS {
            assert_eq!(as_given(given).to_str(), Some(*kept), "{given}"); // Path's == would not tell a//b from a/b
        }
    }
}
