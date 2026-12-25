//! The App's settings outside any data root (Python's user_config, in a file of the App's own): the data root the
//! user chose and how far the first-run setup has got, one JSON object. While the data root gets another place
//! (ops::relocate), also from where and to where: a power cut in between leaves the data at one of the two.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use wq_store::relocate::whereabouts;

use crate::files::{self, NotWritten};
use crate::json::{JsonValue, Object};

/// One read-change-write at a time, so that concurrent calls never lose a change.
static CHANGING: Mutex<()> = Mutex::new(());

const HOME: &str = "home";
const RELOCATING: &str = "relocating";

/// A data root on its way: both places as `home` is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub from: String,
    pub to: String,
    /// The folder is to get the new name; else its files are copied.
    pub renamed: bool,
}

/// The settings in file; empty when it is missing or not a JSON object (they are only remembered choices).
pub fn load(file: &Path) -> Object {
    let text = files::read(file).ok().and_then(|bytes| String::from_utf8(bytes).ok());
    let found = text.and_then(|text| JsonValue::parse(&text).ok());
    match found {
        Some(JsonValue::Object(settings)) => settings,
        _ => Object::new(),
    }
}

/// The settings changed(settings) written to file in one step, atomically: a value null removes its key.
pub fn change(file: &Path, changed: impl FnOnce(Object) -> Object) -> Result<Object, NotWritten> {
    let _one = CHANGING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut settings = changed(load(file));
    settings.retain(|_, value| !value.is_null());
    let text = serde_json::to_string_pretty(&JsonValue::Object(settings.clone())).expect("settings serialize");
    files::write(file, format!("{text}\n").as_bytes())?;
    if cfg!(windows) {
        let _ = named_for_good(file);
    }
    Ok(settings)
}

/// Has Windows write the name of a file just renamed to the disk, which it does for the file, not for its folder: once
/// the settings name the new place, a move deletes the data at the old one, on another disk.
fn named_for_good(file: &Path) -> io::Result<()> {
    fs::OpenOptions::new().write(true).open(file)?.sync_all()
}

/// The data root the user chose last, if any; where a power cut left one on its way, the place it is at.
pub fn configured_home(file: &Path) -> Option<String> {
    home_in(&load(file))
}

fn home_in(settings: &Object) -> Option<String> {
    let home = text(settings.get(HOME));
    let moved = moving_in(settings).filter(|moving| home.as_ref().is_none_or(|home| *home == moving.from));
    let moved = moved.filter(|Moving { from, to, .. }| whereabouts(Path::new(from), Path::new(to)) == Path::new(to));
    moved.map(|moving| moving.to).or(home)
}

/// Uses another data root from now on, wherever the last one was on its way to.
pub fn use_home(file: &Path, home: &str) -> Result<(), NotWritten> {
    change(file, |mut settings| {
        settings.insert(HOME.into(), home.into());
        settings.shift_remove(RELOCATING);
        settings
    })
    .map(|_| ())
}

/// The data root's way to another place, from [`begin_moving`] to [`settled`].
pub fn moving(file: &Path) -> Option<Moving> {
    moving_in(&load(file))
}

/// Notes that the data root begins to move. The settings name it as the note does from now on: written another way, by
/// hand, it would be taken for another folder, and the data not be found at its new place.
pub fn begin_moving(file: &Path, moving: &Moving) -> Result<(), NotWritten> {
    let way = [
        ("from", moving.from.as_str().into()),
        ("to", moving.to.as_str().into()),
        ("renamed", JsonValue::Bool(moving.renamed)),
    ];
    let way = way.map(|(name, value)| (name.to_string(), value));
    change(file, |mut settings| {
        if text(settings.get(HOME)).is_some() {
            settings.insert(HOME.into(), moving.from.as_str().into());
        }
        settings.insert(RELOCATING.into(), JsonValue::Object(Object::from_iter(way)));
        settings
    })
    .map(|_| ())
}

/// The data root is used at its new place; what the note is still kept for (its jobs) comes next.
pub fn arrived(file: &Path, moving: &Moving) -> Result<(), NotWritten> {
    change(file, |mut settings| {
        settings.insert(HOME.into(), moving.to.as_str().into());
        settings
    })
    .map(|_| ())
}

/// Forgets the way: home names the place the data root is at, the new one or still the old one.
pub fn settled(file: &Path) -> Result<(), NotWritten> {
    change(file, |mut settings| {
        if let Some(home) = home_in(&settings) {
            settings.insert(HOME.into(), home.into());
        }
        settings.shift_remove(RELOCATING);
        settings
    })
    .map(|_| ())
}

fn moving_in(settings: &Object) -> Option<Moving> {
    let Some(JsonValue::Object(way)) = settings.get(RELOCATING) else {
        return None;
    };
    Some(Moving {
        from: text(way.get("from"))?,
        to: text(way.get("to"))?,
        renamed: matches!(way.get("renamed"), Some(JsonValue::Bool(true))),
    })
}

fn text(value: Option<&JsonValue>) -> Option<String> {
    match value {
        Some(JsonValue::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::files::tests::{Folder, folder};

    /// The settings with a note of a way to a folder that holds data, or not yet; the note's two places, and the folder
    /// of them all.
    fn noted(name: &str, there: bool) -> (std::path::PathBuf, [String; 2], Folder) {
        let base = folder(&format!("settings-{name}"));
        let places = ["old", "new"].map(|name| base.join(name).to_string_lossy().into_owned());
        if there {
            fs::create_dir_all(base.join("new")).unwrap();
            fs::write(base.join("new/manifest.json"), "{}").unwrap();
        }
        let file = base.join("settings.json");
        let moving = Moving {
            from: places[0].clone(),
            to: places[1].clone(),
            renamed: true,
        };
        begin_moving(&file, &moving).unwrap();
        (file, places, base)
    }

    fn name_home(file: &Path, home: &str) {
        change(file, |mut settings| {
            settings.insert(HOME.into(), home.into());
            settings
        })
        .unwrap();
    }

    #[test]
    fn a_note_tells_of_the_data_in_use_alone() {
        let (file, [old, new], _base) = noted("in-use", true);
        name_home(&file, &old);
        assert_eq!(configured_home(&file), Some(new));
        name_home(&file, "another");
        assert_eq!(configured_home(&file).as_deref(), Some("another"));
    }

    /// Else the default would be taken for the user's choice.
    #[test]
    fn data_at_the_default_place_that_stays_there_is_not_named() {
        let (file, _, _base) = noted("default", false);
        settled(&file).unwrap();
        assert_eq!((configured_home(&file), moving(&file)), (None, None));
    }

    #[test]
    fn a_folder_that_is_chosen_ends_the_way_of_the_last_one() {
        let (file, [old, _], _base) = noted("chosen", true);
        use_home(&file, &old).unwrap();
        assert_eq!((configured_home(&file), moving(&file)), (Some(old), None));
    }
}
