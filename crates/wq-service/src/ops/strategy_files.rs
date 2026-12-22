//! strategy import-preview (wequant/service/strategy_files.py, S4.10): the strategies a file holds, each checked.

use std::collections::HashSet;

use wq_core::strategy::Strategy;
use wq_core::strategy::summary::{sentence, summary};

use crate::Context;
use crate::code::is_error;
use crate::error::usage;
use crate::library::Listed;
use crate::models::{ErrorDetail, ImportItem, ImportPreview, StrategyFileText};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::pools::Data;
use crate::ops::strategies::library;
use crate::strategy_file::{Held, read_file};

/// A file's text, in UTF-8.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_STRATEGIES: usize = 500;
/// The issues an item shows.
const SHOWN: usize = 5;

/// The strategies a file holds, each checked as code-check checks a text; nothing is saved.
pub fn strategy_import_preview(request: StrategyFileText, context: &Context) -> Answer<ImportPreview> {
    let (home, _) = home(context)?;
    let refused = |code, message| usage(vec![ErrorDetail::new(code, message, vec!["text".into()])], true);
    if request.text.len() > MAX_BYTES {
        let size = request.text.len() as f64 / 1024.0 / 1024.0;
        let message = format!(
            "the file has {size:.1} MB of text; at most {} MB",
            MAX_BYTES / 1024 / 1024
        );
        return Err(refused("file_too_large", message));
    }
    let text: Vec<char> = request.text.chars().collect();
    let mut file = read_file(&text, stem(&request.file_name));
    if file.len() > MAX_STRATEGIES {
        let message = format!("the file has {} strategies; at most {MAX_STRATEGIES}", file.len());
        return Err(refused("too_many_strategies", message));
    }
    let saved = library(&home).listed();
    let mut taken = saved.names();
    let mut items = Vec::new();
    for held in file.checked(Data::read(&home).as_ref()) {
        let name = free(&held.wanted, &taken);
        taken.insert(name.clone());
        items.push(item(held, name, &saved));
    }
    Ok(ImportPreview {
        ok: file.issues.is_empty() && items.iter().all(|item| item.ok),
        kind: file.kind,
        issues: file.issues,
        items,
    })
}

fn item(held: Held, name: String, saved: &Listed) -> ImportItem {
    let hash = held.strategy.as_ref().map(Strategy::hash);
    let errors = held.issues.iter().filter(|issue| is_error(issue)).count();
    ImportItem {
        n: held.n as i64,
        name,
        wanted_name: held.wanted,
        mode: held.mode,
        versions: held.versions as i64,
        ok: held.strategy.is_some(),
        errors: errors as i64,
        warnings: (held.issues.len() - errors) as i64,
        issues: held.issues.into_iter().take(SHOWN).collect(),
        summary: held.strategy.as_ref().map(|strategy| sentence(&summary(strategy))),
        saved_as: hash.as_ref().map_or_else(Vec::new, |hash| saved.saved_as(hash)),
        strategy_hash: hash,
        source: held.source,
    }
}

/// Path(file_name).stem, which names a strategy the file leaves unnamed; 策略 when it has none.
fn stem(file_name: &str) -> &str {
    let mut parts = file_name.split(std::path::is_separator);
    let name = parts.rfind(|part| !["", "."].contains(part)).unwrap_or("策略");
    match name.rfind('.') {
        Some(dot) if 0 < dot && dot < name.len() - 1 => &name[..dot],
        _ => name,
    }
}

/// wanted, or wanted (2), (3)… while taken.
fn free(wanted: &str, taken: &HashSet<String>) -> String {
    let numbered = (2..).map(|n| format!("{wanted} ({n})"));
    let mut names = std::iter::once(wanted.to_string()).chain(numbered);
    names.find(|name| !taken.contains(name)).expect("one of them is free")
}
