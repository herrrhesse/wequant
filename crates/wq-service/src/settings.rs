//! The App's settings outside any data root (Python's user_config, in a file of the App's own): the data root the
//! user chose and how far the first-run setup has got, one JSON object.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use crate::json::{JsonValue, Object};

/// One read-change-write at a time, so that concurrent calls never lose a change.
static CHANGING: Mutex<()> = Mutex::new(());

/// The settings in file; empty when it is missing or not a JSON object (they are only remembered choices).
pub fn load(file: &Path) -> Object {
    let found = fs::read_to_string(file)
        .ok()
        .and_then(|text| JsonValue::parse(&text).ok());
    match found {
        Some(JsonValue::Object(settings)) => settings,
        _ => Object::new(),
    }
}

/// The settings changed(settings) written to file in one step, atomically: a value null removes its key.
pub fn change(file: &Path, changed: impl FnOnce(Object) -> Object) -> io::Result<Object> {
    let _one = CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut settings = changed(load(file));
    settings.retain(|_, value| !value.is_null());
    let text = serde_json::to_string_pretty(&JsonValue::Object(settings.clone())).expect("settings serialize");
    replace(file, format!("{text}\n").as_bytes())?;
    Ok(settings)
}

/// The data root the user chose last, if any.
pub fn configured_home(file: &Path) -> Option<String> {
    match load(file).get("home") {
        Some(JsonValue::String(home)) if !home.is_empty() => Some(home.clone()),
        _ => None,
    }
}

/// file's content replaced by bytes: written beside it, then renamed over it, so a reader sees the old or the new.
fn replace(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temporary = file.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, file).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}
