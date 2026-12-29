//! strategy import-preview and import (wequant/service/strategy_files.py, S4.10): the strategies a file holds, each
//! checked, then the ones picked saved, all or none.

use std::collections::HashSet;
use std::path::Path;

use wq_core::strategy::Strategy;
use wq_core::strategy::summary::{sentence, summary};

use crate::code::is_error;
use crate::error::usage;
use crate::library::{Content, Entry, Library, Listed, NotSaved};
use crate::models::{
    CodeIssue, ErrorDetail, FileKind, ImportItem, ImportPick, ImportPreview, ImportedStrategy, StrategiesImported,
    StrategyFileText, StrategyImportRequest, StrategyMode,
};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::scopes::Data;
use crate::ops::strategies::{library, not_listed, not_saved};
use crate::strategy_file::{Held, read_file};
use crate::{Context, Fresh};

/// A file's text, in UTF-8.
pub(crate) const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_STRATEGIES: usize = 500;
/// The issues an item shows.
const SHOWN: usize = 5;

/// A file's strategies, checked.
struct Found {
    kind: Option<FileKind>,
    issues: Vec<CodeIssue>,
    held: Vec<Held>,
}

/// The strategies a file holds, each checked as code-check checks a text; nothing is saved.
pub fn strategy_import_preview(request: StrategyFileText, context: &Context) -> Answer<ImportPreview> {
    let (home, _) = home(context)?;
    let found = read(&request.text, &request.file_name, &home)?;
    let saved = library(&home).listed().unwrap_or_default(); // it only adds names and saved_as
    let mut taken = saved.names();
    let mut items = Vec::new();
    for held in found.held {
        let name = free(&held.wanted, &mut taken);
        items.push(item(held, name, &saved));
    }
    Ok(ImportPreview {
        ok: found.issues.is_empty() && items.iter().all(|item| item.ok),
        kind: found.kind,
        issues: found.issues,
        items,
    })
}

/// Save the strategies picked, each under a new id; USAGE and nothing saved when any has an error, and none stays when
/// saving one fails.
pub fn strategy_import(request: StrategyImportRequest, context: &Context) -> Answer<StrategiesImported> {
    let (home, _) = home(context)?;
    let found = read(&request.text, &request.file_name, &home)?;
    if let Some(first) = found.issues.first() {
        let message = format!(
            "the file has {} error(s), nothing was imported; the first: {}",
            found.issues.len(),
            first.text
        );
        let detail = ErrorDetail {
            position: first.position.clone(),
            ..ErrorDetail::new("file_has_errors", message, vec!["text".into()])
        };
        return Err(usage(vec![detail], true));
    }
    let picks = request.picks.unwrap_or_else(|| {
        let every = found.held.iter().map(|held| held.n as i64);
        every
            .map(|n| ImportPick {
                n,
                name: None,
                mode: None,
            })
            .collect()
    });
    let chosen = chosen(&found.held, &picks)?;
    let library = library(&home);
    let mut taken = library.listed().map_err(not_listed)?.names();
    let (mut made, mut saved) = (Vec::new(), Vec::new());
    for (pick, held) in picks.iter().zip(chosen) {
        let name = free(pick.name.as_ref().unwrap_or(&held.wanted), &mut taken);
        let mode = pick.mode.unwrap_or(held.mode);
        match save(&library, held, &name, mode, context.fresh, &mut made) {
            Ok(entry) => saved.push(ImportedStrategy {
                n: pick.n,
                versions: entry.versions.len() as i64,
                id: entry.id,
                name,
                mode,
            }),
            Err(error) => {
                made.iter().for_each(|id| library.discard(id));
                return Err(not_saved(error));
            }
        }
    }
    Ok(StrategiesImported { strategies: saved })
}

/// The file's strategies, checked; USAGE when it is over the limits.
fn read(text: &str, file_name: &str, home: &Path) -> Answer<Found> {
    let refused = |code, message| usage(vec![ErrorDetail::new(code, message, vec!["text".into()])], true);
    if text.len() > MAX_BYTES {
        let size = text.len() as f64 / 1024.0 / 1024.0;
        let message = format!(
            "the file has {size:.1} MB of text; at most {} MB",
            MAX_BYTES / 1024 / 1024
        );
        return Err(refused("file_too_large", message));
    }
    let text: Vec<char> = text.chars().collect();
    let mut file = read_file(&text, stem(file_name));
    if file.len() > MAX_STRATEGIES {
        let message = format!("the file has {} strategies; at most {MAX_STRATEGIES}", file.len());
        return Err(refused("too_many_strategies", message));
    }
    Ok(Found {
        held: file.checked(Data::read(home).as_ref()),
        kind: file.kind,
        issues: file.issues,
    })
}

/// The strategies picked; USAGE naming each pick that is not in the file, picked twice or has an error.
fn chosen<'h>(held: &'h [Held], picks: &[ImportPick]) -> Answer<Vec<&'h Held>> {
    let (mut problems, mut found) = (Vec::new(), Vec::new());
    for (k, pick) in picks.iter().enumerate() {
        let (n, at) = (pick.n, || vec!["picks".into(), k.into()]);
        let number = || [at(), vec!["n".into()]].concat();
        let picked = usize::try_from(n).ok().and_then(|n| held.get(n.checked_sub(1)?));
        match picked {
            None => {
                let message = format!("no strategy {n} in the file, which has {}", held.len());
                problems.push(ErrorDetail::new("unknown_pick", message, number()));
            }
            Some(_) if picks[..k].iter().any(|earlier| earlier.n == n) => {
                let message = format!("strategy {n} is picked twice");
                problems.push(ErrorDetail::new("pick_twice", message, number()));
            }
            Some(held) if !held.ok() => {
                let errors: Vec<&CodeIssue> = held.issues.iter().filter(|issue| is_error(issue)).collect();
                let message = format!(
                    "strategy {n} ({}) has {} error(s), nothing was imported; the first: {}",
                    held.wanted,
                    errors.len(),
                    errors[0].text
                );
                problems.push(ErrorDetail {
                    position: errors[0].position.clone(),
                    ..ErrorDetail::new("pick_has_errors", message, at())
                });
            }
            Some(held) => found.push(held),
        }
    }
    match problems.is_empty() {
        true => Ok(found),
        false => Err(usage(problems, true)),
    }
}

/// held's versions saved in order as a new strategy named name, whose id is added to made.
fn save(
    library: &Library,
    held: &Held,
    name: &str,
    mode: StrategyMode,
    fresh: Fresh,
    made: &mut Vec<String>,
) -> Result<Entry, NotSaved> {
    let id = library.new_id(fresh.token)?;
    made.push(id.clone());
    let mut entry = None;
    for version in &held.versions {
        let content = Content {
            strategy: version.strategy.as_ref().expect("a strategy without errors"),
            code: (mode == StrategyMode::Code).then_some(&version.code),
            note: version.note.as_deref(),
        };
        entry = Some(library.save(&id, Some(name), &content, &(fresh.now)())?.0);
    }
    Ok(entry.expect("a strategy to import has a version"))
}

fn item(held: Held, name: String, saved: &Listed) -> ImportItem {
    let hash = held.strategy().map(Strategy::hash);
    let errors = held.issues.iter().filter(|issue| is_error(issue)).count();
    ImportItem {
        n: held.n as i64,
        name,
        mode: held.mode,
        versions: held.versions.len() as i64,
        ok: held.ok(),
        errors: errors as i64,
        warnings: (held.issues.len() - errors) as i64,
        summary: held.strategy().map(|strategy| sentence(&summary(strategy))),
        saved_as: hash.as_ref().map_or_else(Vec::new, |hash| saved.saved_as(hash)),
        strategy_hash: hash,
        wanted_name: held.wanted,
        issues: held.issues.into_iter().take(SHOWN).collect(),
        source: held.source,
    }
}

/// Path(file_name).stem, which names a strategy the file leaves unnamed; 策略 when it has none.
fn stem(file_name: &str) -> &str {
    let path = if cfg!(windows) {
        after_drive(file_name)
    } else {
        file_name
    };
    let mut parts = path.split(std::path::is_separator);
    let name = parts.rfind(|part| !["", "."].contains(part)).unwrap_or("策略");
    match name.rfind('.') {
        Some(dot) if 0 < dot && dot < name.len() - 1 => &name[..dot],
        _ => name,
    }
}

/// What follows the drive (C:) or the share (//server/share) of a Windows path, as ntpath.splitroot reads them; nothing
/// follows a share without its second name.
fn after_drive(path: &str) -> &str {
    let separator = |c: char| ['/', '\\'].contains(&c);
    if path.starts_with(separator) && path[1..].starts_with(separator) {
        let start = path.get(..8).map(|start| start.replace('/', "\\").to_uppercase());
        let names = if start.as_deref() == Some(r"\\?\UNC\") { 8 } else { 2 };
        return path[names..].splitn(3, separator).nth(2).unwrap_or_default();
    }
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some(_), Some(':')) => chars.as_str(),
        _ => path,
    }
}

/// wanted, or wanted (2), (3)… while taken; then taken too.
fn free(wanted: &str, taken: &mut HashSet<String>) -> String {
    let numbered = (2..).map(|n| format!("{wanted} ({n})"));
    let mut names = std::iter::once(wanted.to_string()).chain(numbered);
    names
        .find(|name| taken.insert(name.clone()))
        .expect("one of them is free")
}

#[cfg(test)]
mod tests {
    use super::after_drive;

    /// PureWindowsPath's drive cut off; the fixture's file names compare the whole of it in Windows' CI.
    #[test]
    fn a_windows_path_goes_on_after_its_drive_or_share() {
        let cases = [
            ("x.y", "x.y"),
            ("é:x.y", "x.y"),
            (r"C:\a\x.y", r"\a\x.y"),
            ("a:b:c.y", "b:c.y"),
            (r"\x.y", r"\x.y"),
            ("//x.y", ""),
            ("///x.y", ""),
            (r"\\srv\x.y", ""),
            (r"\\srv\share\a/x.y", "a/x.y"),
            (r"\\?\C:\x.y", "x.y"),
            (r"\\?\UNC\srv\x.y", ""),
            ("//?/unc/srv/share/x.y", "x.y"),
        ];
        for (path, rest) in cases {
            assert_eq!(after_drive(path), rest, "{path}");
        }
    }
}
