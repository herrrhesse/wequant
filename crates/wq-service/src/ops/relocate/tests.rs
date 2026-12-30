//! The data root on its way to another place, with the App's settings, jobs and pages: wq_store's own tests hold what
//! is copied, checked and deleted.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::thread;

use schemars::JsonSchema;
use serde_json::{Value, json};
use wq_store::relocate::MARK;
use wq_store::version::{Manifest, VERSION_FORMAT};

use self::home::market;
use super::*;
use crate::files::tests::{Folder, REFUSED, folder};
use crate::jobs::gate::SAVES;
use crate::jobs::tests::LISTENS;
use crate::json::JsonValue;
use crate::models::SetupSaveRequest;
use crate::operations::{self, Operation};
use crate::ops::update;
use crate::{call_in, events, lock};

#[allow(dead_code)] // the core's tests take more of it
#[path = "../../../../wq-core/tests/common/home.rs"]
mod home;

thread_local! {
    /// After how many steps of this thread the power is cut.
    static STEPS: Cell<Option<usize>> = const { Cell::new(None) };
    /// What happens after a step, by the number of those before it.
    #[allow(clippy::type_complexity)]
    static MEANWHILE: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

pub(super) fn cut() {
    MEANWHILE.with_borrow_mut(|meanwhile| meanwhile.iter_mut().for_each(|then| then()));
    if let Some(left) = STEPS.get() {
        STEPS.set(left.checked_sub(1));
        assert!(left > 0, "cut");
    }
}

/// What then answers; None where it is cut short after so many steps.
fn cut_after<T>(steps: usize, then: impl FnOnce() -> T) -> Option<T> {
    STEPS.set(Some(steps));
    let done = catch_unwind(AssertUnwindSafe(then));
    STEPS.set(None);
    done.ok()
}

/// How the data gets to the other place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// The folder gets another name.
    Renamed,
    Copied,
    /// Copied, and the old files are deleted.
    Moved,
}

const HOWS: [How; 3] = [How::Renamed, How::Copied, How::Moved];

/// The App of one user: its settings, the data root it was given at first, and the place this goes to.
struct World {
    base: Folder,
    whole: BTreeMap<PathBuf, Vec<u8>>,
}

impl World {
    fn new(name: &str) -> World {
        let mut world = World {
            base: folder(&format!("relocate-{name}")),
            whole: BTreeMap::new(),
        };
        let manifest = serde_json::to_string(&Manifest::new(1, None)).unwrap();
        let version = json!({
            "format": VERSION_FORMAT, "id": 1, "name": "20261213.1", "parent": null,
            "created_at": "2026-12-13T00:00:00+00:00", "reason": {"code": "export", "params": null},
            "source": null, "derived": null, "scope": null, "codes": 0, "files": {}, "grid": {},
            "calendar": {"days": 1, "first": "2026-12-11", "last": "2026-12-11"},
        });
        for (path, text) in [
            ("manifest.json", manifest.as_str()),
            ("versions/1.json", &version.to_string()),
            ("raw/baostock/day.parquet", "downloaded"),
            ("settings.json", r#"{"runs_limit_gb": 7.0}"#),
        ] {
            put(&world.from().join(path), text);
        }
        put(
            &world.settings(),
            &json!({"home": world.from(), "setup": {"years": 3}}).to_string(),
        );
        world.whole = files(&world.from());
        world
    }

    fn from(&self) -> PathBuf {
        self.base.join("data")
    }

    fn to(&self) -> PathBuf {
        self.base.join("there").join("data")
    }

    fn settings(&self) -> PathBuf {
        self.base.join("settings.json")
    }

    /// The App opened anew.
    fn open(&self) -> Context {
        self.open_with(operations::ported)
    }

    fn open_with(&self, find: fn(&str) -> Option<&'static Operation>) -> Context {
        let settings = self.settings();
        let long = Duration::from_secs(20);
        let queue = Queue::new(&settings, find, (long, long));
        queue.settle(&settings, true);
        Context {
            settings: Some(settings),
            jobs: Some(Arc::new(queue)),
            ..Context::default()
        }
    }

    /// The request; where the folder is not to get another name, a copy that was begun is in its way.
    fn request(&self, how: How) -> Value {
        let mark = self.to().join(MARK);
        if how == How::Moved && !mark.exists() {
            put(&mark, &json!({"format": 1, "from": self.from()}).to_string());
        }
        let mode = if how == How::Copied { "copy" } else { "move" };
        json!({"to": self.to(), "mode": mode})
    }

    fn go(&self, app: &Context, how: How) -> Result<Value, Value> {
        call_in(app, "data_relocate", self.request(how))
    }

    fn start(&self, app: &Context, how: How) -> i64 {
        let request = json!({"kind": "data_relocate", "request": self.request(how)});
        call_in(app, "jobs_start", request).unwrap()["id"].as_i64().unwrap()
    }

    /// The place in use, once it is seen that the data is there whole.
    fn home(&self, app: &Context) -> PathBuf {
        let status = call_in(app, "setup_status", json!({})).unwrap();
        let home = PathBuf::from(status["home"].as_str().unwrap());
        assert_eq!((&status["has_data"], files(&home)), (&json!(true), self.whole.clone()));
        home
    }

    fn noted(&self) -> Value {
        let settings: Value = serde_json::from_slice(&fs::read(self.settings()).unwrap()).unwrap();
        settings["relocating"].clone()
    }
}

fn put(path: &Path, text: &(impl AsRef<[u8]> + ?Sized)) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Every file below root but the locks.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(&folder).into_iter().flatten() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if !path.to_string_lossy().ends_with(".lock") {
                found.insert(path.strip_prefix(root).unwrap().into(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Every file and folder below root, the locks too, and when each was written.
fn every_file(root: &Path) -> BTreeMap<PathBuf, std::time::SystemTime> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path.clone());
            }
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            found.insert(path, modified);
        }
    }
    found
}

fn code(refused: &Value) -> &str {
    refused["detail"][0]["code"].as_str().unwrap()
}

fn show(app: &Context, id: i64) -> Value {
    call_in(app, "jobs_show", json!({"id": id})).unwrap()
}

/// The job once it is so; fails after twenty seconds.
fn until(app: &Context, id: i64, is: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..2000 {
        let job = show(app, id);
        if is(&job) {
            return job;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("still {}", show(app, id));
}

fn ended(app: &Context, id: i64) -> Value {
    until(app, id, |job| !job["ended_at"].is_null())
}

fn at(app: &Context, id: i64, stage: &str) -> Value {
    until(app, id, |job| job["stage"] == stage)
}

/// The job once it waits for the operations that go on: it has not begun to switch.
fn at_the_gate(app: &Context, id: i64) -> Value {
    at(app, id, "relocate_check");
    thread::sleep(Duration::from_millis(100));
    at(app, id, "relocate_check")
}

/// The data root of every job listed.
fn homes(app: &Context) -> Vec<PathBuf> {
    let list = call_in(app, "jobs_list", json!({})).unwrap();
    let jobs = list["jobs"].as_array().unwrap().iter();
    jobs.map(|job| job["home"].as_str().unwrap().into()).collect()
}

/// The record of history added to the data, as WeQuant left it, cut short or not.
fn record(world: &World, id: i64, state: &str) {
    record_of(world, id, state, ("data_backfill", json!({})));
}

fn record_of(world: &World, id: i64, state: &str, what: (&str, Value)) {
    record_at(world, id, state, what, &shown(&world.from()));
}

fn record_at(world: &World, id: i64, state: &str, (kind, request): (&str, Value), home: &str) {
    let ended = (state == "succeeded").then_some("2026-12-13T00:01:00+00:00");
    let job = json!({
        "id": id, "kind": kind, "home": home, "request": request, "state": state, "position": null,
        "stage": "start", "fraction": 0.5, "params": {}, "error": null, "created_at": "2026-12-13T00:00:00+00:00",
        "started_at": "2026-12-13T00:00:00+00:00", "ended_at": ended, "seq": 3,
    });
    put(&world.base.join(format!("jobs/{id}.json")), &job.to_string());
}

#[test]
fn the_data_is_used_at_the_new_place_and_a_copy_leaves_the_old_one() {
    for how in HOWS {
        let world = World::new("there");
        let app = world.open();
        let done = world.go(&app, how).unwrap();
        assert_eq!(world.home(&app), world.to(), "{how:?}");
        let old = if how == How::Copied {
            world.whole.clone()
        } else {
            BTreeMap::new()
        };
        assert_eq!(files(&world.from()), old, "{how:?}");
        let bytes: usize = world.whole.values().map(Vec::len).sum();
        assert_eq!(
            done,
            json!({
                "home": world.to(), "previous": world.from(), "mode": if how == How::Copied { "copy" } else { "move" },
                "files": world.whole.len(), "bytes": bytes, "renamed": how == How::Renamed,
                "seconds": done["seconds"], "left_behind": [],
            })
        );
        let settings: Value = serde_json::from_slice(&fs::read(world.settings()).unwrap()).unwrap();
        assert_eq!(settings, json!({"home": world.to(), "setup": {"years": 3}}), "{how:?}");
    }
}

/// After each step that the settings and the jobs' records take, on the way and when WeQuant is opened again.
#[test]
fn cut_short_anywhere_the_data_is_whole_at_one_place_with_its_jobs() {
    for how in HOWS {
        for steps in 0.. {
            let world = World::new("cut");
            record(&world, 1, "succeeded");
            record(&world, 2, "running");
            let app = world.open();
            let done = cut_after(steps, || world.go(&app, how).unwrap());
            drop(app);
            if steps % 2 == 1 {
                cut_after(1, || world.open());
            }
            let app = world.open();
            let home = world.home(&app);
            assert!(
                home == world.to() || (done.is_none() && home == world.from()),
                "{how:?} {steps}"
            );
            assert_eq!(homes(&app), [home.clone(), home.clone()], "{how:?} {steps}");
            assert_eq!(show(&app, 2)["stage"], "interrupted", "{how:?} {steps}");
            assert_eq!(
                (world.noted(), home.join(MARK).exists()),
                (Value::Null, false),
                "{how:?} {steps}"
            );
            if home == world.from() {
                world.go(&app, how).unwrap();
                assert_eq!(world.home(&app), world.to(), "{how:?} {steps}");
            }
            if done.is_some() {
                break;
            }
        }
    }
}

/// As a user may write it by hand: else a power cut once the folder has its new name leaves it unfound there.
#[test]
fn the_data_is_found_however_the_settings_write_its_folder() {
    let mut written = vec!["data/", "./data", "data/../data/."];
    if cfg!(windows) {
        written.extend(["data\\", "DATA", ".\\data/"]);
    }
    for (written, how) in written.iter().flat_map(|written| HOWS.map(|how| (written, how))) {
        for steps in 0.. {
            let world = World::new("written");
            let home = format!("{}/{written}", shown(&world.base));
            put(&world.settings(), &json!({"home": home}).to_string());
            record_at(&world, 1, "succeeded", ("data_backfill", json!({})), &home);
            let app = world.open();
            let done = cut_after(steps, || world.go(&app, how).unwrap());
            drop(app);
            let app = world.open();
            let (home, job) = (world.home(&app), show(&app, 1));
            let at = job["home"].as_str().unwrap();
            assert!(
                same(at, &shown(&home)),
                "{written} {how:?} {steps}: the job done before is at {at}"
            );
            if done.is_some() {
                break;
            }
        }
    }
}

/// It answers what it would have, but for the time; nothing is left to go on with.
#[test]
fn a_job_cut_short_is_done_where_the_data_got_to_its_new_place() {
    for how in HOWS {
        for steps in 0.. {
            let world = World::new("cut-job");
            let app = world.open();
            let request = world.request(how);
            record_of(&world, 1, "running", ("data_relocate", request.clone()));
            let done = cut_after(steps, || call_in(&app, "data_relocate", request).unwrap());
            if done.is_some() {
                break; // the queue notes how it ended
            }
            drop(app);
            let app = world.open();
            let job = show(&app, 1);
            if world.home(&app) == world.from() {
                assert_eq!(job["stage"], "interrupted", "{how:?} {steps}");
                continue;
            }
            assert_eq!((&job["state"], &job["fraction"]), (&json!("succeeded"), &json!(1.0)));
            assert_eq!(homes(&app), [world.to()], "{how:?} {steps}");
            let mut result = call_in(&app, "jobs_result", json!({"id": 1})).unwrap();
            let still_there = match how {
                How::Copied => vec![], // nothing was to go
                _ => files(&world.from())
                    .into_keys()
                    .map(|path| world.from().join(path))
                    .collect(),
            };
            let same = |path: &PathBuf| json!({"path": path, "why": "same"});
            let left_files: Vec<Value> = still_there.iter().map(same).collect();
            let told = result.as_object_mut().unwrap().remove("left_files");
            assert_eq!(
                told,
                (!left_files.is_empty()).then(|| json!(left_files)),
                "{how:?} {steps}"
            );
            let mode = if how == How::Copied { "copy" } else { "move" };
            assert_eq!(
                result,
                json!({
                    "home": world.to(), "previous": world.from(), "mode": mode,
                    "files": world.whole.len(), "bytes": world.whole.values().map(Vec::len).sum::<usize>(),
                    "renamed": how == How::Renamed, "seconds": result["seconds"], "left_behind": still_there,
                }),
                "{how:?} {steps}"
            );
        }
    }
}

#[test]
fn a_job_that_took_the_data_elsewhere_is_not_done_by_another_way() {
    let world = World::new("another-way");
    let elsewhere = world.base.join("elsewhere");
    put(&elsewhere.join("notes.txt"), "the user's");
    let request = json!({"to": elsewhere, "mode": "move"});
    record_of(&world, 1, "running", ("data_relocate", request));
    fs::create_dir_all(world.to().parent().unwrap()).unwrap();
    fs::rename(world.from(), world.to()).unwrap();
    let way = json!({"from": world.from(), "to": world.to(), "renamed": true});
    put(
        &world.settings(),
        &json!({"home": world.from(), "relocating": way}).to_string(),
    );
    let app = world.open();
    assert_eq!(
        (world.home(&app), &show(&app, 1)["stage"]),
        (world.to(), &json!("interrupted"))
    );
}

/// Linux gives a folder no new name while nobody may write in it.
#[cfg(target_os = "linux")]
fn may_write(folder: &Path, may: bool) {
    let mode = std::os::unix::fs::PermissionsExt::from_mode(if may { 0o755 } else { 0o555 });
    fs::set_permissions(folder, mode).unwrap();
}

#[cfg(not(target_os = "linux"))]
fn may_write(_: &Path, _: bool) {}

/// A page shows them as steps, also where the system refuses the new name at first.
#[test]
fn the_stages_only_go_forward() {
    let _alone = LISTENS.lock().unwrap_or_else(PoisonError::into_inner);
    let copied = [
        "relocate_copy",
        "relocate_compare",
        "relocate_switch",
        "relocate_remove",
    ];
    let cases = [(false, &[][..]), (true, &copied[..])];
    for (refused, between) in cases
        .into_iter()
        .filter(|(refused, _)| !refused || cfg!(target_os = "linux"))
    {
        let world = World::new("stages");
        put(&world.from().join(".lock"), "");
        may_write(&world.from(), !refused);
        let told: Arc<Mutex<Vec<(i64, String)>>> = Arc::default();
        let (heard, homes) = (told.clone(), [world.from(), world.to()].map(|home| shown(&home)));
        events::listen(Box::new(move |job| {
            if job.home.as_ref().is_some_and(|home| homes.contains(home)) {
                heard.lock().unwrap().push((job.seq, job.stage.clone()));
            }
        }));
        let app = world.open();
        let id = world.start(&app, How::Renamed);
        assert_eq!(ended(&app, id)["state"], "succeeded");
        let is_told = || told.lock().unwrap().iter().any(|(_, stage)| stage == "done");
        while !is_told() {
            thread::sleep(Duration::from_millis(1)); // a moment after jobs_show knows it
        }
        events::stop_listening();
        if refused {
            may_write(&world.from(), true); // what could not be deleted there
        }
        let mut told = told.lock().unwrap().clone();
        told.sort();
        let mut stages: Vec<&str> = told.iter().map(|(_, stage)| stage.as_str()).collect();
        stages.dedup();
        let from = stages.iter().position(|stage| *stage == "relocate_check").unwrap();
        assert_eq!(stages[from + 1..], [between, &["done"]].concat(), "refused: {refused}");
    }
}

/// Not even what was never saved goes there, whenever the copy was cut short.
#[test]
fn the_old_place_of_a_copy_stays_as_it_is() {
    for steps in 0.. {
        let world = World::new("copy-stays");
        put(&world.from().join("pools").join(".wequant-12.3.tmp"), "half");
        let before = files(&world.from());
        let app = world.open();
        let request = world.request(How::Copied);
        record_of(&world, 1, "running", ("data_relocate", request.clone()));
        let done = cut_after(steps, || call_in(&app, "data_relocate", request).unwrap());
        drop(app);
        world.open();
        assert_eq!(files(&world.from()), before, "{steps}");
        if done.is_some() {
            break;
        }
    }
}

/// Else the user would be told that this place, empty to look at, holds other files.
#[test]
fn the_empty_folders_a_move_left_go_once_wequant_is_opened_again() {
    let world = World::new("empty");
    record_of(&world, 1, "running", ("data_relocate", world.request(How::Renamed)));
    fs::create_dir_all(world.to().parent().unwrap()).unwrap();
    fs::rename(world.from(), world.to()).unwrap();
    fs::create_dir_all(world.from().join("grid/close")).unwrap();
    let way = json!({"from": world.from(), "to": world.to(), "renamed": false});
    put(
        &world.settings(),
        &json!({"home": world.to(), "relocating": way}).to_string(),
    );
    let app = world.open();
    assert_eq!(
        (show(&app, 1)["state"].as_str(), world.from().exists()),
        (Some("succeeded"), false)
    );
}

/// Another program writes at the old place, so that the file may still be its own.
#[test]
fn a_half_written_file_that_stays_is_told_as_such() {
    let world = World::new("half-stays");
    record_of(&world, 1, "running", ("data_relocate", world.request(How::Renamed)));
    fs::create_dir_all(world.to().parent().unwrap()).unwrap();
    fs::rename(world.from(), world.to()).unwrap();
    let half = world.from().join("pools").join(".wequant-12.3.tmp");
    put(&half, "half");
    let way = json!({"from": world.from(), "to": world.to(), "renamed": false});
    put(
        &world.settings(),
        &json!({"home": world.to(), "relocating": way}).to_string(),
    );
    let writes = fs::File::create(world.from().join(".lock")).unwrap();
    writes.lock().unwrap();
    let app = world.open();
    let result = call_in(&app, "jobs_result", json!({"id": 1})).unwrap();
    assert_eq!(result["left_files"], json!([{"path": half, "why": "half_written"}]));
}

/// As another program does that has the old place open: the folder is there again.
#[test]
fn what_is_saved_at_the_old_place_while_the_folder_gets_its_new_name_goes_along() {
    for steps in 0.. {
        let world = World::new("again");
        let (app, from) = (world.open(), world.from());
        let saved = Rc::new(Cell::new(false));
        let once = saved.clone();
        MEANWHILE.set(Some(Box::new(move || {
            if !from.exists() && !once.replace(true) {
                put(&from.join("strategies/s-1/1.json"), "saved late");
            }
        })));
        let done = cut_after(steps, || world.go(&app, How::Renamed).unwrap());
        MEANWHILE.set(None);
        drop(app);
        let app = world.open();
        if !saved.get() {
            continue;
        }
        let mut whole = world.whole.clone();
        whole.insert("strategies/s-1/1.json".into(), "saved late".into());
        let status = call_in(&app, "setup_status", json!({})).unwrap();
        assert_eq!(
            (&status["home"], &status["has_data"]),
            (&json!(world.to()), &json!(true)),
            "{steps}"
        );
        assert_eq!((files(&world.to()), world.from().exists()), (whole, false), "{steps}");
        if let Some(done) = done {
            assert_eq!(done["left_behind"], json!([]));
            break;
        }
    }
}

/// Else a power cut between the two would leave a job that is done as interrupted.
#[test]
fn the_note_stays_until_the_record_says_that_the_job_is_done() {
    let world = World::new("note-stays");
    let app = world.open();
    let gate = &app.jobs.as_ref().unwrap().gate;
    let read = gate.enter("data_bars").unwrap();
    let moves = world.start(&app, How::Moved);
    at(&app, moves, "relocate_remove"); // it waits for the read before it ends
    let record = world.base.join(format!("jobs/{moves}.json"));
    let running = fs::read_to_string(&record).unwrap();
    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap(); // nothing can be saved there
    drop(read);
    assert_eq!(ended(&app, moves)["state"], "succeeded");
    assert_eq!(world.noted()["to"], json!(world.to()));
    fs::remove_dir(&record).unwrap();
    put(&record, &running);
    drop(app);
    let app = world.open();
    assert_eq!(
        (show(&app, moves)["state"].as_str(), world.noted()),
        (Some("succeeded"), Value::Null)
    );
}

/// By a program that has the old place open, once the data is used at the new one.
#[test]
fn what_a_move_leaves_at_the_old_place_is_told_with_why() {
    let world = World::new("left");
    let (app, settings, from) = (world.open(), world.settings(), world.from());
    let to = shown(&world.to());
    MEANWHILE.set(Some(Box::new(move || {
        if settings::configured_home(&settings).as_ref() == Some(&to) && from.exists() {
            put(&from.join("raw/baostock/day.parquet"), "another answer");
            put(&from.join("raw/new"), "late");
        }
    })));
    let done = world.go(&app, How::Moved).unwrap();
    MEANWHILE.set(None);
    let paths = [&["raw", "baostock", "day.parquet"][..], &["raw", "new"]];
    let paths = paths.map(|parts| world.from().join(PathBuf::from_iter(parts)));
    assert_eq!(done["left_behind"], json!(paths));
    let why = |path, why: &str| json!({"path": path, "why": why});
    assert_eq!(
        done["left_files"],
        json!([why(&paths[0], "changed"), why(&paths[1], "not_copied")])
    );
}

/// The settings are written to begin, and once the data is there.
#[test]
fn where_the_settings_cannot_be_written_the_data_stays_in_use_where_it_was() {
    for how in HOWS {
        for before in [0, 2] {
            let world = World::new("unwritten");
            let app = world.open();
            let mut steps = 0;
            let refuse = move || {
                steps += 1;
                if steps == before {
                    REFUSED.set(Some("settings.json"));
                }
            };
            let request = world.request(how);
            if before == 0 {
                REFUSED.set(Some("settings.json"));
            }
            MEANWHILE.set(Some(Box::new(refuse)));
            let refused = call_in(&app, "data_relocate", request).unwrap_err();
            MEANWHILE.set(None);
            REFUSED.set(None);
            assert_eq!(code(&refused), "no_access", "{how:?} {before}");
            for app in [app, world.open()] {
                assert_eq!(world.home(&app), world.from(), "{how:?} {before}");
                assert!(files(&world.to()).is_empty(), "{how:?} {before}");
            }
            assert_eq!(world.noted(), Value::Null, "{how:?} {before}");
        }
    }
}

fn host<'a>(world: &World, progress: &'a Progress, queue: &'a Arc<Queue>, settings: &'a Path) -> App<'a> {
    App {
        progress,
        queue,
        settings,
        way: Moving {
            from: shown(&world.from()),
            to: shown(&world.to()),
            renamed: false,
        },
        moving: true,
        total: 0,
        copying: false,
        told: None,
        committing: None,
        shut: None,
        refusal: None,
    }
}

/// While the settings name the old place and the folder has its new name, no page finds the data.
#[test]
fn everyone_waits_until_the_folder_has_its_old_name_again() {
    let world = World::new("name-back");
    let (settings, queue) = (world.settings(), world.open().jobs.unwrap());
    let progress = Progress::default();
    let mut app = host(&world, &progress, &queue, &settings);
    let renamed = app.switch(&mut || {
        REFUSED.set(Some("settings.json"));
        Ok(true)
    });
    REFUSED.set(None);
    let gets_in = || queue.gate.enter_within("data_bars", Duration::ZERO).is_ok();
    assert!(renamed.is_err() && !gets_in());
    drop(app); // wq_store::relocate has given it back
    assert!(gets_in());
}

/// What another program saved last is brought along after the switch.
#[test]
fn nobody_saves_until_the_new_place_has_everything() {
    for copying in [true, false] {
        let world = World::new("has-everything");
        let (settings, queue) = (world.settings(), world.open().jobs.unwrap());
        let progress = Progress::default();
        let mut app = host(&world, &progress, &queue, &settings);
        app.copying = copying;
        assert!(app.switch(&mut || Ok(true)).unwrap());
        let gets_in = || queue.gate.enter_within("settings_update", Duration::ZERO).is_ok();
        assert!(!gets_in(), "{copying}");
        app.let_in();
        assert!(gets_in(), "{copying}");
    }
}

/// A note that stayed would name the new place once the old one's disk is away.
#[cfg(unix)]
#[test]
fn what_stops_it_at_the_last_moment_leaves_no_note() {
    for how in [How::Copied, How::Moved] {
        let world = World::new("last-moment");
        let (app, linked) = (world.open(), world.from().join("strategies"));
        let (base, link) = (world.base.to_path_buf(), linked.clone());
        MEANWHILE.set(Some(Box::new(move || {
            let _ = std::os::unix::fs::symlink(&base, &link);
        })));
        let refused = world.go(&app, how).unwrap_err();
        MEANWHILE.set(None);
        fs::remove_file(linked).unwrap();
        assert_eq!(code(&refused), "outside_data_root", "{how:?}");
        assert_eq!(
            (world.noted(), world.home(&app)),
            (Value::Null, world.from()),
            "{how:?}"
        );
    }
}

/// Else a save would be refused, or go into what the next copy deletes.
#[test]
fn whoever_is_let_in_at_the_new_place_finds_no_mark() {
    for how in HOWS {
        let world = World::new("let-in");
        let app = world.open();
        let (queue, settings, mark) = (app.jobs.clone().unwrap(), world.settings(), world.to().join(MARK));
        let let_in = Rc::new(Cell::new(0));
        let count = let_in.clone();
        MEANWHILE.set(Some(Box::new(move || {
            let there = settings::configured_home(&settings).is_some_and(|home| mark.starts_with(home));
            if there && queue.gate.enter_within("settings_update", Duration::ZERO).is_ok() {
                assert!(!mark.exists(), "{how:?}");
                count.set(count.get() + 1);
            }
        })));
        world.go(&app, how).unwrap();
        MEANWHILE.set(None);
        assert!(let_in.get() > 0, "{how:?}");
    }
}

/// Settings and a page's read, asked for while the last files are copied, or the folder gets its other name.
#[test]
fn what_is_saved_during_the_switch_waits_and_is_at_the_new_place() {
    for how in [How::Renamed, How::Copied] {
        let world = World::new("saved");
        let app = world.open();
        let (mut steps, waiting) = (0, Arc::new(std::sync::Mutex::new(Vec::new())));
        let begun = waiting.clone();
        let asked = app.clone();
        let from = world.from();
        MEANWHILE.set(Some(Box::new(move || {
            steps += 1;
            if steps == 1 {
                let ask = |name, request: Value| {
                    let app = asked.clone();
                    thread::spawn(move || call_in(&app, name, request).unwrap())
                };
                let save = ask("settings_update", json!({"runs_limit_gb": 9.0}));
                let read = ask("settings_show", json!({}));
                thread::sleep(Duration::from_millis(200));
                assert_eq!((save.is_finished(), read.is_finished()), (false, how == How::Copied));
                assert!(fs::read_to_string(from.join("settings.json")).unwrap().contains("7.0"));
                begun.lock().unwrap().extend([save, read]);
            }
        })));
        world.go(&app, how).unwrap();
        MEANWHILE.set(None);
        for asked in waiting.lock().unwrap().drain(..) {
            asked.join().unwrap();
        }
        let found = fs::read_to_string(world.to().join("settings.json")).unwrap();
        assert!(found.contains("9.0"), "{how:?}: {found}");
    }
}

static WAITS: Operation = made("data_build", |_, context| {
    context.progress.wait(Duration::from_secs(60)).map(|()| "{}".into())
});
/// Answers with the data root it works on.
static TELLS: Operation = made("data_update", |_, context| Ok(json!(context.home).to_string()));

const fn made(name: &'static str, run: fn(JsonValue, &Context) -> Result<String, ErrorBody>) -> Operation {
    Operation {
        name,
        request: <SetupSaveRequest as JsonSchema>::schema_name,
        result: <SetupSaveRequest as JsonSchema>::schema_name,
        schemas: |_| (),
        run,
        ported: true,
    }
}

fn find(kind: &str) -> Option<&'static Operation> {
    match kind {
        "data_build" => Some(&WAITS),
        "data_update" => Some(&TELLS),
        kind => operations::ported(kind),
    }
}

fn queued(app: &Context, kind: &str) -> i64 {
    call_in(app, "jobs_start", json!({"kind": kind})).unwrap()["id"]
        .as_i64()
        .unwrap()
}

#[test]
fn the_jobs_of_the_data_go_along_and_those_of_another_folder_stay() {
    for how in HOWS {
        let world = World::new("jobs");
        let app = world.open_with(find);
        let elsewhere = Context {
            home: Some(world.base.join("elsewhere")),
            ..app.clone()
        };
        let first = queued(&app, "data_build");
        let moves = world.start(&app, how);
        let (goes, stays) = (queued(&app, "data_update"), queued(&elsewhere, "data_update"));
        let before = show(&app, goes);
        assert_eq!(before["home"], json!(world.from()));
        call_in(&app, "jobs_cancel", json!({"id": first})).unwrap();
        for (id, home) in [(goes, world.to()), (stays, world.base.join("elsewhere"))] {
            assert_eq!(ended(&app, id)["home"], json!(home), "{how:?}");
            let worked_at = call_in(&app, "jobs_result", json!({"id": id})).unwrap();
            assert_eq!(worked_at, json!(home), "{how:?}");
        }
        assert_eq!(ended(&app, moves)["state"], "succeeded");
        assert_eq!(world.noted(), Value::Null, "{how:?}: nothing is on its way");
        assert_eq!(
            homes(&app),
            [world.to(), world.to(), world.to()],
            "{how:?}: also those before it"
        );
        assert_eq!(homes(&world.open()), homes(&app), "{how:?}: by their records");
    }
}

/// On Windows the same folder may have been chosen again since, with other capitals.
#[test]
fn the_jobs_go_along_however_the_folder_was_written_when_they_were_started() {
    let world = World::new("jobs-written");
    let app = world.open_with(find);
    let [ends, works, waits] = [(); 3].map(|()| queued(&app, "data_build"));
    let stop = |id| {
        call_in(&app, "jobs_cancel", json!({"id": id})).unwrap();
        ended(&app, id);
    };
    stop(ends);
    let way = Moving {
        from: format!("{}/.", shown(&world.from())),
        to: shown(&world.to()),
        renamed: true,
    };
    app.jobs.as_ref().unwrap().go_on_at(&way);
    for id in [ends, works, waits] {
        assert_eq!(show(&app, id)["home"], json!(world.to()));
    }
    stop(waits);
    stop(works);
}

/// Also after a power cut that comes before it starts.
#[test]
fn the_record_of_a_job_that_waits_names_the_new_place() {
    let world = World::new("record");
    let app = world.open_with(find);
    let first = queued(&app, "data_build");
    let moves = world.start(&app, How::Copied);
    let [next, waits] = [(); 2].map(|()| queued(&app, "data_build"));
    call_in(&app, "jobs_cancel", json!({"id": first})).unwrap();
    assert_eq!(ended(&app, moves)["state"], "succeeded");
    let record = fs::read(world.base.join(format!("jobs/{waits}.json"))).unwrap();
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(
        (&record["state"], &record["home"]),
        (&json!("queued"), &json!(world.to()))
    );
    for id in [waits, next] {
        call_in(&app, "jobs_cancel", json!({"id": id})).unwrap();
    }
}

/// Else a cancel is taken that stops nothing any more.
#[test]
fn a_switch_that_is_done_is_never_told_as_one_that_can_be_cancelled() {
    let _alone = LISTENS.lock().unwrap_or_else(PoisonError::into_inner);
    for how in HOWS {
        let world = World::new("too-late");
        let told: Arc<Mutex<BTreeMap<i64, Option<bool>>>> = Arc::default();
        let (heard, homes) = (told.clone(), [world.from(), world.to()].map(|home| shown(&home)));
        events::listen(Box::new(move |job| {
            if job.home.as_ref().is_some_and(|home| homes.contains(home)) {
                heard.lock().unwrap().insert(job.seq, job.cancellable);
            }
        }));
        let app = world.open();
        let moves = world.start(&app, how);
        assert_eq!(ended(&app, moves)["state"], "succeeded");
        let heard_all = || told.lock().unwrap().values().any(Option::is_none);
        while !heard_all() {
            thread::sleep(Duration::from_millis(1));
        }
        events::stop_listening();
        let mut told: Vec<Option<bool>> = told.lock().unwrap().values().copied().collect();
        told.dedup();
        assert_eq!(told, [Some(true), Some(false), None], "{how:?}");
    }
}

/// An operation opens its files one after the other.
#[test]
fn a_read_that_goes_on_keeps_its_files() {
    let world = World::new("read");
    let app = world.open();
    let gate = &app.jobs.as_ref().unwrap().gate;
    let read = gate.enter("data_bars").unwrap();
    let moves = world.start(&app, How::Moved);
    at(&app, moves, "relocate_remove");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(files(&world.from()), world.whole);
    assert_eq!(world.home(&app), world.to(), "others read there by now");
    assert_eq!(show(&app, moves)["cancellable"], false);
    let asked = call_in(&app, "jobs_cancel", json!({"id": moves})).unwrap();
    assert_eq!(asked["state"], "running", "it is too late to stop it");
    drop(read);
    assert_eq!(ended(&app, moves)["state"], "succeeded");
    assert!(!world.from().exists());
}

#[test]
fn a_rename_waits_for_a_read_that_goes_on_and_can_be_cancelled_until_then() {
    let world = World::new("wait");
    let app = world.open();
    let gate = &app.jobs.as_ref().unwrap().gate;
    let read = gate.enter("data_bars").unwrap();
    let cancelled = world.start(&app, How::Renamed);
    assert_eq!(at_the_gate(&app, cancelled)["cancellable"], true);
    call_in(&app, "jobs_cancel", json!({"id": cancelled})).unwrap();
    assert_eq!(ended(&app, cancelled)["state"], "cancelled");
    assert_eq!((world.home(&app), world.to().exists()), (world.from(), false));

    let moves = world.start(&app, How::Renamed);
    at_the_gate(&app, moves);
    assert_eq!(world.home(&app), world.from());
    drop(read);
    assert_eq!(ended(&app, moves)["state"], "succeeded");
    assert_eq!(world.home(&app), world.to());
}

/// Not only once every file is copied: that takes minutes. What is closed goes on another time.
#[test]
fn a_copy_stops_at_once_and_stays_where_wequant_closes_but_goes_where_it_is_cancelled() {
    const LARGE: u64 = 1 << 30;
    for closing in [true, false] {
        let world = World::new("stops");
        let large = world.from().join("raw/large");
        fs::File::create(&large).unwrap().set_len(LARGE).unwrap(); // takes no room on most disks
        let app = world.open();
        let copies = world.start(&app, How::Copied);
        at(&app, copies, "relocate_copy");
        if closing {
            assert!(app.jobs.as_ref().unwrap().stop_all());
        } else {
            call_in(&app, "jobs_cancel", json!({"id": copies})).unwrap();
        }
        let job = ended(&app, copies);
        assert_eq!(job["stage"], if closing { "interrupted" } else { "cancelled" });
        assert!(large.exists());
        fs::remove_file(&large).unwrap();
        assert_eq!(world.home(&app), world.from());
        if !closing {
            assert!(!world.to().exists());
            continue;
        }
        let copied = fs::metadata(world.to().join("raw/large")).map_or(0, |about| about.len());
        assert!(copied < LARGE, "it went on to the end");
        drop(app);
        let app = world.open();
        let found = call_in(&app, "folder_check", json!({"path": world.to()})).unwrap();
        assert_eq!(
            found["copy"],
            json!({"from": world.from(), "of_current": true, "whole": false})
        );
        world.go(&app, How::Copied).unwrap();
        assert_eq!(world.home(&app), world.to());
    }
}

/// Its note is not another's to end; the place is known all the same.
#[test]
fn while_another_wequant_has_jobs_its_switch_is_left_to_it() {
    let world = World::new("another");
    let note = json!({"home": world.from(), "relocating": {"from": world.from(), "to": world.to()}});
    fs::create_dir_all(world.to().parent().unwrap()).unwrap();
    fs::rename(world.from(), world.to()).unwrap();
    put(&world.settings(), &note.to_string());
    fs::create_dir_all(world.base.join("jobs")).unwrap();
    let other = lock::Lock::take(&world.base.join("jobs/.lock"), "2026-12-13T00:00:00+00:00").unwrap();
    assert_eq!(world.home(&world.open()), world.to());
    assert_eq!(world.noted(), note["relocating"]);
    drop(other);
    assert_eq!(world.home(&world.open()), world.to());
    assert_eq!(world.noted(), Value::Null);
}

#[test]
fn another_folder_is_not_chosen_while_the_one_in_use_is_to_go_somewhere_else() {
    let world = World::new("chosen");
    let app = world.open_with(find);
    let other = World::new("other");
    let first = queued(&app, "data_build");
    let moves = world.start(&app, How::Copied);
    let choose = || call_in(&app, "data_use_home", json!({"path": other.from()}));
    assert_eq!(code(&choose().unwrap_err()), "store_busy");
    call_in(&app, "jobs_cancel", json!({"id": moves})).unwrap();
    assert_eq!(choose().unwrap()["previous"], json!(world.from()));
    call_in(&app, "jobs_cancel", json!({"id": first})).unwrap();
}

/// D:\Data and d:\data are one folder there: its jobs are found by either.
#[cfg(windows)]
#[test]
fn the_jobs_of_a_folder_are_found_by_its_name_in_other_capitals() {
    let (world, other) = (World::new("capitals"), World::new("capitals-other"));
    let app = world.open_with(find);
    let first = queued(&app, "data_build");
    let moves = world.start(&app, How::Copied);
    let written = world.base.join("DATA");
    put(&world.settings(), &json!({"home": written}).to_string());
    let change = json!({"action": "mark_bad", "version": 1, "state": ""});
    for (name, request) in [
        ("data_use_home", json!({"path": other.from()})),
        ("data_version_change", change),
    ] {
        let refused = call_in(&app, name, request).unwrap_err();
        assert_eq!(code(&refused), "store_busy", "{name}");
    }
    let refused = no_job_in(&written, app.jobs.as_ref().unwrap()).unwrap_err();
    assert_eq!(refused.detail[0].code, "store_busy");
    for id in [moves, first] {
        call_in(&app, "jobs_cancel", json!({"id": id})).unwrap();
    }
}

#[test]
fn the_data_does_not_go_where_a_job_is_to_work() {
    let world = World::new("building");
    let app = world.open_with(find);
    let there = Context {
        home: Some(world.to()),
        ..app.clone()
    };
    let moves = {
        let gate = &app.jobs.as_ref().unwrap().gate;
        let read = gate.enter("data_bars").unwrap();
        let waits = world.start(&app, How::Renamed);
        at_the_gate(&app, waits);
        let moves = world.start(&app, How::Copied);
        let builds = queued(&there, "data_build");
        call_in(&app, "jobs_cancel", json!({"id": waits})).unwrap();
        drop(read);
        ended(&app, moves);
        call_in(&app, "jobs_cancel", json!({"id": builds})).unwrap();
        moves
    };
    let refused = call_in(&app, "jobs_result", json!({"id": moves})).unwrap_err();
    assert_eq!(code(&refused), "store_busy");
    assert_eq!((world.home(&app), world.to().exists()), (world.from(), false));
}

#[test]
fn a_disk_too_full_for_the_data_is_refused() {
    let world = World::new("space");
    let queue = Queue::beside(&world.settings());
    let progress = Progress::default();
    let mut app = App {
        progress: &progress,
        queue: &queue,
        settings: &world.settings(),
        way: Moving {
            from: shown(&world.from()),
            to: shown(&world.to()),
            renamed: false,
        },
        moving: false,
        total: 1,
        copying: false,
        told: None,
        committing: None,
        shut: None,
        refusal: None,
    };
    assert!(app.has_room(1));
    assert!(!app.has_room(u64::MAX));
    assert_eq!(app.refusal.unwrap().detail[0].code, "no_space");
}

/// Each with what the user reads, by a part of it, where the code's own sentence does not say it.
#[test]
fn a_place_that_cannot_take_the_data_is_refused_with_why() {
    let world = World::new("refused");
    let another = World::new("refused-other");
    let (base, from) = (&world.base, world.from());
    let copy_of = |whose: &Path| json!({"format": 1, "from": whose}).to_string();
    for (name, whole) in [("copied/whole", true), ("copied/half", false)] {
        put(&base.join(name).join(MARK), &copy_of(&another.from()));
        put(&base.join(name).join("raw/baostock/day.parquet"), "downloaded");
        if whole {
            for path in ["manifest.json", "versions/1.json"] {
                put(
                    &base.join(name).join(path),
                    &fs::read_to_string(from.join(path)).unwrap(),
                );
            }
        }
    }
    put(&base.join("notes/notes.txt"), "mine");
    put(&base.join("python/manifest.json"), r#"{"tables": {}}"#);
    put(&base.join("file"), "a file");
    let app = Context {
        protected_dirs: vec![base.join("app")],
        ..world.open()
    };
    let whose = shown(&another.from());
    let cases = [
        (from.join("inside"), "inside", vec![]),
        (base.to_path_buf(), "inside", vec![]),
        (base.join("notes"), "not_empty", vec![]),
        (base.join("file"), "not_empty", vec![]),
        (another.from(), "not_empty", vec!["2026-12-11", "直接改用"]),
        (
            base.join("copied/whole"),
            "not_empty",
            vec![whose.as_str(), "2026-12-11", "直接改用"],
        ),
        (
            base.join("copied/half"),
            "not_empty",
            vec![whose.as_str(), "没有做完", "自己删掉"],
        ),
        (base.join("python"), "not_empty", vec!["Python"]),
        (base.join("app/data"), "inside_app_folder", vec![]),
    ];
    let before = files(base);
    for (to, expected, says) in cases {
        for mode in ["move", "copy"] {
            let refused = call_in(&app, "data_relocate", json!({"to": to, "mode": mode})).unwrap_err();
            assert_eq!(code(&refused), expected, "{to:?}");
            let hint = refused["detail"][0]["hint"].as_str().unwrap_or_default();
            says.iter()
                .for_each(|part| assert!(hint.contains(part), "{to:?}: {hint}"));
        }
    }
    assert_eq!((files(base), world.home(&app)), (before, from));
}

#[test]
fn only_the_app_s_own_data_is_moved() {
    let world = World::new("no-data");
    let app = world.open();
    put(&world.base.join("notes/notes.txt"), "mine");
    put(
        &world.base.join("python/manifest.json"),
        r#"{"version": 1, "tables": {}}"#,
    );
    for (home, refused) in [
        ("missing", "no_store"),
        ("notes", "no_store"),
        ("python", "python_data_root"),
    ] {
        put(&world.settings(), &json!({"home": world.base.join(home)}).to_string());
        assert_eq!(code(&world.go(&app, How::Renamed).unwrap_err()), refused, "{home}");
        assert!(!world.to().exists(), "{home}");
    }
}

/// The copy is the same, damage and all.
#[test]
fn damaged_data_goes_as_it_is() {
    for how in HOWS {
        let world = World::new("damaged");
        put(&world.from().join("manifest.json"), "{");
        let whole = files(&world.from());
        let app = world.open();
        world.go(&app, how).unwrap();
        assert_eq!(files(&world.to()), whole, "{how:?}");
        assert_eq!(
            call_in(&app, "setup_status", json!({})).unwrap()["home"],
            json!(world.to())
        );
    }
}

#[cfg(unix)]
#[test]
fn a_file_that_does_not_read_or_a_link_stops_it_and_is_named() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let world = World::new("closed");
    let app = world.open();
    let refused = |how, expected: &str, path: &Path| {
        let refused = world.go(&app, how).unwrap_err();
        assert_eq!(code(&refused), expected);
        let hint = refused["detail"][0]["hint"].as_str().unwrap();
        assert!(hint.contains(&*path.to_string_lossy()), "{hint}");
        assert!(files(&world.to()).is_empty());
    };
    let file = world.from().join("raw/baostock/day.parquet");
    let may_read = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    may_read(0o000);
    if fs::read(&file).is_err() {
        refused(How::Copied, "no_access", &file); // else it is root who runs this
    }
    may_read(0o644);
    let link = world.from().join("raw/linked");
    symlink(&*world.base, &link).unwrap();
    refused(How::Copied, "outside_data_root", &link);
    fs::remove_file(&link).unwrap();
    let real = world.base.join("real");
    fs::rename(world.from(), &real).unwrap();
    symlink(&real, world.from()).unwrap();
    refused(How::Renamed, "outside_data_root", &world.from());
    world.go(&app, How::Copied).unwrap();
    assert_eq!(world.home(&app), world.to());
}

/// By an argument or the environment: the next start would name the old place again.
#[test]
fn data_named_by_the_caller_stays() {
    let world = World::new("named");
    let app = Context {
        home: Some(world.from()),
        ..world.open_with(find)
    };
    let request = world.request(How::Renamed);
    let started = json!({"kind": "data_relocate", "request": request});
    for (name, request) in [("data_relocate", request.clone()), ("jobs_start", started)] {
        assert_eq!(
            code(&call_in(&app, name, request).unwrap_err()),
            "home_is_given",
            "{name}"
        );
    }
    assert_eq!(world.home(&app), world.from());
    ended(&app, queued(&app, "data_update")); // any other job is started
}

#[test]
fn it_waits_for_no_job_where_it_runs_as_none() {
    let world = World::new("busy");
    let app = world.open_with(find);
    let builds = queued(&app, "data_build");
    assert_eq!(code(&world.go(&app, How::Copied).unwrap_err()), "store_busy");
    call_in(&app, "jobs_cancel", json!({"id": builds})).unwrap();
    ended(&app, builds);
    world.go(&app, How::Copied).unwrap();
}

/// A copy at world.to() that was cut short before the settings, whole or not.
fn left_by_a_cut(world: &World, whole: bool) {
    let app = world.open();
    world.request(How::Moved); // makes the mark
    if whole {
        for (path, bytes) in &world.whole {
            put(&world.to().join(path), bytes);
        }
    }
    assert_eq!(world.home(&app), world.from());
}

#[test]
fn a_copy_that_was_never_used_is_told_from_other_data_and_only_a_whole_one_can_be_chosen() {
    for whole in [false, true] {
        let world = World::new("told");
        left_by_a_cut(&world, whole);
        put(&world.to().join("raw/copied"), "12345");
        let app = world.open();
        let look = || call_in(&app, "folder_check", json!({"path": world.to()})).unwrap();
        let before = every_file(&world.base);
        let found = look();
        assert_eq!(every_file(&world.base), before, "looking writes nothing, nor any lock");
        assert_eq!(
            (&found["kind"], &found["copy"]),
            (
                &json!("unused_copy"),
                &json!({"from": world.from(), "of_current": true, "whole": whole})
            )
        );
        assert_eq!(found["why"].is_null(), whole);
        assert_eq!(found.get("last_day"), whole.then_some(&json!("2026-12-11")));
        let bytes: usize = if whole {
            world.whole.values().map(Vec::len).sum()
        } else {
            0
        };
        assert!(found["data_bytes"].as_u64().unwrap() >= 5 + bytes as u64, "{found}");
        let chosen = call_in(&app, "data_use_home", json!({"path": world.to()}));
        if whole {
            chosen.unwrap();
            let used = look();
            assert_eq!((&used["kind"], used.get("copy")), (&json!("app_data"), None));
            assert_eq!(used["last_day"], "2026-12-11");
            assert!(call_in(&app, "setup_status", json!({})).unwrap()["home"] == json!(world.to()));
            continue;
        }
        let refused = chosen.unwrap_err();
        assert_eq!(
            (code(&refused), &refused["detail"][0]["hint"]),
            ("data_root_incomplete", &found["why"])
        );
        assert_eq!(world.home(&app), world.from());
    }
}

/// Else a page would offer to go on with it, and data_relocate refuse that.
#[test]
fn a_copy_of_other_data_than_that_in_use_is_told_from_one_of_this() {
    let (world, other) = (World::new("copy-here"), World::new("copy-other"));
    left_by_a_cut(&other, true);
    let app = world.open();
    let found = call_in(&app, "folder_check", json!({"path": other.to()})).unwrap();
    assert_eq!(
        found["copy"],
        json!({"from": other.from(), "of_current": false, "whole": true})
    );
}

/// Whichever way the folder is opened, here as --home and $WEQUANT_HOME name it.
#[test]
fn what_is_saved_in_a_copy_is_never_copied_over() {
    let pool = json!({"name": "mine", "codes": ["600000.SH"]});
    for (name, request) in [("settings_update", json!({"runs_limit_gb": 9.0})), ("pools_save", pool)] {
        for whole in [false, true] {
            let world = World::new("saved-there");
            left_by_a_cut(&world, whole);
            let there = Context {
                home: Some(world.to()),
                ..world.open()
            };
            call_in(&there, "storage_usage", json!({})).ok();
            assert!(world.to().join(MARK).exists(), "it was only read");
            call_in(&there, name, request.clone()).unwrap();
            let saved = files(&world.to());
            let refused = world.go(&world.open(), How::Renamed).unwrap_err();
            assert_eq!(
                (code(&refused), files(&world.to())),
                ("not_empty", saved),
                "{name} {whole}"
            );
        }
    }
}

#[test]
fn nothing_is_saved_where_another_wequant_is_copying_to() {
    let world = World::new("copying");
    left_by_a_cut(&world, false);
    let there = Context {
        home: Some(world.to()),
        ..world.open()
    };
    let copies = fs::File::create(world.to().join(".lock")).unwrap();
    copies.lock().unwrap();
    let refused = call_in(&there, "settings_update", json!({"runs_limit_gb": 9.0})).unwrap_err();
    assert_eq!(code(&refused), "store_busy");
    assert!(world.to().join(MARK).exists() && !world.to().join("settings.json").exists());
}

/// The records of two runs, in a folder of their own.
fn two_runs() -> (Folder, [PathBuf; 2]) {
    let home = folder("relocate-two-runs");
    market("2026-01-05", 5, 2, 1).write(&home);
    let context = Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    };
    for cash in [10_000.0, 20_000.0] {
        let factor = json!({"name": "price", "expr": "close"});
        let asked = json!({"strategy": {"factors": [factor], "top_n": 1}, "cash": cash});
        call_in(&context, "backtest", asked).unwrap();
    }
    let runs = fs::read_dir(home.join("runs")).unwrap();
    let mut runs: Vec<PathBuf> = runs.map(|run| run.unwrap().path()).collect();
    runs.sort();
    (home, runs.try_into().unwrap())
}

/// How the user saves something: of each operation that does, one request. The first run is archived, the second not.
fn saving(name: &str, [run, other]: &[PathBuf; 2]) -> Value {
    let id = run.file_stem().unwrap().to_str().unwrap();
    match name {
        "backtest" => json!({"strategy": {"factors": [{"name": "price", "expr": "close"}], "top_n": 1}}),
        "strategy_save" => json!({"strategy": {"max_weight": 0.5}, "id": "s1"}),
        "strategy_archive" => json!({"id": "s1"}),
        "strategy_import" => json!({"text": r#"{"max_weight": 0.4}"#, "file_name": "a.json"}),
        "pools_save" => json!({"name": "mine", "codes": ["600000.SH"]}),
        "pools_delete" => json!({"id": "p-0000aaaa"}),
        "pools_import" => json!({"name": "mine", "text": "600000"}),
        "settings_update" => json!({"runs_limit_gb": 9.0}),
        "runs_pin" | "runs_delete" => json!({"id": id}),
        "runs_rename" => json!({"id": id, "name": "mine"}),
        "runs_import" => json!({"path": other}),
        "storage_cleanup" => json!({}),
        _ => panic!("{name}: give a request for it here"),
    }
}

/// Another WeQuant has copied the data and names the new place, where it may still copy over what is saved.
#[test]
fn what_is_saved_goes_to_the_place_that_was_asked_whether_it_may() {
    for name in SAVES {
        let mut world = World::new("asked");
        if name == "backtest" {
            fs::remove_dir_all(world.from().join("versions")).unwrap();
            fs::remove_file(world.from().join("manifest.json")).unwrap();
            market("2026-01-05", 5, 2, 1).write(&world.from());
        }
        call_in(&world.open(), "strategy_save", json!({"strategy": {}, "id": "s1"})).unwrap();
        let pool = json!({"format": 1, "id": "p-0000aaaa", "name": "old", "codes": ["600000.SH"],
            "created_at": "2026-01-01T00:00:00+00:00", "modified_at": "2026-01-01T00:00:00+00:00"});
        put(&world.from().join("pools/p-0000aaaa.json"), &pool.to_string());
        put(&world.from().join("settings.json"), r#"{"runs_limit_gb": 1e-9}"#); // which a clean-up removes the run by
        let (_theirs, runs) = two_runs();
        fs::create_dir_all(world.from().join("runs")).unwrap();
        fs::copy(&runs[0], world.from().join("runs").join(runs[0].file_name().unwrap())).unwrap();
        world.whole = files(&world.from());
        left_by_a_cut(&world, true);
        let app = world.open();
        let listed = vec![("600000.SH".to_string(), None)];
        *app.jobs.as_ref().unwrap().listing.0.lock().unwrap() =
            Some((wq_data::update::today(update::now(&app)), listed));
        let before = [world.from(), world.to()].map(|root| files(&root));
        let (settings, to) = (world.settings(), shown(&world.to()));
        MEANWHILE.set(Some(Box::new(move || settings::use_home(&settings, &to).unwrap())));
        let saved = call_in(&app, name, saving(name, &runs));
        MEANWHILE.set(None);
        assert!(saved.is_ok(), "{name}: {saved:?}");
        assert!(files(&world.from()) != before[0], "{name}");
        assert!(files(&world.to()) == before[1], "{name}");
    }
}
