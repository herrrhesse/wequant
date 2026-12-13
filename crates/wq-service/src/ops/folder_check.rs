//! folder_check (App only): what a folder the user picked holds, so the page can say why data_use_home would refuse it
//! before the user asks; the App picks folders with the system's dialog, not with fs_list.

use std::io;
use std::path::Path;

use crate::folders::{self, Holds};
use crate::models::{ErrorBody, ErrorDetail, FolderCheck, FolderCheckRequest};
use crate::operations::Answer;
use crate::{Context, Exit, disk};

/// The folder's kind, why data_use_home would refuse it, its disk's free space, and its size when it holds the App's
/// data. Refused as data_use_home refuses: a file (no_directory), a folder it cannot read (no_access), one in the
/// App's own folders (inside_app_folder).
pub fn folder_check(request: FolderCheckRequest, context: &Context) -> Answer<FolderCheck> {
    let path = folders::normalized(&request.path).map_err(|_| {
        refused(
            Exit::NotFound,
            "no_directory",
            format!("{:?} is not a folder", request.path),
        )
    })?;
    let shown = path.to_string_lossy().into_owned();
    if let Some(own) = folders::protected(&path, &context.protected_dirs) {
        let message = format!("{shown} is in the app's own folder {}", own.display());
        return Err(refused(Exit::Usage, "inside_app_folder", message));
    }
    let holds = folders::holds(&path).map_err(|error| unreadable(&shown, &error))?;
    Ok(FolderCheck {
        kind: holds.kind(),
        why: holds.why(),
        free_bytes: disk::free_bytes(&path).map(bytes),
        data_bytes: data_bytes(&path, &holds),
        has_dirs: folders::has_dirs(&path),
        path: shown,
    })
}

fn data_bytes(path: &Path, holds: &Holds) -> Option<i64> {
    (*holds == Holds::AppData)
        .then(|| folders::data_bytes(path).ok().map(bytes))
        .flatten()
}

fn bytes(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

fn unreadable(path: &str, error: &io::Error) -> ErrorBody {
    if error.kind() == io::ErrorKind::NotADirectory {
        return refused(Exit::NotFound, "no_directory", format!("{path} is not a folder"));
    }
    refused(Exit::Usage, "no_access", format!("cannot read {path}: {error}"))
}

/// A refusal of the folder the request names, its one detail at path.
fn refused(exit: Exit, code: &str, message: String) -> ErrorBody {
    let detail = ErrorDetail::new(code, message.clone(), vec!["path".into()]);
    ErrorBody::new(exit, message, vec![detail], true)
}
