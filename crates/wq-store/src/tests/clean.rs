//! What a clean-up removes, what it never does, and what stops it before the first file goes.

use super::*;
use crate::clean::{gc, id_of, is_data_file, is_temporary};
use crate::{WriteLock, record_check};

/// Every file below root with its bytes, a link left out, and the reader and write locks: they come and go with every
/// reader.
pub(super) fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let found = crate::clean::files_under(root).unwrap();
    let named = found.iter().map(|path| (crate::clean::relative(root, path), path));
    named
        .filter(|(rel, path)| rel != ".lock" && !rel.starts_with("readers/") && !path.is_symlink())
        .map(|(rel, path)| (rel, fs::read(path).unwrap()))
        .collect()
}

pub(super) fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

pub(super) fn copy(from: &Path, name: &str) -> TempDir {
    let to = TempDir::new(name);
    for path in crate::clean::files_under(from).unwrap() {
        put(
            to.path(),
            &crate::clean::relative(from, &path),
            &fs::read(&path).unwrap(),
        );
    }
    to
}

/// Versions 2 and 3 kept, and one of everything a clean-up removes: version 1 with its data files and check record,
/// left behind by a reader that has let go; a data file of an interrupted commit; half-written files of wq-store and
/// of the exporter; the reader file of a version long gone.
pub(super) fn littered(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let mut sample = Sample::new(31);
    sample.commit(dir.path(), "first_build");
    record_check(dir.path(), 1, Options::default()).unwrap();
    let reader = Store::open(dir.path()).unwrap();
    for id in 2..=3 {
        sample.i32("open").set(0, 0, 9_000 + id);
        sample.commit(dir.path(), "daily_update");
    }
    drop(reader);
    put(
        dir.path(),
        &format!("grid/open/2024.{}.bin", sha256_hex(b"lost")),
        b"lost",
    );
    put(dir.path(), "tmp/123-0-456.tmp", b"half a file");
    put(dir.path(), "tmp/123-py-00ff00ff00ff.tmp", b"half a file");
    put(dir.path(), "readers/0.lock", b"");
    dir
}

/// Files no WeQuant writes, in the folders a clean-up looks through and beside them.
pub(super) fn foreign() -> Vec<String> {
    let digest = sha256_hex(b"a copy");
    let fixed = [
        "axis/note.txt",
        "grid/open/2024.bin",
        "grid/2024.png",
        "issues/issues.jsonl",
        "meta/说明.txt",
        "versions/copy of 1.json",
        "versions/01.json",
        "versions/old/1.json",
        "checks/1.txt",
        "checks/01.json",
        "readers/mine.txt",
        "tmp/mine.tmp",
        "tmp/old/1-2-3.tmp",
        "raw/baostock/reply",
        "overrides/delisting.toml",
        "settings.json",
        "runs/00000000000000aa/run.json",
        "mine.txt",
    ];
    let copies = [
        format!("grid/backup/open/2024.{digest}.bin"),
        format!("grid/open/{digest}.bin"),
        format!("meta/{digest}.jsonl"),
        format!("strategies/s1/2024.{digest}.bin"),
    ];
    fixed.map(String::from).into_iter().chain(copies).collect()
}

#[test]
fn only_a_name_wequant_gives_is_cleaned_up() {
    let digest = "0123456789abcdef".repeat(4);
    for rel in [
        "axis/codes.#.bin",
        "grid/open/2024.#.bin",
        "meta/securities.#.json",
        "meta/factors.#.bin",
        "issues/#.jsonl",
    ] {
        assert!(is_data_file(&rel.replace('#', &digest)), "{rel}");
        for wrong in [
            &digest[1..],
            &digest.to_uppercase(),
            &format!("{digest}0"),
            &digest.replace('f', "g"),
        ] {
            assert!(!is_data_file(&rel.replace('#', wrong)), "{rel} with {wrong}");
        }
    }
    for rel in [
        "axis/#.bin",
        "axis/.#.bin",
        "axis/codes.#.json",
        "axis/a/codes.#.bin",
        "meta/x.#.jsonl",
        "issues/x.#.jsonl",
        "issues/#.bin",
        "grid/2024.#.bin",
        "grid/open/2024.#",
        "raw/codes.#.bin",
        "#.jsonl",
    ] {
        assert!(!is_data_file(&rel.replace('#', &digest)), "{rel}");
    }
    for name in ["1-2-3.tmp", "4711-py-00ff.tmp"] {
        assert!(is_temporary(name), "{name}");
    }
    for name in [
        "1-2-3",
        "1-2.tmp",
        "1-2-3-4.tmp",
        "a-2-3.tmp",
        "1-b-3.tmp",
        "1-2-c.tmp",
        "--.tmp",
        "1-py-.tmp",
        "1-py-xy.tmp",
        "a-py-00.tmp",
        ".tmp",
    ] {
        assert!(!is_temporary(name), "{name}");
    }
    assert_eq!(id_of("12.json", ".json"), Some(12));
    for name in [
        "012.json",
        "+12.json",
        "-12.json",
        "12.JSON",
        "12",
        ".json",
        "12.json.json",
        "99999999999999999999.json",
    ] {
        assert_eq!(id_of(name, ".json"), None, "{name}");
    }
}

/// Current, previous, candidate and reliable version, a version being read, and every file that is not WeQuant's.
#[test]
fn a_clean_up_never_touches_what_is_kept_read_or_not_its_own() {
    let dir = littered("never");
    act(dir.path(), Action::MarkReliable, 2, NOW).unwrap();
    let mut sample = Sample::new(33);
    for id in 4..=6 {
        sample.i32("open").set(0, 0, 9_100 + id);
        sample.commit(dir.path(), "daily_update");
        if id == 4 {
            record_check(dir.path(), 4, Options::default()).unwrap();
            crate::advance(dir.path(), NOW).unwrap();
        }
    }
    let reader = Store::open(dir.path()).unwrap();
    for id in 7..=8 {
        sample.i32("open").set(0, 0, 9_100 + id);
        sample.commit(dir.path(), "daily_update");
    }
    let manifest = read_manifest(dir.path()).unwrap().unwrap();
    let roles = (
        manifest.current,
        manifest.previous,
        manifest.candidate(),
        manifest.reliable(),
    );
    assert_eq!(roles, (8, Some(7), Some(4), Some(2)));
    gc(dir.path()).unwrap();
    let mut expected = files(dir.path());
    for rel in foreign() {
        put(dir.path(), &rel, b"mine");
        expected.insert(rel, b"mine".to_vec());
    }
    expected.retain(|rel, _| !rel.starts_with("readers/"));

    let collected = gc(dir.path()).unwrap();

    assert_eq!(
        (collected.held, collected.versions, collected.files),
        (vec![6], vec![], vec![])
    );
    assert_eq!(files(dir.path()), expected);
    assert_eq!(fs::read(dir.path().join("readers/mine.txt")).unwrap(), b"mine");
    drop(reader);
    let report = validate(dir.path());
    assert!(report.ok(), "{report}");
    let said = report
        .problems
        .iter()
        .filter(|p| p.message.contains("not a file WeQuant writes"));
    let looked_at = ["axis/", "grid/", "meta/", "issues/", "tmp/", "checks/"];
    let mut foreign = foreign();
    foreign.retain(|rel| looked_at.iter().any(|folder| rel.starts_with(folder)));
    foreign.sort();
    let mut said: Vec<_> = said.map(|p| p.path.clone()).collect();
    said.sort();
    assert_eq!(said, foreign);
}

/// After any number of files the power goes: what is kept reads, and the next clean-up ends where one that was not
/// interrupted does.
#[test]
fn a_clean_up_cut_short_harms_nothing_and_the_next_one_finishes_it() {
    let start = littered("cut");
    let whole = copy(start.path(), "cut-whole");
    let collected = gc(whole.path()).unwrap();
    assert_eq!((collected.versions, collected.held), (vec![1], vec![]));
    let expected = files(whole.path());
    clean(&validate(whole.path()));
    let locks = |root: &Path| [0, 1].map(|id| root.join(format!("readers/{id}.lock")).exists() as usize);
    assert_eq!((locks(start.path()), locks(whole.path())), ([1, 1], [0, 0]));

    let steps = files(start.path()).len() - expected.len() + 2; // and the reader files 0 and 1
    for done in 0..=steps {
        let dir = copy(start.path(), "cut-at");
        LIVES.set(Some(done));
        gc(dir.path()).unwrap();
        LIVES.set(None);
        let left = files(dir.path()).len() + locks(dir.path()).iter().sum::<usize>();
        assert_eq!(left, expected.len() + steps - done, "after {done} files");
        for id in 2..=3 {
            let report = crate::validate_version(dir.path(), id, Options::default());
            assert!(report.ok(), "after {done} files: {report}");
        }
        assert_eq!(Store::open(dir.path()).unwrap().id(), 3);
        gc(dir.path()).unwrap();
        assert_eq!(files(dir.path()), expected, "after {done} files");
        assert_eq!(locks(dir.path()), [0, 0], "after {done} files");
    }
}

/// Everything that changes a data directory, each refused with the same error.
fn refuses(root: &Path, expected: fn(&Error) -> bool) {
    let results = [
        ("gc", gc(root).map(drop)),
        ("begin", Writer::begin(root).map(drop)),
        ("use", act(root, Action::Use, 2, NOW).map(drop)),
        ("mark bad", act(root, Action::MarkBad, 2, NOW).map(drop)),
        ("advance", crate::advance(root, NOW).map(drop)),
        ("record_check", record_check(root, 3, Options::default()).map(drop)),
    ];
    for (name, result) in results {
        let error = result.expect_err(name);
        assert!(expected(&error), "{name}: {error}");
    }
}

#[cfg(unix)]
pub(super) fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).unwrap();
}

/// A junction, which needs no rights a user lacks. mklink takes a / within a path for an option.
#[cfg(windows)]
pub(super) fn link(target: &Path, at: &Path) {
    let native = |path: &Path| path.to_str().expect("a Unicode path").replace('/', "\\");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([native(at), native(target)])
        .output();
    assert!(made.unwrap().status.success(), "{}", at.display());
}

/// Behind a link lie files that may be another program's, or another data directory's.
#[test]
fn a_data_directory_with_a_linked_folder_is_read_but_never_written_or_cleaned_up() {
    for name in ["axis", "grid", "meta", "issues", "versions", "checks", "readers", "tmp"] {
        let (dir, outside) = (littered("linked"), TempDir::new("linked-outside"));
        let target = outside.path().join(name);
        fs::create_dir_all(dir.path().join(name)).unwrap();
        fs::rename(dir.path().join(name), &target).unwrap();
        put(&target, "sub/photo.jpg", b"mine");
        link(&target, &dir.path().join(name));
        let before = (files(dir.path()), files(outside.path()));

        refuses(dir.path(), |error| matches!(error, Error::Linked { .. }));

        assert_eq!((files(dir.path()), files(outside.path())), before, "{name}");
        assert_eq!(Store::open(dir.path()).unwrap().id(), 3, "{name}");
        drop(WriteLock::acquire(dir.path(), std::time::Duration::ZERO).unwrap()); // to leave it for another folder
    }
}

#[cfg(unix)]
#[test]
fn a_linked_manifest_refuses_too_and_one_to_nowhere_is_no_empty_folder() {
    for there in [true, false] {
        let (dir, outside) = (littered("linked-manifest"), TempDir::new("linked-manifest-outside"));
        let (manifest, target) = (dir.path().join("manifest.json"), outside.path().join("manifest.json"));
        fs::rename(&manifest, &target).unwrap();
        link(&target, &manifest);
        if !there {
            fs::remove_file(&target).unwrap();
        }
        let before = crate::clean::files_under(dir.path()).unwrap().len();
        assert!(matches!(gc(dir.path()), Err(Error::Linked { .. })));
        assert!(matches!(Writer::begin(dir.path()), Err(Error::Linked { .. })));
        assert_eq!(crate::clean::files_under(dir.path()).unwrap().len(), before.max(1));
    }
}

#[test]
fn a_data_directory_that_is_itself_reached_by_a_link_is_cleaned_up() {
    let (dir, at) = (littered("root"), TempDir::new("root-link"));
    let root = at.path().join("data");
    link(dir.path(), &root);
    assert_eq!(gc(&root).unwrap().versions, [1]);
    clean(&validate(&root));
}

/// A link further down is no way out either: it stays, and so does what it points to.
#[test]
fn a_link_inside_a_data_folder_is_not_followed() {
    let (dir, outside) = (littered("inner"), TempDir::new("inner-outside"));
    let name = format!("2024.{}.bin", sha256_hex(b"theirs"));
    put(outside.path(), &name, b"theirs");
    link(outside.path(), &dir.path().join("grid/linked"));
    gc(dir.path()).unwrap();
    assert_eq!(fs::read(dir.path().join("grid/linked").join(&name)).unwrap(), b"theirs");
}

#[test]
fn without_a_manifest_the_versions_stay_and_nothing_is_written() {
    let dir = littered("no-manifest");
    fs::remove_file(dir.path().join("manifest.json")).unwrap();
    let before = files(dir.path());
    refuses(dir.path(), |error| matches!(error, Error::NoManifest { .. }));
    assert!(matches!(Store::open(dir.path()), Err(Error::NoManifest { .. })));
    assert!(matches!(
        Store::open_version(dir.path(), 3),
        Err(Error::NoManifest { .. })
    ));
    assert_eq!(files(dir.path()), before);
}

/// Before the first version there is no manifest either. Data files without a version may be all that is left of the
/// user's: no clean-up and no writer deletes any, until a first version says which ones it needs.
#[test]
fn before_the_first_version_no_data_file_goes() {
    let dir = TempDir::new("first-cut");
    assert!(matches!(Store::open(dir.path()), Err(Error::NoVersion { .. })));
    let sample = Sample::new(35);
    let mut writer = Writer::begin(dir.path()).unwrap();
    sample.put(&mut writer);
    assert!(matches!(crate::removable(dir.path()), Err(Error::Locked { .. })));
    assert!(writer.commit_until(meta("first_build"), Stop::AfterFiles).is_err());
    let left = files(dir.path());
    assert!(!left.is_empty());
    assert!(matches!(crate::removable(dir.path()), Err(Error::NoRecords { .. })));
    assert!(matches!(gc(dir.path()), Err(Error::NoRecords { .. })));
    assert_eq!(crate::usage(dir.path()).unwrap(), crate::Usage::default());
    assert_eq!(files(dir.path()), left);
    put(dir.path(), "tmp/123-0-0.tmp", b"half a file");
    drop(Writer::begin(dir.path()).unwrap());
    assert_eq!(files(dir.path()), left);
    let other = Sample::new(36);
    assert_eq!(other.commit(dir.path(), "first_build"), 1);
    clean(&validate(dir.path()));
    assert_reads(dir.path(), &other);
}

/// Its data files cannot be told from those no version needs.
#[test]
fn a_version_that_stays_but_does_not_read_stops_the_clean_up() {
    for (id, read) in [(3, false), (2, false), (1, true)] {
        let dir = littered("unreadable");
        let reader = read.then(|| crate::lock::read_lock(dir.path(), id).unwrap());
        put(dir.path(), &format!("versions/{id}.json"), b"{");
        put(dir.path(), "readers/0.lock", b"");
        let before = files(dir.path());
        assert!(matches!(gc(dir.path()), Err(Error::Format { .. })), "version {id}");
        assert_eq!(files(dir.path()), before, "version {id}");
        drop(reader);
    }
}

/// One damaged old version does not stop the updates: only the clean-up waits, until that version goes.
#[test]
fn a_commit_goes_on_past_an_old_version_that_does_not_read_and_deletes_nothing_for_it() {
    let other_format = br#"{"format": 1, "id": 1}"#;
    for (case, record) in [("cut", &b"{"[..]), ("other format", other_format), ("empty", b"")] {
        for role in ["reliable", "held"] {
            let dir = littered("commit-past");
            let root = dir.path();
            let (id, reader) = match role {
                "reliable" => {
                    act(root, Action::MarkReliable, 2, NOW).unwrap(); // its clean-up takes the litter
                    put(root, "tmp/123-0-456.tmp", b"half a file");
                    (2, None)
                }
                _ => (1, Some(crate::lock::read_lock(root, 1).unwrap())),
            };
            put(root, &format!("versions/{id}.json"), record);
            let before = files(root);
            drop(Writer::begin(root).unwrap());
            assert_eq!(files(root), before, "{case}, {role}: begin");

            assert_eq!(Sample::new(31).commit(root, "daily_update"), 4, "{case}, {role}");

            let after = files(root);
            let lost: Vec<_> = before.keys().filter(|rel| !after.contains_key(*rel)).collect();
            assert!(lost.is_empty(), "{case}, {role}: {lost:?}");
            assert_eq!(Store::open(root).unwrap().id(), 4, "{case}, {role}");

            match role {
                "reliable" => drop(act(root, Action::ClearReliable, 2, NOW).unwrap()),
                _ => {
                    drop(reader);
                    gc(root).unwrap();
                }
            }
            clean(&validate(root));
            assert_eq!(crate::clean::version_ids(root).unwrap(), [3, 4], "{case}, {role}");
        }
    }
}

/// The commit takes its role, so the clean-up that ends it does what it always does.
#[test]
fn a_previous_version_that_does_not_read_goes_with_the_next_commit() {
    let dir = littered("commit-past-previous");
    put(dir.path(), "versions/2.json", b"{");
    assert_eq!(Sample::new(31).commit(dir.path(), "daily_update"), 4);
    assert_eq!(crate::clean::version_ids(dir.path()).unwrap(), [3, 4]);
    clean(&validate(dir.path()));
}

/// As Windows refuses while another program has the version file open.
#[cfg(unix)]
#[test]
fn a_version_file_that_cannot_be_deleted_keeps_its_data_and_its_reader_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = littered("busy");
    let its_own = read_version(dir.path(), 1).unwrap().grid["open"].blocks[0].path.clone();
    let mode = |bits| fs::set_permissions(dir.path().join("versions"), fs::Permissions::from_mode(bits)).unwrap();
    mode(0o500);
    let collected = gc(dir.path()).unwrap();
    mode(0o700);
    assert_eq!(
        (collected.versions, collected.busy),
        (vec![], vec!["versions/1.json".to_string()])
    );
    assert!(!collected.files.contains(&its_own) && !collected.files.is_empty());
    let reader = |id: u64| crate::lock::reader_path(dir.path(), id).exists();
    assert_eq!((reader(0), reader(1)), (false, true));
    for file in read_version(dir.path(), 1).unwrap().all_files() {
        assert!(dir.path().join(file.0).exists(), "{}", file.0);
    }
    assert_eq!(gc(dir.path()).unwrap().versions, [1]);
    assert!(!reader(1));
    clean(&validate(dir.path()));
}

/// Neither kept nor read, it is no reason to keep anything.
#[test]
fn a_dropped_version_that_does_not_read_goes() {
    let dir = littered("unreadable-dropped");
    put(dir.path(), "versions/1.json", b"{");
    assert_eq!(gc(dir.path()).unwrap().versions, [1]);
    clean(&validate(dir.path()));
}
