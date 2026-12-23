//! A first build cut short: what its data directory says of it, and that a build after it ends as one never cut short.

use super::*;
use crate::date;
use crate::first_build::{BUILD, BuildPlan, Unfinished, finish_first, unfinished};
use crate::scope::Scope;

fn plan() -> BuildPlan {
    BuildPlan {
        first: date::parse_iso("2021-03-03").unwrap(),
        last: date::parse_iso("2024-03-02").unwrap(),
        years: 3,
        scope: Scope::new(false, &["000300.SH".into()], &["600000.SH".into()]).unwrap(),
        pool_name: Some("我的".into()),
        started_at: NOW_TEXT.into(),
    }
}

const NOW_TEXT: &str = "2024-03-03T02:00:00+00:00";

/// A first build of sample that stops there.
fn build(root: &Path, sample: &Sample, stop: Stop) -> crate::Result<u64> {
    let mut writer = Writer::begin(root)?;
    sample.put(&mut writer);
    writer.commit_until(meta("first_build"), stop)
}

fn state(root: &Path) -> &'static str {
    match unfinished(root, false).unwrap() {
        None => "none",
        Some(Unfinished::Downloading(_)) => "downloading",
        Some(Unfinished::Written(_)) => "written",
    }
}

/// The process ends before the version's file, after it and after build.json; then the build is done again.
#[test]
fn a_first_build_cut_short_at_its_commit_ends_as_one_that_was_not() {
    let sample = Sample::new(17);
    let whole = TempDir::new("whole");
    plan().write(whole.path()).unwrap();
    assert_eq!(build(whole.path(), &sample, Stop::Never).unwrap(), 1);
    let expected = files_of(whole.path());
    assert!(!expected.contains_key(Path::new(BUILD)));

    for (stop, left) in [
        (Stop::AfterFiles, "downloading"),
        (Stop::AfterVersion, "written"),
        (Stop::AfterBuildPlan, "written"),
    ] {
        let dir = TempDir::new("cut-short");
        plan().write(dir.path()).unwrap();
        build(dir.path(), &sample, stop).unwrap_err();
        assert_eq!(state(dir.path()), left, "{stop:?}");
        assert_eq!(dir.path().join(BUILD).exists(), stop != Stop::AfterBuildPlan);
        if left == "written" {
            assert!(finish_first(dir.path(), || false).unwrap());
        } else {
            plan().write(dir.path()).unwrap();
            build(dir.path(), &sample, Stop::Never).unwrap();
        }
        let after = files_of(dir.path());
        assert!(
            after == expected,
            "{stop:?}: {:?}, not {:?}",
            after.keys(),
            expected.keys()
        );
        assert_reads(dir.path(), &sample);
    }
}

#[test]
fn a_first_build_whose_manifest_is_refused_has_its_plan_back() {
    let dir = TempDir::new("plan-back");
    plan().write(dir.path()).unwrap();
    let before = files_of(dir.path());
    REFUSED.set(Some(("manifest.json", false)));
    let refused = build(dir.path(), &Sample::new(17), Stop::Never);
    REFUSED.set(None);
    refused.unwrap_err();
    assert_eq!(files_of(dir.path()), before);
    assert_eq!(
        unfinished(dir.path(), false).unwrap(),
        Some(Unfinished::Downloading(Some(plan())))
    );
}

#[cfg(windows)]
#[test]
fn a_plan_another_program_holds_open_fails_no_commit() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;
    let (dir, sample) = (TempDir::new("plan-open"), Sample::new(17));
    plan().write(dir.path()).unwrap();
    let file = dir.path().join(BUILD);
    let open = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&file);
    build(dir.path(), &sample, Stop::Never).unwrap();
    assert!(file.exists());
    drop(open.unwrap());
    sample.commit(dir.path(), "daily_update");
    assert!(!file.exists());
}

/// Nor read; the next commit takes it away.
#[test]
fn a_plan_that_cannot_be_deleted_fails_no_commit() {
    let dir = TempDir::new("plan-stays");
    let sample = Sample::new(17);
    let in_the_way = dir.path().join(BUILD).join("open");
    fs::create_dir_all(&in_the_way).unwrap();
    build(dir.path(), &sample, Stop::Never).unwrap();
    assert_reads(dir.path(), &sample);

    fs::remove_dir_all(dir.path().join(BUILD)).unwrap();
    fs::write(dir.path().join(BUILD), b"{}").unwrap();
    assert_eq!(
        unfinished(dir.path(), true).unwrap(),
        None,
        "the manifest says what is there"
    );
    assert!(plan().write(dir.path()).is_err());
    sample.commit(dir.path(), "daily_update");
    assert!(!dir.path().join(BUILD).exists());
}

/// Taken for a damaged one, a build would begin anew with today's dates and download everything again.
#[test]
fn a_plan_that_does_not_read_now_is_an_error_and_no_damaged_one() {
    let dir = TempDir::new("plan-not-now");
    plan().write(dir.path()).unwrap();
    let held = NotNow::hold(dir.path().join(BUILD));
    for downloads in [true, false] {
        let refused = unfinished(dir.path(), downloads);
        assert!(matches!(refused, Err(Error::Io { .. })), "{refused:?}");
    }
    drop(held);
    let found = unfinished(dir.path(), true).unwrap();
    assert_eq!(found, Some(Unfinished::Downloading(Some(plan()))));
}

/// What happened to one of the version's files.
type Damage = fn(&Path) -> std::io::Result<()>;

/// What is in the folder beside the version's data files, and what that says without a manifest.json: with downloads,
/// and without.
#[test]
fn a_first_build_is_told_from_data_that_lost_its_records() {
    const NEWER: &str = r#"{"format": 2}"#;
    let sample = Sample::new(17);
    let whole = |_: &Path| Ok(());
    let made = |build_json: Option<&str>, versions: &[u64], reason: &str, damage: Damage| {
        let dir = TempDir::new("told");
        sample.commit(dir.path(), reason);
        fs::remove_file(dir.path().join("manifest.json")).unwrap();
        let mut axes = fs::read_dir(dir.path().join("axis")).unwrap();
        damage(&axes.next().unwrap().unwrap().path()).unwrap();
        let first = fs::read(dir.path().join("versions/1.json")).unwrap();
        fs::remove_file(dir.path().join("versions/1.json")).unwrap();
        for id in versions {
            fs::write(dir.path().join(format!("versions/{id}.json")), &first).unwrap();
        }
        match build_json {
            Some("plan") => {
                let elsewhere = TempDir::new("plan");
                plan().write(elsewhere.path()).unwrap();
                fs::copy(elsewhere.path().join(BUILD), dir.path().join(BUILD))
                    .map(drop)
                    .unwrap();
            }
            Some(text) => fs::write(dir.path().join(BUILD), text).unwrap(),
            None => {}
        }
        let say = |downloads| match unfinished(dir.path(), downloads) {
            Err(Error::OtherFormat { .. }) => "newer",
            Err(error) => panic!("{error}"),
            Ok(None) => "none",
            Ok(Some(Unfinished::Downloading(Some(found)))) => {
                assert_eq!(found, plan());
                "its plan"
            }
            Ok(Some(Unfinished::Downloading(None))) => "a build",
            Ok(Some(Unfinished::Written(doc))) => {
                assert_eq!(doc.id, 1);
                "version 1"
            }
        };
        [say(true), say(false)]
    };
    let first = |build_json, versions: &[u64]| made(build_json, versions, "first_build", whole);
    assert_eq!(first(Some("plan"), &[]), ["its plan"; 2]);
    assert_eq!(first(Some("plan"), &[1]), ["version 1"; 2]);
    assert_eq!(first(None, &[1]), ["version 1"; 2]);
    assert_eq!(first(Some("no json"), &[]), ["a build", "none"]);
    assert_eq!(
        first(Some(r#"{"format": 0}"#), &[]),
        ["a build", "none"],
        "no format of WeQuant's"
    );
    assert_eq!(first(Some("no json"), &[1]), ["version 1"; 2]);
    assert_eq!(first(None, &[]), ["none"; 2], "data files whose versions are gone");
    for versions in [&[2][..], &[1, 2]] {
        assert_eq!(first(Some("plan"), versions), ["none"; 2], "{versions:?}");
    }
    assert_eq!(first(Some(NEWER), &[]), ["newer"; 2]);
    assert_eq!(first(Some(NEWER), &[1]), ["newer"; 2]);

    let gone: Damage = |file| fs::remove_file(file);
    let cut_off: Damage = |file| fs::write(file, b"half");
    for damage in [gone, cut_off] {
        let lacking = |build_json| made(build_json, &[1], "first_build", damage);
        assert_eq!(lacking(Some("plan")), ["its plan"; 2]);
        assert_eq!(lacking(Some("no json")), ["a build", "none"]);
        assert_eq!(lacking(None), ["none"; 2]);
    }
    assert_eq!(made(Some("plan"), &[1], "daily_update", whole), ["none"; 2]);
}

#[test]
fn downloads_alone_are_a_first_build_s() {
    let dir = TempDir::new("downloads");
    assert_eq!(unfinished(dir.path(), false).unwrap(), None);
    assert_eq!(
        unfinished(dir.path(), true).unwrap(),
        Some(Unfinished::Downloading(None))
    );
}

/// A file of the version is as long as it was but holds something else: nothing says so before its hash is taken.
#[test]
fn a_first_version_with_a_damaged_file_is_built_again() {
    let (dir, sample) = (TempDir::new("damaged-first"), Sample::new(17));
    plan().write(dir.path()).unwrap();
    build(dir.path(), &sample, Stop::AfterVersion).unwrap_err();
    let whole = files_of(dir.path());
    let doc = read_version(dir.path(), 1).unwrap();
    let damaged = dir.path().join(&doc.files["axis/calendar"].path);
    let mut bytes = fs::read(&damaged).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&damaged, &bytes).unwrap();
    let before = files_of(dir.path());

    assert!(matches!(finish_first(dir.path(), || true), Err(Error::Stopped)));
    assert!(!finish_first(dir.path(), || false).unwrap());
    assert_eq!(files_of(dir.path()), before);

    plan().write(dir.path()).unwrap();
    assert_eq!(state(dir.path()), "downloading");
    assert_eq!(build(dir.path(), &sample, Stop::Never).unwrap(), 1);
    assert_eq!(
        fs::read(&damaged).unwrap(),
        whole[Path::new(&doc.files["axis/calendar"].path)]
    );
    clean(&validate(dir.path()));
}
