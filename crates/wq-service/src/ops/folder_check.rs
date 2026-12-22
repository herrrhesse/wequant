//! folder_check (App only): what a folder the user picked holds, so the page can say why data_use_home would refuse it
//! before the user asks; the App picks folders with the system's dialog, not with fs_list.

use std::io;
use std::path::{Path, PathBuf};

use crate::folders::{self, Holds, NoFolder};
use crate::models::{ErrorBody, ErrorDetail, FolderCheck, FolderCheckRequest};
use crate::operations::Answer;
use crate::{Context, Exit, disk};

/// The folder's kind, why data_use_home would refuse it, its disk's free space, and its size when it holds the App's
/// data. Refused as data_use_home refuses: a file (no_directory), a folder it cannot read (no_access), one in the
/// App's own folders (inside_app_folder), a name Windows takes for no folder (bad_name).
pub fn folder_check(request: FolderCheckRequest, context: &Context) -> Answer<FolderCheck> {
    let path = target(&request.path, context)?;
    let holds = folders::holds(&path).map_err(|error| unreadable(&path, &error))?;
    Ok(FolderCheck {
        path: shown(&path),
        kind: holds.kind(),
        why: holds.why(),
        free_bytes: disk::free_bytes(&path).map(bytes),
        data_bytes: data_bytes(&path, &holds),
        has_dirs: folders::has_dirs(&path),
    })
}

/// The folder a request names, written as every data root is; refused when it lies in the App's own folders.
pub(crate) fn target(path: &str, context: &Context) -> Answer<PathBuf> {
    let target = folders::normalized(Path::new(path)).map_err(|why| match why {
        NoFolder::Name(..) => bad_name(&why, "path"),
        NoFolder::System(_) => refused(Exit::NotFound, "no_directory", format!("{path:?} is not a folder")),
    })?;
    if let Some(own) = folders::protected(&target, &context.protected_dirs) {
        let message = format!("{} is in the app's own folder {}", shown(&target), own.display());
        return Err(refused(Exit::Usage, "inside_app_folder", message));
    }
    Ok(target)
}

/// The refusal of a path with a name Windows takes for no folder, at field.
pub(crate) fn bad_name(why: &NoFolder, field: &str) -> ErrorBody {
    let mut failure = refused(Exit::Usage, "bad_name", why.to_string());
    failure.detail[0].loc = vec![field.into()];
    failure.detail[0].hint = why.hint();
    failure
}

/// How a path is written in answers.
pub(crate) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The refusal of a folder that folders::holds could not read: no_directory for a file, no_access otherwise.
pub(crate) fn unreadable(path: &Path, error: &io::Error) -> ErrorBody {
    if error.kind() == io::ErrorKind::NotADirectory {
        return refused(
            Exit::NotFound,
            "no_directory",
            format!("{} is not a folder", shown(path)),
        );
    }
    refused(
        Exit::Usage,
        "no_access",
        format!("cannot read {}: {error}", shown(path)),
    )
}

/// A refusal of the folder the request names, its one detail at path.
pub(crate) fn refused(exit: Exit, code: &str, message: String) -> ErrorBody {
    let detail = ErrorDetail::new(code, message.clone(), vec!["path".into()]);
    ErrorBody::new(exit, message, vec![detail], true)
}

fn data_bytes(path: &Path, holds: &Holds) -> Option<i64> {
    (*holds == Holds::AppData)
        .then(|| folders::data_bytes(path).ok().map(bytes))
        .flatten()
}

fn bytes(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
