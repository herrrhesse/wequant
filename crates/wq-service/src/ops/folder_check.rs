//! folder_check (App only): what a folder the user picked holds, so the page can say why data_use_home would refuse it
//! before the user asks; the App picks folders with the system's dialog, not with fs_list.

use std::io;
use std::path::{Path, PathBuf};

use wq_data::build::Before;
use wq_store::relocate::{copy_of, obstacle, size};
use wq_store::{TRADING_DAYS, TradingDays, read_manifest, read_version};

use super::data::rebuildable;
use super::homes::in_use;
use super::scopes::scope_out;
use crate::error::{Closed, closed};
use crate::folders::{self, Holds, NoFolder, Untold};
use crate::models::{
    ErrorBody, ErrorDetail, FolderCheck, FolderCheckRequest, FolderKind, UnreadableFile, UnusedCopy, Years,
};
use crate::operations::Answer;
use crate::{Context, Exit, disk};

const CALENDAR_UNREADABLE: &str = "交易日历（trading_days.json）读不出来：用到周线或月线的选股、解释和公式试算，还有调仓日程，现在都不能用；别的不受影响。更新一次数据会重新写好它，或者从备份恢复这个文件";

/// The folder's kind, why data_use_home would refuse it, its disk's free space, and its size when it holds the App's
/// data. Refused as data_use_home refuses: a file (no_directory), a folder it cannot read (no_access), one whose
/// build.json it cannot read now (no_access, file_in_use), one in the App's own folders (inside_app_folder), a name
/// Windows takes for no folder (bad_name).
pub fn folder_check(request: FolderCheckRequest, context: &Context) -> Answer<FolderCheck> {
    let path = target(&request.path, context, "path")?;
    let holds = folders::holds(&path).map_err(|why| unreadable(&path, why))?;
    let before = match &holds {
        Holds::UnfinishedBuild(before) => before.clone(),
        _ => Before::default(),
    };
    let copy = unused_copy(&path, &holds, context);
    Ok(FolderCheck {
        path: shown(&path),
        kind: copy.as_ref().map_or(holds.kind(), |_| FolderKind::UnusedCopy),
        why: holds.why(),
        free_bytes: disk::free_bytes(&path).map(bytes),
        data_bytes: data_bytes(&path, &holds),
        last_day: (holds == Holds::AppData).then(|| last_day(&path)).flatten(),
        has_dirs: folders::has_dirs(&path),
        unreadable: unreadable_files(&path, &holds),
        years: before.years.and_then(|years| Years::of(years.into())),
        scope: before.scope.as_ref().map(scope_out),
        pool_name: before.pool_name,
        copy,
        rebuildable: rebuildable(&holds).is_some(),
    })
}

/// Whose copy the folder is while it was never used; None for any other folder.
fn unused_copy(path: &Path, holds: &Holds, context: &Context) -> Option<UnusedCopy> {
    let from = match holds {
        Holds::UnfinishedCopy(from) => from.clone(),
        Holds::AppData => copy_of(path).ok().flatten()?,
        _ => return None,
    };
    let goes_on = |(home, _): (PathBuf, _)| matches!(obstacle(&home, path), Ok(None));
    Some(UnusedCopy {
        from: shown(&from),
        of_current: in_use(context).is_ok_and(goes_on),
        whole: *holds == Holds::AppData,
    })
}

/// The last trading day of the App's data in root.
pub(crate) fn last_day(root: &Path) -> Option<String> {
    let current = read_manifest(root).ok()??.current;
    read_version(root, current).ok()?.calendar.last
}

/// The trading calendar beside complete data where it does not read: the data opens without it.
fn unreadable_files(path: &Path, holds: &Holds) -> Vec<UnreadableFile> {
    match TradingDays::read(path) {
        Err(_) if *holds == Holds::AppData => vec![UnreadableFile {
            file: TRADING_DAYS.into(),
            hint: CALENDAR_UNREADABLE.into(),
        }],
        _ => Vec::new(),
    }
}

/// The folder a request names at field, written as every data root is; refused when it lies in the App's own folders.
pub(crate) fn target(path: &str, context: &Context, field: &str) -> Answer<PathBuf> {
    let refused = |exit, code, message: String| {
        let detail = ErrorDetail::new(code, message.clone(), vec![field.into()]);
        ErrorBody::new(exit, message, vec![detail], true)
    };
    let target = folders::normalized(Path::new(path)).map_err(|why| match why {
        NoFolder::Name(..) => bad_name(&why, field),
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

/// The refusal of a folder that folders::holds could not tell of: no_directory for a file, no_access for a folder that
/// does not read, a closed file's own where it is one inside.
pub(crate) fn unreadable(path: &Path, why: Untold) -> ErrorBody {
    let error = match why {
        Untold::File(file, error) => return closed(Closed::file(&file, error), vec!["path".into()]),
        Untold::Folder(error) => error,
    };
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
    let count = match holds {
        Holds::AppData => folders::data_bytes(path).ok()?,
        Holds::UnfinishedCopy(_) => size(path).ok()?.1,
        _ => return None,
    };
    Some(bytes(count))
}

fn bytes(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
