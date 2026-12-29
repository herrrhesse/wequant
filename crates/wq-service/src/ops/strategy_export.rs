//! strategy export (wequant/service/strategy_files.py, wequant/storage/files.py; S4.10): saved strategies as one plain
//! JSON file, which strategy import and a person read.

use wq_store::date;

use crate::Context;
use crate::error::{closed, usage};
use crate::files;
use crate::library::{Entry, Library, NotRead, Version};
use crate::models::{ErrorBody, ErrorDetail, ExportStrategyRequest, Exported, StrategyMode};
use crate::operations::Answer;
use crate::ops::exports::exported;
use crate::ops::homes::home;
use crate::ops::strategies::{library, located};
use crate::pyjson::{self, PyValue};
use crate::types::{Exit, Loc};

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
    let name = || file_name(&entries, request.history, context);
    exported(&home, request.path.as_deref(), name, text.as_bytes())
}

/// The file's text. One strategy without history: one written as code is its text byte for byte, one made in the form is
/// {name, mode, note, strategy}, so that an import opens it in the form again, under its name. Else an array of
/// {name, mode, note, strategy, history}, history oldest first.
fn text(library: &Library, entries: &[Entry], history: bool) -> Answer<String> {
    let refused = |k: usize| move |why| unreadable(why, k);
    if let ([entry], false) = (entries, history) {
        return match library.code(entry, entry.current()).map_err(refused(0))? {
            Some(code) if code.ends_with('\n') => Ok(code),
            Some(code) => Ok(code + "\n"),
            None => Ok(pyjson::dumps(&wrapper(library, entry, false, 0)?, 2) + "\n"),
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
            let newer = |why: &NotRead| matches!(why, NotRead::Newer(_));
            let strategy =
                written(library, entry, version).map_err(|why| no_history(entry, &version.n, newer(&why), k))?;
            earlier.push(PyValue::Dict(noted(version, strategy)));
        }
        if let Some(n) = entry.lost.first() {
            return Err(no_history(entry, n, false, k));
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
    if let Some(code) = library.code(entry, version)? {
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
    if let NotRead::Closed(what) = why {
        return closed(what, at(k));
    }
    let ErrorBody {
        mut detail, complete, ..
    } = located(why, &[]);
    for detail in &mut detail {
        detail.loc = at(k);
    }
    usage(detail, complete)
}

/// Version n of ids[k], an earlier one, does not open: newer, as a newer WeQuant saved it.
fn no_history(entry: &Entry, n: &dyn std::fmt::Display, newer: bool, k: usize) -> ErrorBody {
    let (code, why) = match newer {
        true => ("saved_by_newer", "是用更新版本的 WeQuant 保存的（没有坏）"),
        false => ("hash_mismatch", "读不出来"),
    };
    let message = format!("{}@{n} cannot be read: its history cannot be exported", entry.id);
    let mut detail = ErrorDetail::new(code, message, at(k));
    detail.hint = Some(format!("第 {n} 版{why}，没法连历史一起导出；可以只导出当前版本"));
    usage(vec![detail], true)
}

fn at(k: usize) -> Vec<Loc> {
    vec!["ids".into(), k.into()]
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
