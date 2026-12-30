//! The run archive: what a listing makes of each file, what goes when it is too large, and that nothing else does.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use wq_core::canonical::digest;
use wq_service::Context;
use wq_service::json::{JsonValue, form_of};
use wq_service::runs::{Archive, Listed, NotRead, NotSaved, Seen, Summary};
use wq_store::record_bytes;

mod common;

use common::{call, folder};

type Parts = Vec<(&'static str, Vec<u8>)>;
/// Files by name, each with why it does not read.
type Others = Vec<(String, &'static str)>;

fn text(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// The run number n, made on the day so many days after 2026-01-01: its id and its parts, bytes long together.
fn run(n: u32, day: u32, bytes: usize) -> (String, Parts) {
    run_of(json!({"n": n}), day, bytes)
}

/// A run of a strategy, which only has to be an object.
fn run_of(strategy: Value, day: u32, bytes: usize) -> (String, Parts) {
    let inputs = json!({
        "engine": "rebalance", "description": {"strategy": strategy}, "versions": {}, "data_key": "",
    });
    let id = digest(&form_of(&JsonValue::from(inputs.clone())));
    let about = json!({
        "id": id, "inputs": inputs, "anchor": "2024-01-02", "start": "2024-01-02", "end": "2024-12-31",
        "next_open": {"date": "2025-01-02", "estimated": true}, "fees": [],
        "detail": {"rows": 0, "sha256": ""},
    });
    let made = json!({
        "from": "app", "code_version": "1", "created_at": format!("2026-01-{:02}T00:00:00+00:00", day + 1),
        "os": "linux", "arch": "x86_64", "store_version": 1, "store_version_name": null, "warnings": [],
    });
    let metrics = [br#"{"metrics":{}}"#, " ".repeat(bytes).as_bytes()].concat();
    (
        id,
        vec![
            ("run.json", text(&about)),
            ("made.json", text(&made)),
            ("metrics.json", metrics),
        ],
    )
}

fn path_of(home: &Path, id: &str) -> PathBuf {
    home.join("runs").join(format!("{id}.wqrun"))
}

/// The ids that read, and the names that do not with their kind.
fn listed(archive: &Archive) -> (Vec<String>, Others) {
    let (runs, others) = told(&archive.listed().unwrap());
    (runs.into_iter().map(|(id, _)| id).collect(), others)
}

/// The runs that read, each with the time it was made, and the files that do not with their kind.
fn told(found: &Listed) -> (Vec<(String, String)>, Others) {
    let kind = |why: &NotRead| match why {
        NotRead::Unknown(_) => "unknown",
        NotRead::Damaged(..) => "damaged",
        NotRead::Newer(..) => "newer",
        NotRead::Misnamed(_) => "misnamed",
        NotRead::Closed(_) => "closed",
    };
    let runs = found
        .runs
        .iter()
        .map(|run| (run.about.id.clone(), run.made.created_at.clone()));
    let others = found.unreadable.iter().map(|file| (file.file.clone(), kind(&file.why)));
    (runs.collect(), others.collect())
}

#[test]
fn runs_are_listed_oldest_first_and_each_other_file_with_why_it_does_not_read() {
    let home = folder("runs-listed");
    let archive = Archive::new(&home);
    assert_eq!(listed(&archive), (vec![], vec![]), "no folder");
    let mut runs: Vec<(String, Parts)> = [(1, 20), (2, 5), (3, 20)].map(|(n, day)| run(n, day, 9)).into();
    for (id, parts) in &runs {
        archive.save(id, &record_bytes(parts).unwrap()).unwrap();
    }
    runs.sort_by_key(|(id, _)| (*id != run(2, 5, 9).0, id.clone())); // two of one second: by id
    let ids = [0, 1, 2].map(|i| runs[i].0.clone());
    let file = |name: &str| home.join("runs").join(name);
    let whole = fs::read(path_of(&home, &ids[0])).unwrap();
    let mut newer = whole.clone();
    newer[8] = u8::MAX;
    let mut older = whole.clone();
    older[8] = 0; // no WeQuant wrote this format
    let with = |name: &str, bytes: &[u8]| {
        let (_, mut parts) = run(4, 1, 9);
        parts.retain(|(part, _)| *part != name);
        parts.push(("other", bytes.to_vec()));
        record_bytes(&parts).unwrap()
    };
    let told = |n: u32, words: &str, others: &str| {
        let (id, mut parts) = run(n, 1, 9);
        let about = String::from_utf8(parts[0].1.clone()).unwrap();
        assert!(about.contains(words));
        parts[0].1 = about.replace(words, others).into();
        (format!("{id}.wqrun"), record_bytes(&parts).unwrap())
    };
    let (lying, its_bytes) = told(5, "\"n\":5", "\"n\":6");
    let (of_nothing, no_inputs) = told(7, "\"inputs\"", "\"input\"");
    for (name, bytes) in [
        ("0000000000000001.wqrun", &whole[..70]),
        ("0000000000000002.wqrun", &newer),
        ("0000000000000003.wqrun", &older),
        ("0000000000000004.wqrun", &whole), // another run's
        ("0000000000000005.wqrun", &with("made.json", b"")),
        (&lying, &its_bytes),
        (&of_nothing, &no_inputs),
        ("A copy.wqrun", &whole),
        ("notes.txt", b"the user's"),
        (".wequant-7.0.tmp", &whole[..70]),
    ] {
        fs::write(file(name), bytes).unwrap();
    }
    fs::create_dir(file("0123456789abcdef")).unwrap(); // Python's
    fs::create_dir(file("0000000000000006.wqrun")).unwrap();
    let mut others = vec![
        ("0000000000000001.wqrun".to_string(), "damaged"),
        ("0000000000000002.wqrun".to_string(), "newer"),
        ("0000000000000003.wqrun".to_string(), "damaged"),
        ("0000000000000004.wqrun".to_string(), "misnamed"),
        ("0000000000000005.wqrun".to_string(), "damaged"),
        (lying, "damaged"),
        (of_nothing, "damaged"),
        ("A copy.wqrun".to_string(), "misnamed"),
    ];
    others.sort();
    assert_eq!(listed(&archive), (ids.to_vec(), others));
    for (id, _) in &runs {
        assert_eq!(archive.open(id).unwrap().summary.about.id, *id);
    }
}

/// It may be whole, so it is not told as damaged, and its bytes are known all the same.
#[cfg(unix)]
#[test]
fn a_run_the_system_does_not_let_be_read_is_told_as_closed() {
    use std::os::unix::fs::PermissionsExt;
    let home = folder("runs-closed");
    let (archive, (id, parts)) = (Archive::new(&home), run(1, 0, 9));
    archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
    let path = path_of(&home, &id);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(listed(&archive), (vec![], vec![(format!("{id}.wqrun"), "closed")]));
    assert_eq!(archive.listed().unwrap().bytes(), fs::metadata(&path).unwrap().len());
    assert!(matches!(archive.open(&id), Err(NotRead::Closed(_))));
}

/// Neither its length nor its time tells that it reads by now.
#[cfg(unix)]
#[test]
fn a_run_the_system_lets_be_read_again_is_listed_at_once() {
    use std::os::unix::fs::PermissionsExt;
    let (home, seen) = (folder("runs-reopened"), Seen::new());
    let archive = Archive::new(&home);
    write_at(&home, 1, 5, 9, SystemTime::now() - HOUR);
    let list = || {
        let (runs, others) = told(&archive.listed_again(&seen, SystemTime::now()).unwrap());
        (runs.len(), others.iter().map(|(_, why)| *why).collect::<Vec<_>>())
    };
    let set_mode = |mode| fs::set_permissions(home.join("runs"), fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o444); // it tells the names, and nothing of the files
    let closed = list();
    set_mode(0o755); // before any check: the next run of this test empties the folder
    assert_eq!((closed, list()), ((0, vec!["closed"]), (1, vec![])));
}

/// An id is 16 lowercase hexadecimal digits: another name leads to no file, though there is one, in the folder or out
/// of it.
#[test]
fn what_is_no_run_is_unknown_and_nothing_is_deleted_for_it() {
    let home = folder("runs-unknown");
    let archive = Archive::new(&home);
    let (id, parts) = run(1, 0, 9);
    archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
    let others = ["0123456789ABCDEF", "0123456789abcde", "../of-the-user-s", ""];
    for name in others {
        fs::write(path_of(&home, name), "the user's").unwrap();
    }
    for name in others.into_iter().chain(["fedcba9876543210"]) {
        assert!(matches!(archive.open(name), Err(NotRead::Unknown(_))), "{name}");
        let deleted = archive.delete(name);
        assert!(matches!(deleted, Err(NotSaved::Refused(NotRead::Unknown(_)))), "{name}");
    }
    assert_eq!(listed(&archive).0, [id]);
    assert!(others.iter().all(|name| path_of(&home, name).exists()));
}

#[test]
fn a_damaged_run_can_be_deleted_and_saved_over() {
    let home = folder("runs-damaged");
    let (archive, (id, parts)) = (Archive::new(&home), run(1, 0, 9));
    for replaced in [false, true] {
        archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
        fs::write(path_of(&home, &id), "nothing").unwrap();
        match replaced {
            true => archive.save(&id, &record_bytes(&parts).unwrap()).unwrap(),
            false => assert_eq!(archive.delete(&id).unwrap(), 7),
        }
        assert_eq!(archive.open(&id).is_ok(), replaced);
        assert_eq!(listed(&archive).0.len(), usize::from(replaced));
    }
}

/// Another program may have saved it since it was looked for.
#[test]
fn a_run_made_elsewhere_is_added_only_where_none_of_it_is() {
    let home = folder("runs-added");
    let (archive, (id, parts)) = (Archive::new(&home), run(1, 0, 9));
    let whole = record_bytes(&parts).unwrap();
    archive.add(&id, &whole).unwrap();
    assert_eq!(archive.open(&id).unwrap().whole().unwrap(), whole);
    assert!(matches!(archive.add(&id, b"another"), Err(NotSaved::Failed(_))));
    assert_eq!(fs::read(path_of(&home, &id)).unwrap(), whole);
}

/// Three runs of 1,000 bytes and more, each a day older than the next, and a damaged file as large.
#[test]
fn the_oldest_runs_that_are_not_spared_go_until_the_rest_is_within_the_limit() {
    let home = folder("runs-over");
    let archive = Archive::new(&home);
    let runs = [1, 2, 3].map(|n| run(n, n, 1000));
    for (id, parts) in &runs {
        archive.save(id, &record_bytes(parts).unwrap()).unwrap();
    }
    let [first, second, third] = runs.map(|(id, _)| id);
    let each = fs::metadata(path_of(&home, &first)).unwrap().len();
    fs::write(home.join("runs/0000000000000000.wqrun"), vec![0; each as usize]).unwrap();
    let listed = archive.listed().unwrap();
    assert_eq!(listed.bytes(), 4 * each);
    let over = |limit: u64, spared: &[&String]| {
        let spared: HashSet<String> = spared.iter().map(|id| (*id).clone()).collect();
        assert_eq!(archive.over(limit, &spared).unwrap(), listed.over(limit, &spared));
        listed.over(limit, &spared)
    };
    let gone = |ids: &[&String]| ids.iter().map(|id| ((*id).clone(), each)).collect::<Vec<_>>();
    assert_eq!(over(4 * each, &[]), gone(&[]));
    assert_eq!(over(4 * each - 1, &[]), gone(&[&first]));
    assert_eq!(over(3 * each, &[&first]), gone(&[&second]));
    assert_eq!(over(2 * each - 1, &[]), gone(&[&first, &second, &third]));
    assert_eq!(
        over(0, &[&second]),
        gone(&[&first, &third]),
        "nor is the damaged one removed"
    );
}

/// The system lets a program open 1,024 files at once on many a Linux; an archive may have more runs.
#[cfg(target_os = "linux")]
#[test]
fn a_listing_leaves_no_run_open() {
    let home = folder("runs-open");
    let (archive, (id, parts)) = (Archive::new(&home), run(9, 0, 9)); // no other test's
    archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
    let open = || {
        let files = fs::read_dir("/proc/self/fd").unwrap();
        let paths = files.filter_map(|file| fs::read_link(file.unwrap().path()).ok());
        paths.filter(|path| path.ends_with(format!("{id}.wqrun"))).count()
    };
    let listed = archive.listed().unwrap();
    assert_eq!((listed.runs.len(), open()), (1, 0));
    let _run = archive.open(&id).unwrap();
    assert_eq!(open(), 1, "open files are seen");
}

/// By a write that was cut short. One that another program is just writing is there too.
#[test]
fn a_save_removes_the_temporary_files_that_are_a_day_old_and_nothing_else() {
    let home = folder("runs-sweep");
    let archive = Archive::new(&home);
    let runs = home.join("runs");
    fs::create_dir_all(&runs).unwrap();
    let old = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
    for (name, time) in [
        (".wequant-7.0.tmp", old),
        (".wequant-7.1.tmp", old + Duration::from_secs(2 * 60 * 60)),
        (".wequant-7.2.tmp", old + Duration::from_secs(50 * 60 * 60)), // by a clock that was set back since
        ("0123456789abcdef.wqrun", old),
        ("notes.tmp", old),
        (".wequant-notes", old),
    ] {
        let file = File::create(runs.join(name)).unwrap();
        file.set_modified(time).unwrap();
    }
    let (id, parts) = run(1, 0, 9);
    archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
    let mut names: Vec<String> = fs::read_dir(&runs)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut left = vec![
        ".wequant-7.1.tmp".to_string(),
        ".wequant-7.2.tmp".to_string(),
        "0123456789abcdef.wqrun".to_string(),
        format!("{id}.wqrun"),
        "notes.tmp".to_string(),
        ".wequant-notes".to_string(),
    ];
    left.sort();
    assert_eq!(names, left);
}

/// Another program's files may be there.
#[cfg(unix)]
#[test]
fn nothing_is_written_or_deleted_where_a_link_leads_out_of_the_data_root() {
    let (home, elsewhere) = (folder("runs-link"), folder("runs-elsewhere"));
    let (id, parts) = run(1, 0, 9);
    Archive::new(&elsewhere)
        .save(&id, &record_bytes(&parts).unwrap())
        .unwrap();
    fs::create_dir_all(&home).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("runs"), home.join("runs")).unwrap();
    let archive = Archive::new(&home);
    let (other, parts) = run(2, 0, 9);
    assert!(matches!(
        archive.save(&other, &record_bytes(&parts).unwrap()),
        Err(NotSaved::Outside(_))
    ));
    assert!(matches!(archive.delete(&id), Err(NotSaved::Outside(_))));
    assert_eq!(listed(&archive).0, [id], "it is read there");
}

/// A number in a strategy may have all the 17 digits a float needs, and a formula may nest hundreds of levels: its run
/// is not taken for a damaged one.
#[test]
fn a_run_reads_whatever_number_or_depth_its_strategy_has() {
    let archive = Archive::new(&folder("runs-exact"));
    let deep = (0..400).fold(json!("close"), |inner, _| json!(["ADD", inner, 1]));
    for strategy in [json!({"factor": 0.47674418604651164}), json!({"deep": deep})] {
        let (id, parts) = run_of(strategy, 1, 9);
        archive.save(&id, &record_bytes(&parts).unwrap()).unwrap();
        assert!(archive.open(&id).is_ok(), "{:?}", archive.open(&id).err());
    }
}

/// Write the record n, made on that day, as if at that time; its length depends on bytes only.
fn write_at(home: &Path, n: u32, day: u32, bytes: usize, time: SystemTime) {
    let (id, parts) = run(n, day, bytes);
    fs::create_dir_all(home.join("runs")).unwrap();
    fs::write(path_of(home, &id), record_bytes(&parts).unwrap()).unwrap();
    set_time(&path_of(home, &id), time);
}

fn set_time(path: &Path, time: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

const HOUR: Duration = Duration::from_secs(60 * 60);

/// Shown by a file changed with its length and time kept, which nothing but another program does: the list has what
/// it read before, and all that opens the run, or deletes the oldest ones, reads the file.
#[test]
fn a_file_with_the_same_length_and_time_is_not_read_again_for_the_list_only() {
    let home = folder("runs-seen");
    let archive = Archive::new(&home);
    let old = SystemTime::now() - HOUR;
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    let days = || {
        let answer = call(&context, "runs_list", &json!({}));
        let rows = answer["rows"].as_array().unwrap().clone();
        rows.iter().map(|row| row["created_at"].clone()).collect::<Vec<_>>()
    };
    let id = run(1, 5, 9).0;
    let made = |run: &Summary| run.made.created_at.clone();
    let read = || {
        let opened = made(&archive.open(&id).unwrap().summary);
        [opened, made(&archive.listed().unwrap().runs[0])]
    };
    let (before, after) = ("2026-01-06T00:00:00+00:00", "2026-01-08T00:00:00+00:00");
    write_at(&home, 1, 5, 9, old);
    assert_eq!((days(), read()), (vec![json!(before)], [before; 2].map(String::from)));
    write_at(&home, 1, 7, 9, old);
    assert_eq!((days(), read()), (vec![json!(before)], [after; 2].map(String::from)));
}

#[test]
fn a_file_written_moments_ago_is_read_again() {
    let home = folder("runs-fresh");
    let archive = Archive::new(&home);
    let written = SystemTime::now() - HOUR;
    let made = |seen: &Seen, now: SystemTime| told(&archive.listed_again(seen, now).unwrap()).0[0].1.clone();
    for (after, read_again) in [(-1, true), (1, true), (2, true), (60, false)] {
        let seen = Seen::new();
        let now = match after {
            -1 => written - HOUR, // the clock was set back, or the drive's is ahead
            after => written + Duration::from_secs(after as u64),
        };
        write_at(&home, 1, 5, 9, written);
        let first = made(&seen, now);
        write_at(&home, 1, 7, 9, written);
        assert_eq!(made(&seen, now) != first, read_again, "{after} seconds after");
    }
}

#[test]
fn a_record_of_one_data_root_is_not_taken_for_another_s() {
    let seen = Seen::new();
    let written = SystemTime::now() - HOUR;
    for (name, day) in [("runs-one", 5), ("runs-other", 7)] {
        let home = folder(name);
        write_at(&home, 1, day, 9, written);
        let listed = Archive::new(&home).listed_again(&seen, SystemTime::now()).unwrap();
        let made = format!("2026-01-{:02}T00:00:00+00:00", day + 1);
        assert_eq!(listed.runs[0].made.created_at, made, "{name}");
    }
}

/// Whatever became of the files since.
#[test]
fn the_list_of_seen_records_is_that_of_every_file_read() {
    let home = folder("runs-changing");
    let archive = Archive::new(&home);
    let seen = Seen::new();
    let base = SystemTime::now() - 1000 * HOUR;
    let mut random = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |n: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % n
    };
    let mut lengths = [0; 6];
    let mut not_empty = 0;
    for step in 0..600_u32 {
        let (n, day) = (below(6) as usize, below(28) as u32);
        let path = path_of(&home, &run(n as u32, 0, 0).0);
        let later = base + step * Duration::from_secs(1);
        match below(5) {
            // another record of the run, at another time
            0 | 1 => write_at(&home, n as u32, day, lengths[n], later),
            // or of another length, at any time
            2 => {
                lengths[n] += 8;
                let time = fs::metadata(&path).and_then(|about| about.modified()).unwrap_or(later);
                write_at(&home, n as u32, day, lengths[n], time);
            }
            // damaged, its length kept
            3 if path.exists() => {
                let mut bytes = fs::read(&path).unwrap();
                bytes[70] ^= 1;
                fs::write(&path, bytes).unwrap();
                set_time(&path, later);
            }
            _ => drop(fs::remove_file(&path)),
        }
        let found = told(&archive.listed_again(&seen, SystemTime::now()).unwrap());
        assert_eq!(found, told(&archive.listed().unwrap()), "after step {step}");
        not_empty += usize::from(!found.0.is_empty() && !found.1.is_empty());
    }
    assert!(not_empty > 100, "{not_empty}");
}
