//! What a strategy file holds (service/strategy_file_read.py, S4.10): one strategy, an array of strategies and wrappers
//! {name, strategy, mode, note, history}, or a round 2 .wqstrategy. Every version is checked as strategy code-check
//! checks a text (without the trial), its issues placed in the file's text.

use wq_core::formula::close_match;
use wq_core::strategy::Strategy;

use crate::code::texts::value_words;
use crate::code::{self, CLOSE, Written, is_error, issue, sort};
use crate::jsontext::{Part, Span};
use crate::models::{CodeIssue, CodeIssueLayer, FileKind, IssueLevel, StrategyMode, TextPosition};
use crate::ops::scopes::Data;
use crate::pyjson::{self, PyValue};
use crate::types::Loc;

/// The most characters a file's text may have: as Python's, those of one strategy's text (code::MAX_CODE), which is
/// less than the size a file may have (ops::strategy_files::MAX_BYTES).
const MAX_FILE: usize = 200_000;
/// A wrapper's keys, in the order an export writes them.
const WRAPPER: &[&str] = &["name", "mode", "note", "strategy", "history"];
/// A history entry's keys.
const OLD: &[&str] = &["note", "strategy"];

/// One version: where the file writes its strategy object, its note, and the text a round 2 file says it was saved as.
struct Version {
    loc: Vec<Loc>,
    note: Option<String>,
    code: Option<String>,
}

/// One version checked.
pub struct Checked {
    /// None when it has an error.
    pub strategy: Option<Strategy>,
    pub note: Option<String>,
    /// The text it keeps when saved as code: the file's for a strategy alone, a round 2 file's own, else its object
    /// indented by 2.
    pub code: String,
}

/// One strategy the file holds, its versions checked.
pub struct Held {
    pub n: usize,
    /// The name the file gives it, else the one its file name gives.
    pub wanted: String,
    pub mode: StrategyMode,
    /// Its versions oldest first, history included: none when it is no strategy.
    pub versions: Vec<Checked>,
    /// Its wrapper's problems and every version's issues, placed in the file, errors first.
    pub issues: Vec<CodeIssue>,
    /// The text of its current strategy object: the whole file for a strategy alone; None when it is none.
    pub source: Option<String>,
}

impl Held {
    /// No error in any version: it can be imported.
    pub fn ok(&self) -> bool {
        !self.versions.is_empty() && !self.issues.iter().any(is_error)
    }

    /// Its current version's strategy; None when a version has an error.
    pub fn strategy(&self) -> Option<&Strategy> {
        self.versions.last().filter(|_| self.ok())?.strategy.as_ref()
    }
}

/// A file's text read: its kind, the strategies it holds, unchecked, and its own issues.
pub struct StrategyFile<'t> {
    text: &'t [char],
    written: Option<Written<'t>>,
    pub kind: Option<FileKind>,
    items: Vec<Item>,
    pub issues: Vec<CodeIssue>,
}

/// One strategy as the file writes it: its versions oldest first; whole when the file is this strategy alone.
struct Item {
    n: usize,
    wanted: String,
    mode: StrategyMode,
    versions: Vec<Version>,
    problems: Vec<CodeIssue>,
    whole: bool,
}

/// The strategies text holds, unchecked; stem names those the file leaves unnamed.
pub fn read_file<'t>(text: &'t [char], stem: &str) -> StrategyFile<'t> {
    let mut found = StrategyFile {
        text,
        written: None,
        kind: None,
        items: Vec::new(),
        issues: Vec::new(),
    };
    let file = match Written::read(text, MAX_FILE) {
        Ok(written) => written,
        Err(issues) => {
            found.issues = issues;
            return found;
        }
    };
    match &file.value {
        value @ PyValue::Dict(_) if value.get("format").is_some() => {
            found.kind = Some(FileKind::Legacy);
            found.items = vec![legacy(&file, value, stem)];
        }
        value @ PyValue::Dict(_) => {
            found.kind = Some(FileKind::Strategy);
            found.items = vec![match wraps(value) {
                true => wrapper(&file, value, &[], 1, stem),
                false => Item {
                    whole: true,
                    ..bare(1, stem, &[])
                },
            }];
        }
        PyValue::List(items) if !items.is_empty() => {
            found.kind = Some(FileKind::List);
            found.items = items
                .iter()
                .enumerate()
                .map(|(i, value)| item(&file, value, i, stem))
                .collect();
        }
        _ => found.issues.push(CodeIssue {
            position: file.at(&[], Part::Whole),
            ..issue(IssueLevel::Error, CodeIssueLayer::File, "no_strategies", [])
        }),
    }
    found.written = Some(file);
    found
}

impl StrategyFile<'_> {
    /// How many strategies the file holds.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The strategies with every version checked, on the data given, and every issue placed in the file.
    pub fn checked(&mut self, data: Option<&Data>) -> Vec<Held> {
        let Some(file) = &self.written else { return Vec::new() };
        let items = std::mem::take(&mut self.items);
        items
            .into_iter()
            .map(|item| check(file, self.text, item, data))
            .collect()
    }
}

fn check(file: &Written, text: &[char], item: Item, data: Option<&Data>) -> Held {
    let mut issues = item.problems;
    let (mut versions, mut source) = (Vec::new(), None);
    for (k, version) in item.versions.iter().enumerate() {
        let (start, end) = if item.whole {
            (0, text.len())
        } else {
            span(file, &version.loc)
        };
        let reading = code::checked(&text[start..end], data);
        issues.extend(reading.issues.into_iter().map(|issue| moved(file, start, issue)));
        if let Some(code) = &version.code
            && !reads_as(code, reading.strategy.as_ref())
        {
            let loc = [&version.loc[..version.loc.len() - 1], &["code".into()]].concat();
            issues.push(CodeIssue {
                position: file.at(&loc, Part::Value),
                loc,
                ..issue(
                    IssueLevel::Error,
                    CodeIssueLayer::File,
                    "code_differs",
                    [("version", (k + 1).into())],
                )
            });
        }
        let written: String = text[start..end].iter().collect();
        versions.push(Checked {
            strategy: reading.strategy,
            note: version.note.clone(),
            code: match &version.code {
                _ if item.whole => written.clone(),
                Some(code) => code.clone(),
                None => pyjson::dumps(value_at(&file.value, &version.loc), 2),
            },
        });
        source = Some(written);
    }
    sort(&mut issues);
    Held {
        n: item.n,
        wanted: item.wanted,
        mode: item.mode,
        versions,
        issues,
        source,
    }
}

fn value_at<'v>(value: &'v PyValue, loc: &[Loc]) -> &'v PyValue {
    loc.iter().fold(value, |value, part| match (value, part) {
        (PyValue::List(items), Loc::Index(i)) => &items[*i as usize],
        (value, Loc::Key(key)) => value.get(key).expect("a version is where the file writes it"),
        _ => unreachable!("a version is where the file writes it"),
    })
}

fn span(file: &Written, loc: &[Loc]) -> Span {
    file.place
        .find(loc)
        .expect("a version is where the file writes it")
        .value
}

/// A strategy object at loc as it is.
fn bare(n: usize, wanted: &str, loc: &[Loc]) -> Item {
    Item {
        n,
        wanted: wanted.to_string(),
        mode: StrategyMode::Code,
        versions: vec![Version {
            loc: loc.to_vec(),
            note: None,
            code: None,
        }],
        problems: Vec::new(),
        whole: false,
    }
}

/// The array's item i: a wrapper, a strategy object, else no strategy.
fn item(file: &Written, value: &PyValue, i: usize, stem: &str) -> Item {
    let (n, loc) = (i + 1, [Loc::from(i)]);
    let wanted = format!("{stem} #{n}");
    if matches!(value, PyValue::Dict(_)) {
        return match wraps(value) {
            true => wrapper(file, value, &loc, n, &wanted),
            false => bare(n, &wanted, &loc),
        };
    }
    let params = [("n", n.into()), ("value", value_words(value).into())];
    let problem = CodeIssue {
        position: file.at(&loc, Part::Whole),
        loc: loc.to_vec(),
        ..issue(IssueLevel::Error, CodeIssueLayer::File, "not_a_strategy", params)
    };
    Item {
        versions: Vec::new(),
        problems: vec![problem],
        ..bare(n, &wanted, &loc)
    }
}

/// A wrapper {name, strategy, mode, note, history}: its versions, history first; each key written wrong a problem.
fn wrapper(file: &Written, value: &PyValue, loc: &[Loc], n: usize, default: &str) -> Item {
    let at = |key: &str| [loc, &[key.into()]].concat();
    let mut problems = unknown(file, value, loc, WRAPPER);
    let mut bad = |key: &str, advice: &str| problems.push(bad_wrapper(file, at(key), key, advice, Part::Value));
    let name = value.get("name").and_then(not_blank);
    if value.get("name").is_some() && name.is_none() {
        bad("name", "要是不空的文字");
    }
    let mode = match value.get("mode") {
        None => Some(StrategyMode::Code),
        Some(PyValue::Str(mode)) if mode == "code" => Some(StrategyMode::Code),
        Some(PyValue::Str(mode)) if mode == "form" => Some(StrategyMode::Form),
        Some(_) => None,
    };
    if mode.is_none() {
        bad("mode", "只能是 form 或 code");
    }
    if !matches!(value.get("note"), None | Some(PyValue::Null | PyValue::Str(_))) {
        bad("note", "要是文字");
    }
    let history: &[PyValue] = match value.get("history") {
        None => &[],
        Some(PyValue::List(history)) => history,
        Some(_) => {
            bad("history", r#"要是数组：[{"note": …, "strategy": { }}, …]"#);
            &[]
        }
    };
    let mut versions = Vec::new();
    for (k, old) in history.iter().enumerate() {
        let entry = [at("history"), vec![k.into()]].concat();
        if !wraps(old) {
            let key = format!("history 第 {} 项", k + 1);
            let advice = r#"要写成 {"note": …, "strategy": { }}"#;
            problems.push(bad_wrapper(file, entry, &key, advice, Part::Value));
            continue;
        }
        problems.extend(unknown(file, old, &entry, OLD));
        versions.push(Version {
            loc: [entry, vec!["strategy".into()]].concat(),
            note: note(old),
            code: None,
        });
    }
    versions.push(Version {
        loc: at("strategy"),
        note: note(value),
        code: None,
    });
    Item {
        n,
        wanted: name
            .map_or(default, |name| name.trim_matches(wq_store::pyunicode::is_space))
            .to_string(),
        mode: mode.unwrap_or(StrategyMode::Code),
        versions,
        problems,
        whole: false,
    }
}

/// A round 2 .wqstrategy {format, id, name, versions: [{note, strategy, code?}]}: written as code when its current
/// version carries its text.
fn legacy(file: &Written, value: &PyValue, stem: &str) -> Item {
    let (mut versions, mut problems) = (Vec::new(), Vec::new());
    let written: &[PyValue] = match value.get("versions") {
        Some(PyValue::List(versions)) => versions,
        _ => &[],
    };
    for (k, old) in written.iter().enumerate() {
        let entry = [Loc::from("versions"), k.into()];
        if !wraps(old) {
            let key = format!("versions 第 {} 项", k + 1);
            let advice = "旧策略文件的版本要有 strategy 对象";
            problems.push(bad_wrapper(file, entry.to_vec(), &key, advice, Part::Value));
            continue;
        }
        let code = match old.get("code") {
            Some(PyValue::Str(code)) => Some(code.clone()),
            _ => None,
        };
        versions.push(Version {
            loc: [&entry[..], &["strategy".into()]].concat(),
            note: note(old),
            code,
        });
    }
    if versions.is_empty() && problems.is_empty() {
        let advice = "旧策略文件里没有版本";
        problems.push(bad_wrapper(
            file,
            vec!["versions".into()],
            "versions",
            advice,
            Part::Value,
        ));
    }
    let as_code = versions.last().is_some_and(|current| current.code.is_some());
    Item {
        n: 1,
        wanted: value.get("name").and_then(not_blank).unwrap_or(stem).to_string(),
        mode: if as_code {
            StrategyMode::Code
        } else {
            StrategyMode::Form
        },
        versions,
        problems,
        whole: false,
    }
}

/// A wrapper or a history entry has a strategy object; a strategy has no strategy field.
fn wraps(value: &PyValue) -> bool {
    matches!(value.get("strategy"), Some(PyValue::Dict(_)))
}

/// The note of a wrapper or a history entry; None for an empty one or one that is no text.
fn note(value: &PyValue) -> Option<String> {
    match value.get("note") {
        Some(PyValue::Str(note)) if !note.is_empty() => Some(note.clone()),
        _ => None,
    }
}

/// A name of more than spaces.
fn not_blank(value: &PyValue) -> Option<&str> {
    match value {
        PyValue::Str(text) if !text.chars().all(wq_store::pyunicode::is_space) => Some(text),
        _ => None,
    }
}

/// The keys of the object at loc outside keys, each with the closest one.
fn unknown(file: &Written, value: &PyValue, loc: &[Loc], keys: &'static [&str]) -> Vec<CodeIssue> {
    let PyValue::Dict(pairs) = value else { return Vec::new() };
    let unknown = pairs
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| !keys.contains(key));
    let problem = |key: &str| {
        let advice = match close_match(key, keys.iter().copied(), CLOSE) {
            Some(close) => format!("不认识，是不是想写 {close}？"),
            None => format!("不认识；这里能写的是 {}", keys.join("、")),
        };
        bad_wrapper(file, [loc, &[key.into()]].concat(), key, &advice, Part::Key)
    };
    unknown.map(problem).collect()
}

fn bad_wrapper(file: &Written, loc: Vec<Loc>, key: &str, advice: &str, part: Part) -> CodeIssue {
    let params = [("key", key.into()), ("advice", advice.into())];
    CodeIssue {
        position: file.at(&loc, part),
        loc,
        ..issue(IssueLevel::Error, CodeIssueLayer::File, "bad_wrapper", params)
    }
}

/// A round 2 file's code text reads as the strategy its version holds.
fn reads_as(code: &str, strategy: Option<&Strategy>) -> bool {
    let text: Vec<char> = code.chars().collect();
    let written = code::strategy_of(&text);
    let same = |written: Strategy| strategy.is_some_and(|strategy| written.key() == strategy.key());
    written.is_ok_and(same)
}

/// An issue of the text from offset start of the file on, placed in the file.
fn moved(file: &Written, start: usize, issue: CodeIssue) -> CodeIssue {
    let (line, col) = file.lines.at(start);
    let (line, col) = (line as i64 - 1, col as i64 - 1);
    let position = issue.position.map(|p| TextPosition {
        line: p.line + line,
        col: if p.line == 1 { p.col + col } else { p.col },
        end_line: p.end_line + line,
        end_col: if p.end_line == 1 { p.end_col + col } else { p.end_col },
        token: p.token,
    });
    CodeIssue { position, ..issue }
}
