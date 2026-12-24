//! data_versions and data_version_change, operations only the App has: the versions it keeps by their roles
//! (wq_store::roles), and what the user changes about them (wq_store::change). The list answers while manifest.json
//! reads, whatever is wrong with the versions: it is where a user leaves a damaged one.

use std::collections::BTreeMap;
use std::path::Path;

use wq_store::date::{parse_iso, parse_timestamp, timestamp};
use wq_store::roles::{MIN_AGE_DAYS, Rule, candidacy};
use wq_store::scope;
use wq_store::version::{CANDIDATE, Manifest, MarkedBy, RELIABLE, VersionDoc, Why};
use wq_store::{Action, Change, Problem, Refusal, change, read_check, read_version, trouble};

use super::data::{incomplete, manifest, not_found};
use super::folder_check::shown;
use super::homes::home;
use super::labels::reason_text;
use super::scopes::scope_label;
use super::status::{day, next_trading_day, params};
use super::update::{failed, now, refused};
use crate::Context;
use crate::models::{
    CandidateRef, ErrorBody, ErrorDetail, KeptVersion, KeptVersions, KeptVersionsRequest, NoCandidate, ReliableBy,
    RolledBackFrom, RuledOutBy, VersionAction, VersionChangeRequest, VersionChanged, VersionRef, VersionRole,
};
use crate::operations::Answer;
use crate::types::Exit;

/// The data versions kept, each with its roles, and what is wrong with one that cannot be used.
pub fn data_versions(_: KeptVersionsRequest, context: &Context) -> Answer<KeptVersions> {
    let (home, _) = home(context)?;
    settled(&home, |m| kept_versions(&home, m))
}

/// What read finds by manifest.json, once that is the same before and after: a version it read of may go meanwhile.
fn settled<T>(home: &Path, mut read: impl FnMut(&Manifest) -> T) -> Answer<T> {
    let mut m = manifest(home)?;
    loop {
        let found = read(&m);
        let since = manifest(home)?;
        if since == m {
            return Ok(found);
        }
        m = since;
    }
}

/// Change a version's role; with dry_run, the same answer and nothing changed. Refused while a job of the folder's data
/// is not finished: it goes on from the version that was in use when it began.
pub fn data_version_change(request: VersionChangeRequest, context: &Context) -> Answer<VersionChanged> {
    let (home, _) = home(context)?;
    let jobs = context.jobs.as_ref();
    let _between = jobs
        .map(|queue| queue.without_jobs_in(&shown(&home), busy))
        .transpose()?;
    let before = manifest(&home)?;
    let names: BTreeMap<u64, VersionRef> = before.kept().into_iter().map(|id| (id, named(&home, id))).collect();
    let version = request.version.unsigned_abs();
    let asked = Change {
        action: action(request.action),
        version,
        seen: &request.state,
        dry_run: request.dry_run,
    };
    let after = match change(&home, asked, now(context)) {
        Ok(changed) => changed.manifest,
        Err(error) => return Err(refusal(&home, &request, error)),
    };
    // before is what was changed: its state is the one the user saw
    let named = |ids: Vec<u64>| ids.iter().filter_map(|id| names.get(id).cloned()).collect();
    let kept = after.kept();
    let last = read_version(&home, after.current)
        .ok()
        .and_then(|doc| parse_iso(&doc.calendar.last?));
    Ok(VersionChanged {
        removed: named(before.kept().difference(&kept).copied().collect()),
        removed_by_next_version: named(
            after
                .previous
                .into_iter()
                .filter(|&id| roles(&after, id).len() == 1)
                .collect(),
        ),
        next_update_from: last.and_then(|last| next_trading_day(&home, last)),
        reliable_after: after.reliable().and_then(|id| names.get(&id).cloned()),
        candidate_after: after
            .candidate()
            .and_then(|id| candidate(&read_version(&home, id).ok()?)),
        built_on_it: named(kept.into_iter().filter(|&id| after.is_built_on(id, version)).collect()),
    })
}

/// data_status' word on every page that the data are those the user went back to; None when they are not.
pub(super) fn rolled_back_from(home: &Path, m: &Manifest) -> Option<RolledBackFrom> {
    let from = left_behind(m)?;
    Some(RolledBackFrom {
        id: from as i64,
        name: named(home, from).name,
        readable: trouble(home, from).is_none(),
        kept: roles(m, from).len() > 1,
        state: m.state(),
    })
}

/// The version in use before the user went back: the previous one, where it is newer than the current one.
fn left_behind(m: &Manifest) -> Option<u64> {
    m.previous.filter(|&previous| previous > m.current)
}

fn kept_versions(home: &Path, m: &Manifest) -> KeptVersions {
    KeptVersions {
        state: m.state(),
        versions: m.kept().into_iter().rev().map(|id| kept_version(home, m, id)).collect(),
        rolled_back_from: left_behind(m).map(|id| id as i64),
        no_candidate: no_candidate(home, m),
    }
}

fn kept_version(home: &Path, m: &Manifest, id: u64) -> KeptVersion {
    let doc = read_version(home, id).ok();
    let hint = trouble(home, id).map(|problem| damage(home, m, id, &problem));
    let marked = m.marks.get(RELIABLE).filter(|mark| mark.version == id);
    let of_candidate = doc.as_ref().filter(|_| m.marked(CANDIDATE) == Some(id));
    let doc = doc.as_ref();
    KeptVersion {
        id: id as i64,
        name: doc.map(|doc| doc.name.clone()),
        roles: roles(m, id),
        readable: hint.is_none(),
        hint,
        reliable_by: marked.map(|mark| match mark.by {
            MarkedBy::User => ReliableBy::User,
            MarkedBy::Auto => ReliableBy::Auto,
        }),
        first_date: doc.and_then(|doc| day(doc.calendar.first.as_deref())),
        last_trade_date: doc.and_then(|doc| day(doc.calendar.last.as_deref())),
        scope_label: doc.and_then(|doc| Some(scope_label(&scope::held(doc).ok()?.first()?.scope))),
        stock_count: doc.map(|doc| doc.codes as i64),
        reason_code: doc.map(|doc| doc.reason.code.clone()),
        reason_params: doc.map(|doc| params(&doc.reason)),
        reason: doc.map(|doc| reason_text(&doc.reason)),
        created_at: doc.map(|doc| doc.created_at.clone()),
        full_at: of_candidate.and_then(full_at),
        ruled_out: ruled_out(m, id),
    }
}

fn roles(m: &Manifest, id: u64) -> Vec<VersionRole> {
    let holders = [
        (Some(m.current), VersionRole::Current),
        (m.previous, VersionRole::Previous),
        (m.candidate(), VersionRole::Candidate),
        (m.reliable(), VersionRole::Reliable),
    ];
    let held = holders.into_iter().filter(|(holder, _)| *holder == Some(id));
    held.map(|(_, role)| role).collect()
}

/// When a candidate has been watched long enough.
fn full_at(doc: &VersionDoc) -> Option<String> {
    let born = parse_timestamp(&doc.created_at)?;
    Some(timestamp(born + MIN_AGE_DAYS * 86_400))
}

fn candidate(doc: &VersionDoc) -> Option<CandidateRef> {
    Some(CandidateRef {
        id: doc.id as i64,
        name: doc.name.clone(),
        full_at: full_at(doc)?,
    })
}

fn named(home: &Path, id: u64) -> VersionRef {
    VersionRef {
        id: id as i64,
        name: read_version(home, id).ok().map(|doc| doc.name),
    }
}

fn ruled_out(m: &Manifest, id: u64) -> Option<RuledOutBy> {
    let shown = [
        (Why::MarkedBad, RuledOutBy::MarkedBad),
        (Why::ErrorIssue, RuledOutBy::ErrorIssue),
        (Why::RolledBack, RuledOutBy::RolledBack),
    ];
    let found = shown.into_iter().find(|(why, _)| m.is_ruled_out_as(id, *why));
    found.map(|(_, by)| by)
}

/// Why the version in use is not the candidate, where nothing is: the first rule it does not meet.
fn no_candidate(home: &Path, m: &Manifest) -> Option<NoCandidate> {
    if m.candidate().is_some() {
        return None;
    }
    let verdict = candidacy(home, m, m.current).ok()?;
    let broken = verdict.reasons.iter().find(|reason| !reason.passed)?;
    match broken.rule {
        Rule::BuiltIn => Some(NoCandidate::NotUpdatedHere),
        Rule::NotRuledOut => Some(NoCandidate::RuledOut),
        Rule::NewerThanReliable => None,
        Rule::NoNewErrorIssue if read_version(home, m.current).ok()?.reason.code == "first_build" => {
            Some(NoCandidate::FirstBuildErrors)
        }
        Rule::NoNewErrorIssue => Some(NoCandidate::NewErrors),
        Rule::Checked => match read_check(home, m.current) {
            Ok(Some(record)) if record.errors > 0 => Some(NoCandidate::CheckFailed),
            _ => Some(NoCandidate::NotChecked),
        },
    }
}

/// What is wrong with a version that cannot be used, and what follows.
fn damage(home: &Path, m: &Manifest, id: u64, problem: &Problem) -> String {
    let record = read_version(home, id).is_err();
    let follows = match (id == m.current, record) {
        (true, true) => "，选股、个股和今日页都用不了",
        (true, false) => "，要用到它的地方会出错",
        (false, _) => "，不能退回到它，也不能标为可靠",
    };
    let and = if record {
        "。在这一版不再保留之前，不会清理旧文件"
    } else {
        ""
    };
    format!("{}{follows}{and}。", wrong(home, id, problem))
}

fn wrong(home: &Path, id: u64, problem: &Problem) -> String {
    let what = match read_version(home, id) {
        Err(wq_store::Error::OtherFormat { found, reads, .. }) if found > u64::from(reads) => {
            return "这一版是更新的 WeQuant 写的，请先更新 WeQuant 才能打开它".into();
        }
        Err(wq_store::Error::OtherFormat { .. }) => return "这一版的数据格式旧了，现在的 WeQuant 读不了".into(),
        Err(_) => "记录",
        Ok(_) => "数据文件",
    };
    let how = match home.join(&problem.path).exists() {
        true => "读不出来，或者不完整",
        false => "不见了",
    };
    format!("这一版的{what} {} {how}", problem.path)
}

/// What is wrong with the version in use where a page needs it, and the way out: another version kept, where one can be
/// used. None where nothing is wrong with its files: they are of another format, or manifest.json does not say which
/// version it is.
pub(super) fn way_out(home: &Path) -> Option<String> {
    let m = wq_store::read_manifest(home).ok()??;
    if matches!(read_version(home, m.current), Err(wq_store::Error::OtherFormat { .. })) {
        return None;
    }
    let wrong = format!("正在使用的{}", wrong(home, m.current, &trouble(home, m.current)?));
    let another_reads = m.kept().into_iter().any(|id| trouble(home, id).is_none());
    Some(match another_reads {
        true => format!("{wrong}：可以在「数据」页退回到留着的另一版；有备份的话，也可以恢复这个文件"),
        false => {
            format!("{wrong}：请先从备份恢复这个文件；确定不要这些数据，就选一个空文件夹重新建库")
        }
    })
}

fn action(asked: VersionAction) -> Action {
    match asked {
        VersionAction::Use => Action::Use,
        VersionAction::MarkReliable => Action::MarkReliable,
        VersionAction::ClearReliable => Action::ClearReliable,
        VersionAction::MarkBad => Action::MarkBad,
    }
}

/// Why nothing was changed.
fn refusal(home: &Path, request: &VersionChangeRequest, error: wq_store::Error) -> ErrorBody {
    let version = request.version.unsigned_abs();
    let message = error.to_string();
    let wq_store::Error::Refused { why, .. } = &error else {
        return match manifest(home).ok().zip(trouble(home, version)) {
            Some((m, problem)) if matches!(request.action, VersionAction::Use | VersionAction::MarkReliable) => {
                incomplete(
                    message,
                    Some(damage(home, &m, version, &problem)),
                    vec!["version".into()],
                )
            }
            _ => failed(home, error.into(), "改一次"),
        };
    };
    let impossible = |hint: &str| {
        at(
            "version",
            refused(Exit::Usage, "change_not_possible", message.clone(), hint.into()),
        )
    };
    match why {
        Refusal::VersionsChanged => {
            let hint = "数据版本刚刚变了，可能是更新刚做完，也可能在另一个窗口里改过。请看过现在的版本再选";
            at("state", refused(Exit::Usage, "versions_changed", message, hint.into()))
        }
        Refusal::NotKept => not_found("version_not_kept", message, vec!["version".into()]),
        Refusal::InUse if request.action == VersionAction::MarkBad => {
            impossible("正在使用的这一版不能标为有问题：请先退回到别的一版，再来标它")
        }
        Refusal::InUse => impossible("现在用的就是这一版"),
        Refusal::Already if request.action == VersionAction::MarkBad => impossible("这一版已经标为有问题了"),
        Refusal::Already => impossible("这一版已经是你标的可靠版了"),
        Refusal::NotReliable => impossible("这一版不是可靠版，没有标记可以取消"),
        Refusal::ChosenAutomatically => {
            impossible("这个可靠版是自动选的，没有你的标记可以取消。想换一版，就把那一版标为可靠")
        }
    }
}

/// A refusal at a field of the request.
fn at(field: &str, mut refusal: ErrorBody) -> ErrorBody {
    let detail: &mut ErrorDetail = &mut refusal.detail[0];
    detail.loc = vec![field.into()];
    refusal
}

/// The refusal while a job of this data is not finished.
fn busy() -> ErrorBody {
    refused(
        Exit::Locked,
        "store_busy",
        "a background job of this data has not finished".into(),
        "有更新、补历史、扩大范围或者换位置的任务还没有做完，排队的也算。请等它做完，或者先取消它".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::folder;

    /// An update that ends meanwhile may delete a version that was read of.
    #[test]
    fn what_is_read_while_a_version_is_committed_is_read_again() {
        let root = folder("versions-settled");
        std::fs::create_dir_all(&root).unwrap();
        let commit = |id: u64| {
            let manifest = serde_json::to_string(&Manifest::new(id, id.checked_sub(1))).unwrap();
            std::fs::write(root.join("manifest.json"), manifest).unwrap();
        };
        commit(5);
        let mut reads = 0;
        let found = settled(&root, |m| {
            reads += 1;
            if reads == 1 {
                commit(6);
            }
            m.current
        });
        assert_eq!((found, reads), (Ok(6), 2));
    }
}
