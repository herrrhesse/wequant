//! settings show | update and storage usage | cleanup (wequant/service/storage.py) for the App: what a data root takes
//! on disk, and removing what no version needs any more and the oldest runs beyond the archive's limit.
//!
//! The App keeps versions by their roles, at most four (wq_store::roles), and cleans up at each commit: keep_versions
//! is null in its answers and no setting of its own, and changing a setting deletes nothing. It keeps no panels on disk
//! yet, so they take 0 bytes and a clean-up removes none.

use std::io::ErrorKind;
use std::path::Path;

use wq_store::Error;
use wq_store::relocate::size;

use super::data::{damaged, incomplete};
use super::folder_check::shown;
use super::homes::home;
use super::runs::{located, not_saved};
use crate::error::{Closed, closed, not_deleted, not_written, usage};
use crate::folders::{self, Holds};
use crate::lock::Lock;
use crate::models::{
    Cleanup, CleanupRequest, ErrorBody, ErrorDetail, FolderSize, SettingsOut, SettingsRequest, SettingsUpdate,
    StorageUsage, UsageRequest,
};
use crate::operations::Answer;
use crate::root_settings::{self, Loaded, NotChanged};
use crate::runs::Archive;
use crate::{Context, Exit, auto_update};

const NOT_CLEANED: &str = "没有清理";

/// The data root's settings and why any value reads as its default.
// TODO: once data_use_version and data_pin_version are ported, version_in_use and pinned_versions say what they set.
pub fn settings_show(_: SettingsRequest, context: &Context) -> Answer<SettingsOut> {
    let (home, _) = home(context)?;
    let found = settings(&home)?;
    let (problems, problem_hints) = found.problems.into_iter().map(|p| (p.text, p.hint)).unzip();
    Ok(SettingsOut {
        runs_limit_gb: found.settings.runs_limit_gb(),
        keep_versions: None,
        version_in_use: None,
        pinned_versions: Vec::new(),
        pinned_runs: found.settings.pinned_runs(),
        auto_update: found.settings.auto_update(),
        problems,
        problem_hints,
    })
}

/// Set the run archive's limit, where runs beyond a lower one go when the next is saved or at a clean-up; and whether
/// WeQuant updates the data by itself.
pub fn settings_update(request: SettingsUpdate, context: &Context) -> Answer<SettingsOut> {
    if request.keep_versions.is_some() {
        let detail = ErrorDetail {
            hint: Some("App 固定保留当前、上一、候选、可靠这几个版本，不能改个数".into()),
            ..ErrorDetail::new(
                "not_a_setting",
                "keep_versions is no setting of the App, which keeps the current, previous, candidate and reliable version",
                vec!["keep_versions".into()],
            )
        };
        return Err(usage(vec![detail], true));
    }
    let (home, _) = home(context)?;
    if request.auto_update == Some(true) && !settings(&home)?.settings.auto_update() {
        auto_update::turned_on(&shown(&home), context).map_err(|why| not_written(&why, vec![]))?;
    }
    root_settings::change(&home, &(context.fresh.now)(), |settings| {
        if let Some(limit) = request.runs_limit_gb {
            settings.set_runs_limit_gb(limit);
        }
        if let Some(on) = request.auto_update {
            settings.set_auto_update(on);
        }
        Ok(())
    })
    .map_err(|why| not_changed(why, "设置没有改动"))?;
    settings_show(SettingsRequest {}, context)
}

/// Why the settings were not changed, or their lock not taken: undone is what was not done.
pub(super) fn not_changed(why: NotChanged, undone: &str) -> ErrorBody {
    match why {
        NotChanged::Closed(what) => closed(what, vec![]),
        NotChanged::Locked(message) => busy(message, &format!("另一个程序正在保存设置，请再试一次；{undone}")),
        NotChanged::Failed(error) => not_written(&error, vec![]),
        NotChanged::Refused(why) => why,
    }
}

/// How much the current data, the other versions and the runs take, the runs' limit, and what a clean-up would free.
pub fn storage_usage(_: UsageRequest, context: &Context) -> Answer<StorageUsage> {
    let (home, _) = home(context)?;
    let folder = size(&home).ok().map(|(files, bytes)| FolderSize {
        files: files as i64,
        bytes: bytes as i64,
    });
    Ok(StorageUsage {
        folder,
        ..used(&home, "没有统计")?
    })
}

/// Remove what no version needs any more and the oldest runs beyond the archive's limit (only count with dry_run); the
/// usage before and after.
pub fn storage_cleanup(request: CleanupRequest, context: &Context) -> Answer<Cleanup> {
    let (home, _) = home(context)?;
    let refused = |error| not_done(&home, error, NOT_CLEANED);
    let list = wq_store::removable(&home).map_err(refused)?; // a preview is refused as the clean-up is
    let before = used(&home, NOT_CLEANED)?;
    let nothing = before.current == 0 && list.is_empty(); // no lock file is made in a folder without data
    let archive = Archive::new(&home);
    let clean_runs = !request.dry_run && before.free_runs > 0;
    // what refuses to have runs deleted does it before any file is
    let _settings = clean_runs.then(|| hold_pins(&home, &archive, context)).transpose()?;
    let files_removed = match request.dry_run || nothing {
        true => 0,
        false => wq_store::gc(&home).map_err(refused)?.count(),
    };
    let runs_removed = match clean_runs {
        true => delete_beyond_limit(&home, &archive, None)?,
        false => Vec::new(),
    };
    Ok(Cleanup {
        before,
        after: used(&home, NOT_CLEANED)?,
        files_removed: files_removed as i64,
        runs_removed,
        panels_removed: 0,
    })
}

/// The settings' lock, so that no run is pinned while runs are deleted; refused where none may be deleted.
fn hold_pins(home: &Path, archive: &Archive, context: &Context) -> Answer<Lock> {
    archive.check_inside().map_err(|why| not_saved(why, not_deleted))?;
    let lock = root_settings::lock(home, &(context.fresh.now)());
    lock.map_err(|why| not_changed(why, "没有删除任何文件"))
}

/// Remove the oldest runs beyond the archive's limit once the run id is saved, which stays. The run is saved whatever
/// comes of it: what is left is removed the next time.
pub(super) fn clean_runs_beside(home: &Path, archive: &Archive, id: &str, context: &Context) {
    let clean = || match beyond_limit(archive, &settings(home)?, Some(id))?.is_empty() {
        true => Ok(()),
        false => {
            let _settings = hold_pins(home, archive, context)?;
            delete_beyond_limit(home, archive, Some(id)).map(|_| ())
        }
    };
    let _: Answer<()> = clean();
}

/// Remove the oldest runs beyond the archive's limit, but spared: their ids.
fn delete_beyond_limit(home: &Path, archive: &Archive, spared: Option<&str>) -> Answer<Vec<String>> {
    let mut deleted = Vec::new();
    for (id, _) in beyond_limit(archive, &settings(home)?, spared)? {
        archive.delete(&id).map_err(|why| not_saved(why, not_deleted))?;
        deleted.push(id);
    }
    Ok(deleted)
}

// TODO: the raw layer's downloads (raw/baostock) are counted and shown too, once a build and a backfill make many; a
// clean-up leaves them, as they would have to be downloaded again.
fn used(home: &Path, undone: &str) -> Answer<StorageUsage> {
    let (found, archive) = (settings(home)?, Archive::new(home));
    let bytes = wq_store::usage(home).map_err(|error| not_done(home, error, undone))?;
    let free_versions: i64 = bytes.free.iter().map(|(_, bytes)| *bytes as i64).sum();
    let runs = archive.bytes().map_err(|why| located(why, vec![]))? as i64;
    let free_runs: i64 = beyond_limit(&archive, &found, None)?
        .iter()
        .map(|(_, bytes)| *bytes as i64)
        .sum();
    Ok(StorageUsage {
        current: bytes.current as i64,
        versions: bytes.others as i64,
        cache: 0,
        runs,
        runs_limit: i64::try_from(found.settings.runs_limit()).unwrap_or(i64::MAX),
        keep_versions: None,
        free_versions,
        free_cache: 0,
        free_runs,
        free: free_versions + free_runs,
        runs_kept: found.retention().err().filter(|_| runs > 0),
        folder: None,
    })
}

fn settings(home: &Path) -> Answer<Loaded> {
    root_settings::load(home).map_err(|what| closed(what, vec![]))
}

/// The oldest runs beyond the archive's limit, with their bytes, neither a pinned one nor spared: none while the
/// settings do not say which are to stay.
fn beyond_limit(archive: &Archive, settings: &Loaded, spared: Option<&str>) -> Answer<Vec<(String, u64)>> {
    let Ok((limit, mut stay)) = settings.retention() else {
        return Ok(Vec::new());
    };
    stay.extend(spared.map(str::to_string));
    archive.over(limit, &stay).map_err(|why| located(why, vec![]))
}

/// Why nothing was counted or removed (undone). A version that stays has to read, as without its record nothing tells
/// which files are still needed, and to have all its files.
fn not_done(home: &Path, error: Error, undone: &str) -> ErrorBody {
    let message = error.to_string();
    let version = error.path().and_then(version_of);
    let current_reads = || matches!(folders::holds(home), Ok(Holds::AppData));
    match (error, version) {
        (Error::Locked { .. }, _) => busy(message, "正在更新数据，等它结束后再清理；没有删除任何文件"),
        (Error::Linked { path }, _) => {
            let detail = ErrorDetail {
                hint: Some(format!(
                    "{} 是指向别处的链接，这样的数据文件夹只能读，不能清理，以免删掉别处的文件：请把链接换成它指向的文件或文件夹本身；没有删除任何文件",
                    path.display()
                )),
                ..ErrorDetail::new("outside_data_root", message, vec![])
            };
            usage(vec![detail], true)
        }
        (Error::NoRecords { .. }, _) => {
            let hint = format!(
                "这里有数据文件，但没有版本记录，看不出哪些还要用，所以{undone}：请先从备份恢复 manifest.json 和 versions 文件夹"
            );
            incomplete(message, Some(hint), vec![])
        }
        (_, Some(id)) if current_reads() => {
            let hint = format!("数据版本 {id} 的记录读不出来，算不出哪些文件还要用，所以{undone}；当前数据照常能用");
            incomplete(message, Some(hint), vec![])
        }
        (Error::Io { path, source }, None) if source.kind() == ErrorKind::NotFound && current_reads() => {
            let hint = format!(
                "一个旧的数据版本缺了文件 {}，所以{undone}；当前数据照常能用",
                path.display()
            );
            incomplete(message, Some(hint), vec![])
        }
        (Error::Io { path, source }, None)
            if source.kind() != ErrorKind::NotFound && path != home.join("manifest.json") =>
        {
            let what = if path.is_dir() { Closed::folder } else { Closed::file };
            closed(what(&path, source), vec![])
        }
        (error, _) => damaged(home, &error),
    }
}

/// The id of the version whose record path is: versions/<id>.json.
fn version_of(path: &Path) -> Option<u64> {
    let folder = path.parent()?.file_name()?;
    (folder == "versions")
        .then(|| path.file_stem()?.to_str()?.parse().ok())
        .flatten()
}

fn busy(message: String, hint: &str) -> ErrorBody {
    let detail = ErrorDetail {
        hint: Some(hint.to_string()),
        ..ErrorDetail::new("store_busy", message.clone(), vec![])
    };
    ErrorBody::new(Exit::Locked, message, vec![detail], true)
}
