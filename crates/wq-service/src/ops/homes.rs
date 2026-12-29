//! data use-home and setup status | save (homes.py) for the App: which folder is the data root, and how far the
//! first-run setup has got. Both live in the App's settings file, never in the Python version's; the App takes only a
//! folder that holds its own data, or with empty_ok a new or empty one, as folder_check tells beforehand.

use std::path::{Path, PathBuf};
use std::time::Duration;

use wq_store::WriteLock;
use wq_store::relocate;

use super::folder_check::{bad_name, refused, shown, target, unreadable};
use super::update;
use crate::files::{self, NotWritten};
use crate::folders::{self, Holds, Incomplete, NoFolder};
use crate::json::{JsonValue, Object};
use crate::models::{
    ErrorBody, ErrorDetail, HomeSource, HomeSwitched, JobInfo, SetupSaveRequest, SetupState, SetupStatus,
    SetupStatusRequest, UseHomeRequest,
};
use crate::operations::Answer;
use crate::{Context, Exit, settings};

/// Of an unfinished build where data is asked for.
const UNFINISHED: &str = "这里上次建库没有做完，还没有能用的数据：请选「用 BaoStock 新建」接着建";

/// The data root in use and whether it needs the first-run setup; never fails on an empty or missing folder, nor on
/// one the settings name in a way Windows takes for no folder: the setup opens, and folder_check says why. One whose
/// version in use cannot be used holds data, as Python's is_data_root has it: the user goes back to another one on the
/// data page (data_versions). So does one whose manifest.json is gone, damaged or a newer App's: the pages say what to
/// restore or to make anew (data_rebuild_manifest), or to update WeQuant. Data files without any version are none yet:
/// a first build may be writing them, and the setup shows it.
pub fn setup_status(_: SetupStatusRequest, context: &Context) -> Answer<SetupStatus> {
    let (home, home_source) = in_use(context)?;
    let has_data = folders::normalized(&home).is_ok_and(|home| match wq_store::read_manifest(&home) {
        Ok(Some(_)) => true,
        Err(wq_store::Error::OtherFormat { found, reads, .. }) => found > u64::from(reads),
        _ => matches!(
            folders::holds(&home),
            Ok(Holds::Incomplete(Incomplete::NoManifest | Incomplete::DamagedManifest))
        ),
    });
    Ok(SetupStatus {
        home: shown(&home),
        home_source,
        has_data,
        needs_setup: !has_data,
        setup: saved_setup(context),
    })
}

/// Keep the setup's progress in the settings, each field given replacing the saved one, stamped updated_at; clear
/// forgets it.
pub fn setup_save(request: SetupSaveRequest, context: &Context) -> Answer<SetupStatus> {
    let file = settings_file(context)?;
    for (field, path) in [("home", &request.home), ("import_path", &request.import_path)] {
        if let Some(Some(path)) = path
            && let Err(why @ NoFolder::Name(..)) = folders::normalized(Path::new(path))
        {
            return Err(bad_name(&why, field));
        }
    }
    let given = given(&request);
    settings::change(file, |mut saved| {
        let setup = if request.clear {
            JsonValue::Null
        } else {
            let mut setup = match saved.shift_remove("setup") {
                Some(JsonValue::Object(setup)) => setup,
                _ => Object::new(),
            };
            setup.extend(given);
            JsonValue::Object(setup)
        };
        saved.insert("setup".into(), setup);
        saved
    })
    .map_err(|error| not_written(&error))?;
    setup_status(SetupStatusRequest {}, context)
}

/// Use another folder that holds the App's complete data, or with empty_ok a new or empty one (made when missing) or
/// one with an unfinished first build; refused, with the reason folder_check gives as why, for any other folder.
pub fn data_use_home(request: UseHomeRequest, context: &Context) -> Answer<HomeSwitched> {
    let target = target(&request.path, context, "path")?;
    let holds = folders::holds(&target).map_err(|why| unreadable(&target, why))?;
    let fresh = request.empty_ok && matches!(holds, Holds::Missing | Holds::Empty | Holds::UnfinishedBuild(_));
    if !fresh && holds != Holds::AppData {
        return Err(refusal(&target, &holds, request.empty_ok));
    }
    let file = settings_file(context)?;
    let (current, _) = in_use(context)?;
    stays(&current, context)?;
    let _held = held(&current)?;
    if holds == Holds::AppData {
        used(&target)?;
    }
    if holds == Holds::Missing {
        std::fs::create_dir_all(&target).map_err(|error| {
            refused(
                Exit::Usage,
                "no_access",
                format!("cannot make {}: {error}", shown(&target)),
            )
        })?;
    }
    settings::use_home(file, &shown(&target)).map_err(|error| not_written(&error))?;
    Ok(HomeSwitched {
        home: shown(&target),
        previous: shown(&current),
    })
}

/// The data root in use and where it comes from (homes._source): the caller's (an argument, or the environment's),
/// the one the settings name, else the default. Refused when it has a name Windows takes for no folder.
pub fn home(context: &Context) -> Answer<(PathBuf, HomeSource)> {
    let written = |path: &Path| {
        folders::normalized(path).map_err(|why| {
            let detail = why.hint().map(|hint| ErrorDetail {
                hint: Some(hint),
                ..ErrorDetail::new("bad_name", why.to_string(), vec![])
            });
            let message = format!("{}: {why}", path.display());
            ErrorBody::new(Exit::Usage, message, detail.into_iter().collect(), true)
        })
    };
    match (&context.home, saved_home(context), &context.default_home) {
        (Some(home), saved, _) => {
            let home = written(home)?;
            let source = if context.home_from_environment {
                HomeSource::Environment
            } else if saved.and_then(|saved| folders::normalized(&saved).ok()).as_ref() == Some(&home) {
                HomeSource::Config
            } else {
                HomeSource::Argument
            };
            Ok((home, source))
        }
        (None, Some(saved), _) => Ok((written(&saved)?, HomeSource::Config)),
        (None, None, Some(default)) => Ok((written(default)?, HomeSource::Default)),
        (None, None, None) => Err(ErrorBody::new(
            Exit::Internal,
            "no data root: the caller names none and has no default",
            vec![],
            true,
        )),
    }
}

/// home, but the folder the settings name as they write it where it is refused: another can be chosen.
pub(crate) fn in_use(context: &Context) -> Answer<(PathBuf, HomeSource)> {
    match (home(context), &context.home, saved_home(context)) {
        (Err(_), None, Some(saved)) => Ok((saved, HomeSource::Config)),
        (found, ..) => found,
    }
}

/// The data root the settings name, as they write it.
fn saved_home(context: &Context) -> Option<PathBuf> {
    let saved = context.settings.as_deref().and_then(settings::configured_home);
    saved.map(PathBuf::from)
}

/// Why data_use_home refuses a folder, with folder_check's why as the hint.
pub(crate) fn refusal(target: &Path, holds: &Holds, empty_ok: bool) -> ErrorBody {
    let at = shown(target);
    let (exit, code, message) = match holds {
        Holds::Missing => (Exit::NotFound, "no_directory", format!("{at} is not a folder")),
        Holds::PythonData => (
            Exit::Usage,
            "python_data_root",
            format!("{at} holds the Python version's data"),
        ),
        Holds::Incomplete(why) => (Exit::Usage, "data_root_incomplete", incomplete(&at, why)),
        Holds::UnfinishedBuild(_) => (
            Exit::Usage,
            "data_root_incomplete",
            format!("{at}: its first build has not ended"),
        ),
        Holds::UnfinishedCopy(from) => (
            Exit::Usage,
            "data_root_incomplete",
            format!("{at}: the copy of {} has not ended", shown(from)),
        ),
        Holds::Other if empty_ok => (
            Exit::Usage,
            "not_empty",
            format!("{at} holds other files and no WeQuant data"),
        ),
        _ => (Exit::Usage, "not_a_data_root", format!("{at} holds no WeQuant data")),
    };
    let mut failure = refused(exit, code, message);
    let why = match holds {
        Holds::UnfinishedBuild(_) => Some(UNFINISHED.to_string()),
        holds => holds.why(),
    };
    if let Some(why) = why {
        failure.detail[0].hint = Some(why);
    }
    failure
}

fn incomplete(at: &str, why: &Incomplete) -> String {
    match why {
        Incomplete::Older => format!("{at}: the data is of an older format"),
        Incomplete::Newer => format!("{at}: the data is of a newer format"),
        Incomplete::Missing { files, version } => format!("{at}: {files} files of version {version} are missing"),
        Incomplete::Unreadable => format!("{at}: the current version's manifest cannot be read"),
        Incomplete::NoManifest => format!("{at}: it holds versions but no manifest.json"),
        Incomplete::DamagedManifest => format!("{at}: its manifest.json cannot be read"),
        Incomplete::NoRecords => format!("{at}: it holds data files but no version"),
    }
}

/// Refused with store_busy while a job that puts the data root in use somewhere else waits to start: it would take that
/// place into use, though the user has chosen another one since. One that runs has the writer lock.
fn stays(home: &Path, context: &Context) -> Answer<()> {
    let jobs = context
        .jobs
        .as_ref()
        .map(|queue| queue.unfinished())
        .unwrap_or_default();
    let home = shown(home);
    let leaves =
        |job: &JobInfo| job.kind == "data_relocate" && job.home.as_ref().is_some_and(|at| folders::same(at, &home));
    if !jobs.iter().any(leaves) {
        return Ok(());
    }
    let hint = "已经安排把现在的数据换到别的位置，还没有做完：请等它做完，或者先取消它，再换数据文件夹";
    let message = format!("a job is to put {home} somewhere else");
    Err(update::refused(Exit::Locked, "store_busy", message, hint.into()))
}

/// Before an operation saves in the data root in use without its write lock (wq_store::relocate::begin_use). The answer
/// is the context to save in: it names that root, for the settings may name another by then, still being copied to.
pub(crate) fn begin_use(context: &Context) -> Answer<Context> {
    let mut there = context.clone();
    if let Ok((home, _)) = home(context) {
        used(&home)?;
        there.home = Some(home);
    } // else the operation says why
    Ok(there)
}

/// What was copied to root and never used counts as used from now on: the next copy does not go over it.
fn used(root: &Path) -> Answer<()> {
    relocate::begin_use(root).map_err(|error| {
        let message = error.to_string();
        match error {
            wq_store::Error::Locked { .. } => {
                let hint = "另一个 WeQuant 正在往这个数据文件夹里复制数据：请等它做完再试";
                update::refused(Exit::Locked, "store_busy", message, hint.into())
            }
            wq_store::Error::Io { path, source } => {
                let why = files::failure(source);
                crate::error::not_written(&NotWritten { path, why }, vec![])
            }
            _ => ErrorBody::new(Exit::Internal, message, vec![], true),
        }
    })
}

/// The writer lock of the data root in use while it holds the App's data (none to hold for another folder); LOCKED
/// store_busy while another writer has it.
fn held(home: &Path) -> Answer<Option<WriteLock>> {
    if !matches!(
        folders::holds(home),
        Ok(Holds::AppData | Holds::Incomplete(_) | Holds::UnfinishedBuild(_))
    ) {
        return Ok(None);
    }
    match WriteLock::acquire(home, Duration::ZERO) {
        Ok(lock) => Ok(Some(lock)),
        Err(error @ wq_store::Error::Locked { .. }) => {
            let message = error.to_string();
            let detail = ErrorDetail::new("store_busy", message.clone(), vec![]);
            Err(ErrorBody::new(Exit::Locked, message, vec![detail], true))
        }
        Err(error) => Err(refused(Exit::Usage, "no_access", error.to_string())),
    }
}

/// The setup's progress the settings hold; all null when none is saved or it does not read.
fn saved_setup(context: &Context) -> SetupState {
    let saved = context
        .settings
        .as_deref()
        .map(settings::load)
        .and_then(|mut settings| settings.shift_remove("setup"));
    saved
        .and_then(|setup| serde_json::from_str(&setup.to_json()).ok())
        .unwrap_or_default()
}

/// The fields a save gives (null ones too), and updated_at now.
fn given(request: &SetupSaveRequest) -> Object {
    let fields = [
        ("step", request.step.as_ref().map(JsonValue::of)),
        ("source", request.source.as_ref().map(JsonValue::of)),
        ("home", request.home.as_ref().map(JsonValue::of)),
        ("years", request.years.as_ref().map(JsonValue::of)),
        ("job_id", request.job_id.as_ref().map(JsonValue::of)),
        ("import_path", request.import_path.as_ref().map(JsonValue::of)),
        ("backfill", request.backfill.as_ref().map(JsonValue::of)),
    ];
    let mut given: Object = fields
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_string(), value?)))
        .collect();
    given.insert("updated_at".into(), wq_store::date::utc_now().into());
    given
}

pub(super) fn settings_file(context: &Context) -> Answer<&Path> {
    context.settings.as_deref().ok_or_else(|| {
        ErrorBody::new(
            Exit::Internal,
            "this caller keeps no settings: the App remembers the data root and the setup",
            vec![],
            true,
        )
    })
}

fn not_written(error: &NotWritten) -> ErrorBody {
    ErrorBody::new(
        Exit::Internal,
        format!("cannot write the settings: {error}"),
        vec![],
        true,
    )
}
