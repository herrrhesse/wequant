//! What a data directory's files take, and that the files usage calls free are the ones the next clean-up removes.

use super::clean::{copy, foreign, link, littered, put};
use super::*;
use crate::WriteLock;
use crate::clean::{gc, removable, usage};

/// Every file below root with its bytes, the locks too.
fn everything(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let found = crate::clean::files_under(root).unwrap();
    let named = found.iter().map(|path| (crate::clean::relative(root, path), path));
    named.map(|(rel, path)| (rel, fs::read(path).unwrap())).collect()
}

/// root's usage; its free files are, with their bytes, what a clean-up of a copy removes, and asking changes nothing.
fn checked(root: &Path) -> crate::Usage {
    let before = everything(root);
    let found = usage(root).unwrap();
    let listed: Vec<String> = found.free.iter().map(|(rel, _)| rel.clone()).collect();
    assert_eq!(removable(root).unwrap(), listed);
    assert_eq!(everything(root), before, "asking wrote something");

    let cleaned = copy(root, "usage-cleaned");
    let collected = gc(cleaned.path()).unwrap();
    let after = everything(cleaned.path());
    let gone = before
        .iter()
        .filter(|(rel, _)| *rel != ".lock" && !after.contains_key(*rel));
    let gone: BTreeMap<String, u64> = gone.map(|(rel, bytes)| (rel.clone(), bytes.len() as u64)).collect();
    assert_eq!(found.free.iter().cloned().collect::<BTreeMap<_, _>>(), gone);
    assert_eq!((found.free.len(), collected.count()), (gone.len(), gone.len()));
    found
}

fn bytes_of(root: &Path, id: u64) -> BTreeMap<String, u64> {
    let doc = read_version(root, id).unwrap();
    let size = |rel: &str| fs::metadata(root.join(rel)).unwrap().len();
    doc.all_files()
        .iter()
        .map(|file| (file.0.to_string(), size(file.0)))
        .collect()
}

#[test]
fn what_is_free_is_what_the_next_clean_up_removes_file_for_file() {
    let dir = littered("usage");
    for rel in foreign() {
        put(dir.path(), &rel, b"mine");
    }
    let found = checked(dir.path());
    let (newest, older) = (bytes_of(dir.path(), 3), bytes_of(dir.path(), 2));
    let only_older = older.iter().filter(|(rel, _)| !newest.contains_key(*rel));
    assert_eq!(found.current, newest.values().sum::<u64>());
    assert_eq!(found.others, only_older.map(|(_, bytes)| bytes).sum::<u64>());
    assert!(found.others > 0 && found.others < found.current);
    let named: Vec<&str> = found.free.iter().map(|(rel, _)| rel.as_str()).collect();
    for rel in [
        "versions/1.json",
        "checks/1.json",
        "tmp/123-0-456.tmp",
        "readers/0.lock",
        "readers/1.lock",
    ] {
        assert!(named.contains(&rel), "{rel}: {named:?}");
    }

    gc(dir.path()).unwrap();
    let cleaned = usage(dir.path()).unwrap();
    assert_eq!((cleaned.current, cleaned.others), (found.current, found.others));
    assert_eq!(cleaned.free, []);
}

/// Looking makes no reader file for a version that never had a reader, nor the folder, and lists none.
#[test]
fn looking_makes_no_reader_file() {
    let dir = littered("usage-unread");
    fs::remove_dir_all(dir.path().join("readers")).unwrap();
    let found = checked(dir.path());
    assert!(found.free.iter().any(|(rel, _)| rel == "versions/1.json"));
    assert!(found.free.iter().all(|(rel, _)| !rel.starts_with("readers/")));
    assert!(!dir.path().join("readers").exists());
}

/// A version file listed and gone when it is read: the clean-up of a commit in between. Any other error is one.
#[test]
fn what_a_commit_removed_in_between_is_looked_for_again() {
    use std::io::ErrorKind;
    let after = |failures: usize, kind: ErrorKind| {
        let asked = std::cell::Cell::new(0);
        let found = crate::clean::looked_again(|| {
            asked.set(asked.get() + 1);
            match asked.get() > failures {
                true => Ok(()),
                false => Err(Error::Io {
                    path: "versions/1.json".into(),
                    source: kind.into(),
                }),
            }
        });
        (found.is_ok(), asked.get())
    };
    assert_eq!(after(3, ErrorKind::NotFound), (true, 4));
    assert!(!after(100, ErrorKind::NotFound).0, "it gives up in the end");
    assert_eq!(after(1, ErrorKind::PermissionDenied), (false, 1));
}

/// The clean-up of a commit or of a change of roles goes on where an old version that stays lacks a data file, or no
/// update would get through; it removes what it always does, and nothing of that version. One asked for removes nothing.
#[test]
fn a_commit_cleans_up_around_an_old_version_that_lacks_a_file_and_keeps_the_rest_of_it() {
    let dir = TempDir::new("usage-damaged-old");
    let root = dir.path();
    let mut sample = Sample::new(31);
    let mut commit = |id: i32| {
        sample.i32("open").set(0, 0, 9_000 + id);
        sample.commit(root, "daily_update");
    };
    commit(1);
    crate::set_reliable(root, 1, NOW).unwrap();
    commit(2);
    commit(3);
    let only_first = |rel: &&String| !bytes_of(root, 2).contains_key(*rel) && !bytes_of(root, 3).contains_key(*rel);
    let lost = bytes_of(root, 1).keys().find(only_first).unwrap().clone();
    fs::remove_file(root.join(&lost)).unwrap();
    let litter = [
        "tmp/123-0-456.tmp".to_string(),
        format!("grid/open/2024.{}.bin", sha256_hex(b"lost")),
    ];
    let of_first = || {
        let doc = read_version(root, 1).unwrap();
        let mut files: Vec<String> = doc.all_files().iter().map(|file| file.0.to_string()).collect();
        files.push("versions/1.json".into());
        let all = everything(root);
        files.retain(|rel| *rel != lost);
        files
            .into_iter()
            .map(|rel| (all[&rel].clone(), rel))
            .collect::<Vec<_>>()
    };
    let before = of_first();
    let gone = |change: &str| {
        for rel in &litter {
            assert!(!root.join(rel).exists(), "{change}: {rel}");
        }
        assert_eq!(of_first(), before, "{change}");
    };
    let throw = || litter.iter().for_each(|rel| put(root, rel, b"lost"));

    throw();
    let all = everything(root);
    let refused = [gc(root).map(drop), removable(root).map(drop)];
    for error in refused.map(Result::unwrap_err) {
        assert_eq!(error.path(), Some(root.join(&lost).as_path()), "{error}");
    }
    assert_eq!(everything(root), all);

    commit(4);
    gone("commit");
    assert!(!root.join("versions/2.json").exists(), "version 2 has no role any more");
    throw();
    crate::rollback(root, crate::RollbackTo::Previous, NOW).unwrap();
    gone("rollback");
}

/// It leaves with its reader, and until then its files are neither free nor forgotten.
#[test]
fn a_version_no_longer_kept_counts_with_the_others_while_it_is_read() {
    let dir = littered("usage-held");
    let unread = usage(dir.path()).unwrap();
    let reader = crate::lock::read_lock(dir.path(), 1).unwrap().unwrap();
    let read = usage(dir.path()).unwrap();
    let kept: BTreeMap<_, _> = bytes_of(dir.path(), 2)
        .into_iter()
        .chain(bytes_of(dir.path(), 3))
        .collect();
    let its_own: u64 = bytes_of(dir.path(), 1)
        .iter()
        .filter(|(rel, _)| !kept.contains_key(*rel))
        .map(|(_, b)| b)
        .sum();
    assert!(its_own > 0);
    assert_eq!((read.current, read.others), (unread.current, unread.others + its_own));
    assert!(read.free.iter().all(|(rel, _)| !rel.contains("/1.")), "{:?}", read.free);
    assert_eq!(gc(dir.path()).unwrap().held, [1]);
    drop(reader);
    assert_eq!(gc(dir.path()).unwrap().versions, [1]);
}

/// An update may take minutes; the page asks meanwhile.
#[test]
fn usage_answers_while_a_writer_holds_the_lock_and_takes_none_itself() {
    let dir = littered("usage-locked");
    let expected = usage(dir.path()).unwrap();
    let lock = WriteLock::acquire(dir.path(), std::time::Duration::ZERO).unwrap();
    assert_eq!(usage(dir.path()).unwrap(), expected);
    assert!(matches!(gc(dir.path()), Err(Error::Locked { .. })));
    drop(lock);
}

#[test]
fn a_folder_without_data_takes_nothing_and_stays_as_it_is() {
    let dir = TempDir::new("usage-empty");
    assert_eq!(usage(dir.path()).unwrap(), crate::Usage::default());
    assert_eq!(usage(dir.path().join("missing")).unwrap(), crate::Usage::default());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// A clean-up removes nothing there, so nothing is free; what the data takes is still told.
#[test]
fn behind_a_link_the_data_is_counted_and_nothing_is_free() {
    for name in ["grid", "versions", "tmp"] {
        let (dir, outside) = (littered("usage-linked"), TempDir::new("usage-outside"));
        let whole = usage(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join(name)).unwrap();
        fs::rename(dir.path().join(name), outside.path().join(name)).unwrap();
        link(&outside.path().join(name), &dir.path().join(name));
        let found = usage(dir.path()).unwrap();
        assert_eq!((found.current, found.others), (whole.current, whole.others), "{name}");
        assert_eq!(found.free, [], "{name}");
        assert!(matches!(removable(dir.path()), Err(Error::Linked { .. })), "{name}");
    }
}

#[test]
fn what_stops_a_clean_up_for_its_list_stops_the_count() {
    let dir = littered("usage-no-manifest");
    fs::remove_file(dir.path().join("manifest.json")).unwrap();
    assert!(matches!(usage(dir.path()), Err(Error::NoManifest { .. })));
    assert!(matches!(removable(dir.path()), Err(Error::NoManifest { .. })));
    for id in [2, 3] {
        let dir = littered("usage-unread");
        put(dir.path(), &format!("versions/{id}.json"), b"{");
        assert!(matches!(usage(dir.path()), Err(Error::Format { .. })), "{id}");
        assert!(matches!(removable(dir.path()), Err(Error::Format { .. })), "{id}");
    }
    let dir = littered("usage-gone");
    fs::remove_file(dir.path().join("versions/2.json")).unwrap();
    assert!(matches!(usage(dir.path()), Err(Error::Io { .. })));
}

/// A file deleted by hand takes nothing; the check of the data says that it is missing.
#[test]
fn a_missing_data_file_takes_no_bytes() {
    let dir = littered("usage-missing");
    let whole = usage(dir.path()).unwrap();
    let (rel, bytes) = bytes_of(dir.path(), 3)
        .into_iter()
        .find(|(rel, _)| rel.starts_with("axis/"))
        .unwrap();
    fs::remove_file(dir.path().join(rel)).unwrap();
    assert_eq!(usage(dir.path()).unwrap().current, whole.current - bytes);
}
