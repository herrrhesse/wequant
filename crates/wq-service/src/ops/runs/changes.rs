//! runs pin | rename | delete (wequant/service/storage.py) and runs export | import (wequant/service/transfer.py):
//! what changes the run archive or takes a record out of it. A record is one file, so an export is that file, checked,
//! and an import puts it back byte for byte.

use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::located;
use super::opened::Opened;
use super::orders::Decided;
use crate::Context;
use crate::error::{not_deleted, not_written, usage};
use crate::files::NotWritten;
use crate::models::{
    DeleteRunRequest, ErrorBody, ErrorDetail, ExportRunRequest, Exported, ImportRequest, PinRunRequest,
    RenameRunRequest, RunDeleted, RunImported, RunRenamed, SettingsOut, SettingsRequest,
};
use crate::operations::Answer;
use crate::ops::data::not_found;
use crate::ops::exports::exported;
use crate::ops::homes::home;
use crate::ops::storage::{not_changed, settings_show};
use crate::root_settings;
use crate::runs::{Archive, EXTENSION, NotRead, NotSaved, Record};
use crate::types::Exit;

/// What each file of the Python version's exports begins with, a zip.
const ZIP: [u8; 4] = *b"PK\x03\x04";

/// Pin or unpin an archived run, one that does not read too: the settings then.
pub fn runs_pin(request: PinRunRequest, context: &Context) -> Answer<SettingsOut> {
    let (home, _) = home(context)?;
    archive_with(&home, &request.id)?; // refused before a lock file is made
    root_settings::change(&home, &(context.fresh.now)(), |settings| {
        archive_with(&home, &request.id)?; // a clean-up may have deleted it meanwhile
        settings.pin_run(&request.id, request.pinned);
        Ok(())
    })
    .map_err(|why| not_changed(why, "设置没有改动"))?;
    settings_show(SettingsRequest {}, context)
}

/// Give an archived run a name, or take it off. Its file is written anew beside the old one, which stays until then.
pub fn runs_rename(request: RenameRunRequest, context: &Context) -> Answer<RunRenamed> {
    let (home, _) = home(context)?;
    let (archive, id) = (archive_with(&home, &request.id)?, request.id);
    let name = given_name(request.name);
    // the record is closed before another takes its place, which Windows would not let happen else
    let named = archive.open(&id).and_then(|run| {
        let differs = run.summary.made.name != name;
        let whole = || run.whole_named(name.as_deref()).map(Cow::into_owned);
        differs.then(whole).transpose()
    });
    if let Some(whole) = named.map_err(|why| located(why, vec!["id".into()]))? {
        let saved = archive.replace(&id, &whole);
        saved.map_err(|why| not_saved(why, |error| not_written(error, vec![])))?;
    }
    Ok(RunRenamed { id, name })
}

/// A name as it is kept: without the blanks around it; None for one of blanks alone.
pub fn given_name(name: Option<String>) -> Option<String> {
    let name = name.as_deref().map(str::trim);
    name.filter(|name| !name.is_empty()).map(str::to_string)
}

/// Remove an archived run, pinned or not, whether it reads or not, and its pin.
pub fn runs_delete(request: DeleteRunRequest, context: &Context) -> Answer<RunDeleted> {
    let (home, _) = home(context)?;
    let deleted = archive_with(&home, &request.id)?.delete(&request.id);
    let bytes = deleted.map_err(|why| not_saved(why, not_deleted))?;
    let is_pinned = |found: root_settings::Loaded| found.settings.pinned_runs().contains(&request.id);
    if root_settings::load(&home).is_ok_and(is_pinned) {
        // the run is gone whatever comes of this: a pin of no run does nothing
        let _ = root_settings::change(&home, &(context.fresh.now)(), |settings| {
            settings.pin_run(&request.id, false);
            Ok(())
        });
    }
    Ok(RunDeleted {
        id: request.id,
        bytes: bytes as i64,
    })
}

/// Write an archived run to one file.
pub fn runs_export(request: ExportRunRequest, context: &Context) -> Answer<Exported> {
    let (home, _) = home(context)?;
    let run = archive_with(&home, &request.id)?.open(&request.id);
    let whole = run.and_then(|run| run.whole().map(Cow::into_owned));
    let whole = whole.map_err(|why| located(why, vec!["id".into()]))?;
    let name = || format!("{}{EXTENSION}", request.id);
    exported(&home, request.path.as_deref(), name, &whole)
}

/// Archive the run in a file. One that is here stays as it is: with the same results it only takes the file's name, if
/// it has none; with others the file is refused.
pub fn runs_import(request: ImportRequest, context: &Context) -> Answer<RunImported> {
    let (home, _) = home(context)?;
    let path = Path::new(&request.path);
    let (run, whole) = read(path).map_err(|why| not_imported(path, why))?;
    let (archive, id) = (Archive::new(&home), run.summary.about.id.clone());
    let name = run.summary.made.name.clone();
    let saved = |saved: Result<(), NotSaved>| saved.map_err(|why| not_saved(why, |error| not_written(error, vec![])));
    let refused = |why: String, hint: &str| Err(bad_file(path, &why, hint));
    let compared = archive.open(&id).and_then(|there| {
        let parts = there.differs_from(run.record())?;
        let had = there.summary.made.name.clone();
        let takes_it = parts.is_empty() && had.is_none() && name.is_some();
        let whole = || there.whole_named(name.as_deref()).map(Cow::into_owned);
        let named = takes_it.then(whole).transpose()?;
        Ok((parts, had, named))
    });
    match compared {
        Err(NotRead::Unknown(_)) => {
            saved(archive.add(&id, &whole))?;
            Ok(RunImported { id, added: true, name })
        }
        Ok((parts, had, named)) if parts.is_empty() => {
            if let Some(whole) = named {
                saved(archive.replace(&id, &whole))?;
            }
            let name = had.or(name);
            Ok(RunImported { id, added: false, name })
        }
        Ok((parts, ..)) => refused(
            format!("run {id} is archived with other results ({})", parts.join(", ")),
            "这里已经有同一次回测的记录，结果却不一样，所以没有导入，原来的没有动。想换成这个文件里的，请先删掉原来的那条，再导入一次",
        ),
        Err(NotRead::Damaged(there, why)) => refused(
            format!(
                "run {id} is archived as {}, which does not read: {why}",
                there.display()
            ),
            "这里已经有这次回测的记录，但是它坏了，读不出来，所以没有导入。请先删掉坏的那条，再导入一次",
        ),
        Err(why @ NotRead::Newer(..)) => {
            let mut refusal = located(why, vec!["path".into()]);
            let hint = "这里已经有这次回测的记录，是更新版本的 WeQuant 存的，没有动它：把 WeQuant 更新到最新版就能看";
            refusal.detail[0].hint = Some(hint.into());
            Err(refusal)
        }
        Err(why) => Err(located(why, vec!["path".into()])),
    }
}

/// The run in a file, all that any answer about it reads checked, and the file's bytes.
fn read(path: &Path) -> Result<(Opened, Vec<u8>), NotRead> {
    if !path.is_file() {
        return Err(NotRead::Unknown(format!("no file {}", path.display())));
    }
    let run = Opened::of(Record::open(path)?)?;
    Decided::of(&run, |_, _| true)?;
    let whole = run.record().whole()?.into_owned();
    Ok((run, whole))
}

fn not_imported(path: &Path, why: NotRead) -> ErrorBody {
    match why {
        NotRead::Unknown(message) => not_found("no_file", message, vec!["path".into()]),
        NotRead::Damaged(_, why) if is_zip(path) => bad_file(
            path,
            &why,
            "这看起来是 Python 版导出的回测记录，桌面版不能直接导入：请先在 Python 版里导入它，再用导出工具把 Python 版的数据转成桌面版的",
        ),
        NotRead::Damaged(_, why) => bad_file(
            path,
            &why,
            "这个文件不是桌面版导出的回测记录，或者已经坏了，没有导入：请重新导出一次，再导入新的文件",
        ),
        why => located(why, vec!["path".into()]),
    }
}

fn is_zip(path: &Path) -> bool {
    let mut first = [0; ZIP.len()];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut first))
        .is_ok()
        && first == ZIP
}

/// The refusal of a file to import.
fn bad_file(path: &Path, why: &str, hint: &str) -> ErrorBody {
    let message = format!("{} cannot be imported: {why}", path.display());
    let detail = ErrorDetail {
        hint: Some(hint.to_string()),
        ..ErrorDetail::new("bad_file", message, vec!["path".into()])
    };
    usage(vec![detail], true)
}

/// home's archive, once it has a file of the run id.
fn archive_with(home: &Path, id: &str) -> Answer<Archive> {
    let archive = Archive::new(home);
    match archive.has(id) {
        true => Ok(archive),
        false => Err(not_found(
            "unknown_run",
            format!("no archived run {id}"),
            vec!["id".into()],
        )),
    }
}

/// The archive's refusal to write or delete, failed saying what the system refused.
pub(in crate::ops) fn not_saved(why: NotSaved, failed: fn(&NotWritten) -> ErrorBody) -> ErrorBody {
    match why {
        NotSaved::Refused(why) => located(why, vec!["id".into()]),
        NotSaved::Outside(message) => ErrorBody::one(Exit::Usage, "outside_data_root", message),
        NotSaved::Failed(error) => failed(&error),
    }
}
