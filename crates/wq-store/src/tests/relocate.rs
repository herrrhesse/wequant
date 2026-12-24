//! Moving and copying a data directory: whatever happens, one place is whole and is the one in use.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::time::Duration;

use super::*;
use serde_json::json;

use crate::WriteLock;
use crate::relocate::{Host, MARK, Obstacle, Relocated, Step, in_use, obstacle, relocate, size, whereabouts};

thread_local! {
    /// How many more steps the thread takes before the power goes.
    static STEPS: Cell<Option<usize>> = const { Cell::new(None) };
    /// What another does at every step of the thread.
    static MEANWHILE: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

pub(crate) fn cut() {
    MEANWHILE.with_borrow_mut(|other| other.iter_mut().for_each(|act| act()));
    match STEPS.get() {
        None => {}
        Some(0) => resume_unwind(Box::new("the power is gone")),
        Some(left) => STEPS.set(Some(left - 1)),
    }
}

/// The files of a data directory as the tests need them: some of each kind, and two the user put there.
const FILES: [(&str, &str); 11] = [
    ("manifest.json", "manifest"),
    ("versions/2.json", "version"),
    ("axis/codes.0.bin", "codes"),
    ("grid/close/2025.0.bin", "prices"),
    ("raw/baostock/k/a.bsr", "answer"),
    ("trading_days.json", "days"),
    ("strategies/s-1/meta.json", "name"),
    ("strategies/s-1/1.json", "strategy"),
    ("settings.json", "limit"),
    ("我的/笔记.txt", "notes"),
    ("tmp/keep.txt", "kept"),
];
/// Locks, half-written files and the mark, as one that could not be removed.
const PASSING: [&str; 7] = [
    MARK,
    ".settings.lock",
    "readers/2.lock",
    "tmp/12-0-34.tmp",
    "raw/baostock/tmp/a.bsr.12.0.tmp",
    "strategies/s-1/.lock",
    "strategies/s-1/.wequant-1.tmp",
];

type Files = BTreeMap<String, String>;
type On<'a> = Box<dyn FnMut(Step) -> bool + 'a>;

/// The App: its settings name the place in use, or a switch under way.
struct App<'a> {
    settings: PathBuf,
    from: PathBuf,
    to: PathBuf,
    on: On<'a>,
    /// The bytes it was asked to have room for, and whether it has.
    asked: Vec<u64>,
    room: bool,
    /// Done after last, told what that answered, before the new place is in use; an error is the settings'.
    meanwhile: Box<dyn FnMut(bool) -> crate::Result<()> + 'a>,
}

impl Host for App<'_> {
    fn has_room(&mut self, bytes: u64) -> bool {
        self.asked.push(bytes);
        self.room
    }

    fn going_on(&mut self, step: Step) -> bool {
        (self.on)(step)
    }

    fn switch(&mut self, last: &mut dyn FnMut() -> crate::Result<bool>) -> crate::Result<bool> {
        self.note(Some(&self.to));
        let done = last();
        let done = done.and_then(|done| (self.meanwhile)(done).map(|()| done));
        match done {
            Ok(true) => fs::write(&self.settings, json!([self.to]).to_string()).unwrap(),
            _ => self.note(None),
        }
        cut();
        done
    }
}

impl App<'_> {
    fn note(&self, to: Option<&Path>) {
        let places: Vec<&Path> = [Some(self.from.as_path()), to].into_iter().flatten().collect();
        fs::write(&self.settings, json!(places).to_string()).unwrap();
        cut();
    }
}

struct World {
    dir: TempDir,
}

impl World {
    fn new(name: &str) -> World {
        let world = World {
            dir: TempDir::new(&format!("relocate-{name}")),
        };
        for (path, text) in FILES {
            put(&world.from().join(path), text);
        }
        for path in PASSING {
            put(&world.from().join(path), "passing");
        }
        fs::write(world.dir.path().join("settings"), json!([world.from()]).to_string()).unwrap();
        world
    }

    fn from(&self) -> PathBuf {
        self.dir.path().join("old")
    }

    /// Two folders below what is there.
    fn to(&self) -> PathBuf {
        self.dir.path().join("disk/new")
    }

    fn app<'a>(&self, on: On<'a>) -> App<'a> {
        App {
            settings: self.dir.path().join("settings"),
            from: self.from(),
            to: self.to(),
            on,
            asked: Vec::new(),
            room: true,
            meanwhile: Box::new(|_| Ok(())),
        }
    }

    fn go(&self, how: How) -> crate::Result<Relocated> {
        self.go_with(how, self.app(Box::new(|_| true)))
    }

    fn go_with(&self, how: How, mut app: App) -> crate::Result<Relocated> {
        self.go_by(how, &mut app)
    }

    fn go_by(&self, how: How, app: &mut App) -> crate::Result<Relocated> {
        REFUSED.set((how == How::MoveByCopy).then_some(("new", false)));
        let done = relocate(&self.from(), &self.to(), how != How::Copy, app);
        REFUSED.set(None);
        done
    }

    /// The place in use once the App is opened again.
    fn in_use(&self) -> PathBuf {
        let text = fs::read(self.dir.path().join("settings")).unwrap();
        let places: Vec<PathBuf> = serde_json::from_slice(&text).unwrap();
        match &places[..] {
            [from, to] => whereabouts(from, to).into(),
            _ => places[0].clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Copy,
    Move,
    /// The system does not give the folder another place: it is on another disk.
    MoveByCopy,
}

const EVERY_WAY: [How; 3] = [How::Copy, How::Move, How::MoveByCopy];

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Every file of root but the passing ones, with its text.
fn held(root: &Path) -> Files {
    let mut files: Files = files_of(root)
        .into_iter()
        .map(|(path, bytes)| {
            (
                crate::clean::relative(Path::new(""), &path),
                String::from_utf8(bytes).unwrap(),
            )
        })
        .collect();
    files.retain(|path, _| path != ".lock" && !PASSING.contains(&path.as_str()));
    files
}

fn whole() -> Files {
    FILES.map(|(path, text)| (path.to_string(), text.to_string())).into()
}

/// Ends with the power going after so many steps; None where it was done before.
fn cut_after(steps: usize, work: impl FnOnce() -> crate::Result<Relocated>) -> Option<Relocated> {
    STEPS.set(Some(steps));
    let done = catch_unwind(AssertUnwindSafe(work));
    STEPS.set(None);
    REFUSED.set(None);
    done.ok().map(crate::Result::unwrap)
}

#[test]
fn the_data_is_at_the_new_place_whole_and_a_move_leaves_nothing() {
    for how in EVERY_WAY {
        let world = World::new("whole");
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let notes = "我的/笔记.txt";
        let file = fs::OpenOptions::new()
            .write(true)
            .open(world.from().join(notes))
            .unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        let mine = "readers/notes.txt"; // no reader's lock
        put(&world.from().join(mine), "");
        let mut before = files_of(&world.from());
        before.remove(Path::new(MARK));
        let done = world.go(how).unwrap();
        assert_eq!(held(&world.to()), whole(), "{how:?}");
        assert!(world.to().join(mine).exists());
        assert_eq!(world.in_use(), world.to());
        assert_eq!(fs::metadata(world.to().join(notes)).unwrap().modified().unwrap(), old);
        assert_eq!(done.renamed, how == How::Move);
        assert_eq!(
            (done.files, done.bytes),
            (FILES.len() + 1, FILES.map(|(_, text)| text.len() as u64).iter().sum())
        );
        assert_eq!(done.left_behind, [] as [PathBuf; 0]);
        assert_eq!(world.from().exists(), how == How::Copy);
        if how == How::Copy {
            let mut after = files_of(&world.from());
            after.remove(Path::new(".lock"));
            assert_eq!(after, before);
        }
        if how != How::Move {
            assert!(PASSING.iter().all(|path| !world.to().join(path).exists()), "{how:?}");
        }
    }
}

/// Cut after every step there is, the App opened again and the same asked for once more.
#[test]
fn cut_short_anywhere_one_place_is_whole_and_in_use_and_doing_it_again_ends_it() {
    for how in EVERY_WAY {
        for empty in [false, true] {
            let mut steps = 0;
            loop {
                let world = World::new("cut");
                if empty {
                    fs::create_dir_all(world.to()).unwrap();
                }
                let at = format!("{how:?} after {steps} steps, into an empty folder: {empty}");
                if cut_after(steps, || world.go(how)).is_some() {
                    break;
                }
                let (from, to) = (world.from(), world.to());
                assert_eq!(held(&world.in_use()), whole(), "{at}");
                if from.join("manifest.json").exists() {
                    assert_eq!(held(&from), whole(), "deleted in part, and still looks whole: {at}");
                }
                if world.in_use() == from {
                    world.go(how).unwrap();
                    assert_eq!((world.in_use(), held(&to)), (to, whole()), "{at}");
                }
                steps += 1;
            }
            // a rename: noted, before and after it, and in use
            let least = if how == How::Move { 4 } else { 2 * FILES.len() };
            assert!(steps >= least, "{how:?}: {steps}");
        }
    }
}

/// And cut short while the copy is taken back.
#[test]
fn a_copy_that_is_stopped_leaves_both_places_as_they_were() {
    for empty in [false, true] {
        let mut pieces = 0;
        loop {
            let world = World::new("stopped");
            if empty {
                fs::create_dir_all(world.to()).unwrap();
            }
            let mut left = pieces;
            let on = |_| {
                left -= 1;
                left >= 0
            };
            match world.go_with(How::MoveByCopy, world.app(Box::new(on))) {
                Ok(_) => break,
                Err(error) => assert!(matches!(error, Error::Stopped), "{error}"),
            }
            assert_eq!(held(&world.from()), whole());
            assert_eq!(world.in_use(), world.from());
            assert_eq!(world.to().exists(), empty, "{pieces}");
            assert_eq!(world.dir.path().join("disk").exists(), empty);
            assert!(!empty || fs::read_dir(world.to()).unwrap().next().is_none(), "{pieces}");
            pieces += 1;
        }
        assert!(pieces > 2 * FILES.len() as i32, "{pieces}");
    }
}

#[test]
fn a_copy_cut_short_while_it_is_taken_back_goes_on() {
    for stopped in [false, true] {
        for steps in 0.. {
            let world = World::new("taken-back-cut");
            let mut copied = 0;
            let mut app = world.app(Box::new(|_| {
                copied += 1;
                !stopped || copied < 5
            }));
            app.meanwhile = Box::new(|_| Err(Error::Invalid("the settings cannot be written".into())));
            STEPS.set(Some(steps));
            let ended = catch_unwind(AssertUnwindSafe(|| world.go_by(How::Copy, &mut app)));
            STEPS.set(None);
            if ended.is_ok() {
                assert!(steps > 5);
                break;
            }
            assert_eq!((held(&world.from()), world.in_use()), (whole(), world.from()));
            world.go(How::Copy).unwrap();
            assert_eq!(held(&world.to()), whole(), "{steps}");
        }
    }
}

/// Cut short after its manifest.json and before the settings.
fn whole_and_never_used() -> World {
    let mut copies = (SOME..).map(|steps| {
        let world = World::new("never-used");
        assert!(cut_after(steps, || world.go(How::Copy)).is_none());
        world
    });
    let world = copies.find(|world| world.to().join("manifest.json").exists()).unwrap();
    assert_eq!(world.in_use(), world.from());
    world
}

/// So it can be used as it is, whatever happens to a copy that goes over an earlier one.
#[test]
fn a_copy_that_has_its_manifest_is_whole() {
    let newer = [
        ("versions/2.json", "newer version"),
        ("manifest.json", "newer manifest"),
    ];
    let mut now = whole();
    now.extend(newer.map(|(path, text)| (path.to_string(), text.to_string())));
    for fails in [false, true] {
        for steps in 0.. {
            let world = whole_and_never_used();
            newer
                .iter()
                .for_each(|(path, text)| put(&world.from().join(path), text));
            let mut app = world.app(Box::new(|_| true));
            if fails {
                app.meanwhile = Box::new(|_| Err(Error::Invalid("the settings cannot be written".into())));
            }
            STEPS.set(Some(steps));
            let ended = catch_unwind(AssertUnwindSafe(|| world.go_by(How::Copy, &mut app)));
            STEPS.set(None);
            let there = held(&world.to());
            if there.contains_key("manifest.json") {
                assert!(there == whole() || there == now, "{steps}: {there:?}");
            }
            if ended.is_ok() {
                break;
            }
        }
    }
}

/// At every step once the new place is in use: a strategy as long as the one that was copied and of the same time, as
/// a coarse clock has it, and a new one.
#[test]
fn what_is_saved_at_the_old_place_while_it_is_deleted_is_never_lost() {
    let saved = [
        ("strategies/s-1/1.json", "STRATEGY"),
        ("strategies/s-9/1.json", "a new one"),
    ];
    for step in 0.. {
        let world = World::new("saved-late");
        let (from, settings) = (world.from(), world.dir.path().join("settings"));
        let time = fs::metadata(from.join(saved[0].0)).unwrap().modified().unwrap();
        let in_use = json!([world.to()]).to_string();
        let (steps, old) = (Rc::new(Cell::new(0)), from.clone());
        let taken = steps.clone();
        MEANWHILE.set(Some(Box::new(move || {
            if fs::read_to_string(&settings).unwrap() != in_use {
                return;
            }
            if taken.replace(taken.get() + 1) == step {
                saved.iter().for_each(|(path, text)| put(&old.join(path), text));
                let file = fs::OpenOptions::new().write(true).open(old.join(saved[0].0)).unwrap();
                file.set_modified(time).unwrap();
            }
        })));
        let done = world.go(How::MoveByCopy).unwrap();
        MEANWHILE.set(None);
        if steps.get() <= step {
            assert!(step > FILES.len(), "every file was deleted: {step}");
            break;
        }
        for (path, text) in saved {
            let (old, new) = (from.join(path), world.to().join(path));
            let left = done.left_behind.contains(&old) && fs::read_to_string(old).unwrap() == text;
            assert!(
                left || fs::read_to_string(new).unwrap() == text,
                "{path} at step {step}"
            );
        }
    }
}

/// The folder is no data directory any more, then nothing is there that another program saves over.
#[test]
fn of_the_old_files_the_manifest_goes_first_and_what_is_saved_next() {
    let world = World::new("order");
    let (from, gone) = (world.from(), Rc::new(RefCell::new(Vec::new())));
    let seen = gone.clone();
    MEANWHILE.set(Some(Box::new(move || {
        for (path, _) in FILES {
            if !from.join(path).exists() && !seen.borrow().contains(&path) {
                seen.borrow_mut().push(path);
            }
        }
    })));
    world.go(How::MoveByCopy).unwrap();
    MEANWHILE.set(None);
    let gone = gone.borrow();
    assert_eq!(gone[0], "manifest.json");
    let saved = ["settings.json", "strategies/s-1/1.json", "strategies/s-1/meta.json"];
    assert_eq!(BTreeSet::from_iter(&gone[1..4]), BTreeSet::from_iter(&saved));
    assert_eq!(gone.len(), FILES.len());
}

/// Everyone would have to wait for it.
#[test]
fn a_move_that_goes_on_with_a_copy_does_not_try_a_new_name() {
    let world = World::new("no-name");
    assert!(cut_after(SOME, || world.go(How::Copy)).is_none());
    let mut answers = Vec::new();
    let mut app = world.app(Box::new(|_| true));
    app.meanwhile = Box::new(|done| {
        answers.push(done);
        Ok(())
    });
    world.go_with(How::Move, app).unwrap();
    assert_eq!(answers, [true], "once, for the copy");
}

/// Its own files, by which it knows them.
#[test]
fn a_copy_taken_back_leaves_nothing_that_was_deleted_at_the_old_place() {
    let world = World::new("taken-back-deleted");
    let notes = world.from().join("我的/笔记.txt");
    let on = |step| {
        let copied = matches!(step, Step::Compared(_));
        if copied {
            fs::remove_file(&notes).unwrap();
        }
        !copied
    };
    world.go_with(How::Copy, world.app(Box::new(on))).unwrap_err();
    assert!(!world.to().exists());
}

/// Of a file that is copied already, of one still to come, of those saved without the write lock, and the user's own.
#[test]
fn what_changes_during_the_copy_is_copied_as_it_is_at_the_switch() {
    let world = World::new("changes");
    let from = world.from();
    put(&from.join("我的/旧.txt"), "an old note");
    let (mut begun, mut changed) = (false, false);
    let on = |step| {
        if !begun {
            begun = true;
            fs::remove_file(from.join("raw/baostock/k/a.bsr")).unwrap(); // not copied yet
        }
        if matches!(step, Step::Compared(_)) && !changed {
            changed = true;
            put(&from.join("strategies/s-1/1.json"), "newer strategy");
            put(&from.join("strategies/s-2/1.json"), "new strategy");
            put(&from.join("我的/笔记.txt"), "NOTES");
            put(&from.join("raw/baostock/k/b.bsr"), "answer b");
            fs::remove_file(from.join("trading_days.json")).unwrap();
            fs::remove_file(from.join("我的/旧.txt")).unwrap();
        }
        true
    };
    let done = world.go_with(How::MoveByCopy, world.app(Box::new(on))).unwrap();
    let expected = [
        ("strategies/s-1/1.json", Some("newer strategy")),
        ("strategies/s-2/1.json", Some("new strategy")),
        ("我的/笔记.txt", Some("NOTES")),
        ("raw/baostock/k/b.bsr", Some("answer b")),
        ("raw/baostock/k/a.bsr", None),
        ("trading_days.json", None),
    ];
    let mut files = whole();
    for (path, text) in expected {
        files.remove(path);
        files.extend(text.map(|text| (path.to_string(), text.to_string())));
    }
    assert_eq!(held(&world.to()), files);
    assert_eq!(done.left_behind, [] as [PathBuf; 0]);
}

/// By another WeQuant that still has the old place open: it comes along, unless the same was saved at the new place.
#[test]
fn what_is_saved_at_the_old_place_during_the_switch_is_never_lost() {
    let world = World::new("late");
    let (from, to) = (world.from(), world.to());
    let mut app = world.app(Box::new(|_| true));
    app.meanwhile = Box::new(|copied| {
        if !copied {
            return Ok(()); // the name was refused
        }
        put(&from.join("strategies/s-1/1.json"), "saved late");
        put(&from.join("strategies/s-3/1.json"), "new and late");
        put(&from.join("settings.json"), "late limit");
        put(&to.join("settings.json"), "limit at the new place");
        put(&from.join("pools/p-1.json"), "late pool");
        put(&to.join("pools/p-1.json"), "pool at the new place");
        put(&from.join("我的/笔记.txt"), "late notes");
        Ok(())
    });
    let done = world.go_with(How::MoveByCopy, app).unwrap();
    let there = held(&to);
    assert_eq!(there["strategies/s-1/1.json"], "saved late");
    assert_eq!(there["strategies/s-3/1.json"], "new and late");
    assert_eq!(there["settings.json"], "limit at the new place");
    assert_eq!(there["pools/p-1.json"], "pool at the new place");
    let mut left = done.left_behind;
    left.sort();
    let kept = ["pools/p-1.json", "settings.json", "我的/笔记.txt"];
    assert_eq!(left, kept.map(|path| from.join(path)));
    assert_eq!(fs::read_to_string(from.join("我的/笔记.txt")).unwrap(), "late notes");
}

#[test]
fn a_switch_that_fails_leaves_the_old_place_whole_and_in_use() {
    for how in EVERY_WAY {
        let world = World::new("settings");
        let mut app = world.app(Box::new(|_| true));
        app.meanwhile = Box::new(|_| Err(Error::Invalid("the settings cannot be written".into())));
        world.go_with(how, app).unwrap_err();
        assert_eq!(held(&world.from()), whole(), "{how:?}");
        assert_eq!(world.in_use(), world.from());
        assert!(!world.to().exists(), "{how:?}");
        fs::create_dir_all(world.to()).unwrap();
        let mut app = world.app(Box::new(|_| true));
        app.meanwhile = Box::new(|_| Err(Error::Invalid("the settings cannot be written".into())));
        world.go_with(how, app).unwrap_err();
        assert!(
            world.to().exists() && !world.to().join("manifest.json").exists(),
            "{how:?}"
        );
    }
}

#[test]
fn how_far_a_copy_is_only_grows_and_never_passes_its_size() {
    let world = World::new("progress");
    let mut steps = Vec::new();
    world
        .go_with(
            How::Copy,
            world.app(Box::new(|step| {
                steps.push(step);
                true
            })),
        )
        .unwrap();
    let copied: Vec<u64> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Copied(n) => Some(*n),
            _ => None,
        })
        .collect();
    let compared: Vec<u64> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Compared(n) => Some(*n),
            _ => None,
        })
        .collect();
    let late = ["manifest", "name", "strategy", "limit"]
        .map(str::len)
        .iter()
        .sum::<usize>() as u64; // at the switch
    let (_, bytes) = size(&world.from()).unwrap();
    for so_far in [copied, compared] {
        assert!(so_far.is_sorted(), "{so_far:?}");
        assert_eq!(so_far.last(), Some(&(bytes - late)));
    }
}

#[test]
fn a_file_that_cannot_be_read_stops_the_copy_by_its_name() {
    for name in ["axis/codes.0.bin", "strategies/s-1/1.json"] {
        let world = World::new("unreadable");
        let closed = world.from().join(name);
        let held_by_another = NotNow::hold(closed.clone());
        let done = world.go(How::MoveByCopy);
        let readable = fs::read(&closed).is_ok(); // by root, whatever its mode
        drop(held_by_another);
        if readable {
            return;
        }
        let error = done.unwrap_err();
        assert_eq!(error.path(), Some(closed.as_path()), "{error}");
        assert_eq!((held(&world.from()), world.in_use()), (whole(), world.from()));
        assert!(!world.to().exists());
    }
}

/// As on a disk that is full by then: the mark that is there stays until the rest is gone.
#[test]
fn a_copy_is_taken_back_where_nothing_can_be_written_any_more() {
    let world = World::new("full");
    let mut left = 5;
    let on = |_| {
        left -= 1;
        if left == 0 {
            REFUSED.set(Some((MARK, false)));
        }
        left > 0
    };
    let stopped = world.go_with(How::MoveByCopy, world.app(Box::new(on)));
    assert!(matches!(stopped, Err(Error::Stopped)), "{stopped:?}");
    assert!(!world.to().exists());
}

#[test]
fn room_is_asked_for_what_is_not_there_yet_and_not_for_a_new_name() {
    let every = FILES.map(|(_, text)| text.len() as u64).iter().sum::<u64>();
    for (how, expected) in [
        (How::Copy, vec![every]),
        (How::MoveByCopy, vec![every]),
        (How::Move, vec![]),
    ] {
        let world = World::new("room");
        let mut app = world.app(Box::new(|_| true));
        world.go_by(how, &mut app).unwrap();
        assert_eq!(app.asked, expected, "{how:?}");
    }

    let world = World::new("room-goes-on");
    let there: u64 = half_made(&world)
        .iter()
        .map(|path| fs::metadata(path).unwrap().len())
        .sum();
    let mut app = world.app(Box::new(|_| true));
    app.room = false;
    assert!(matches!(world.go_by(How::Copy, &mut app), Err(Error::Stopped)));
    assert_eq!(app.asked, [every - there]);
    assert_eq!(held(&world.to()), Files::new());
}

/// As a network drive may do.
#[test]
fn a_new_name_that_is_reported_as_refused_and_was_given_is_a_move() {
    let world = World::new("reported");
    REFUSED.set(Some(("new", true)));
    let done = relocate(&world.from(), &world.to(), true, &mut world.app(Box::new(|_| true)));
    REFUSED.set(None);
    assert!(done.unwrap().renamed);
    assert_eq!((held(&world.to()), world.in_use()), (whole(), world.to()));
}

/// The old disk is not there when the App starts again: neither what was copied nor an empty folder is data to use.
#[test]
fn only_whole_data_is_used_where_the_old_place_is_not_there() {
    for how in [How::Move, How::MoveByCopy] {
        for steps in 0.. {
            let world = World::new("unplugged");
            fs::create_dir_all(world.to()).unwrap();
            if cut_after(steps, || world.go(how)).is_some() {
                break;
            }
            if world.in_use() == world.from() {
                fs::rename(world.from(), world.dir.path().join("unplugged")).unwrap();
                let used = world.in_use();
                if used == world.to() {
                    assert_eq!(held(&used), whole(), "{how:?} {steps}");
                }
            }
        }
    }
}

#[test]
fn a_folder_that_someone_else_fills_before_the_copy_begins_is_left_alone() {
    let world = World::new("filled");
    let theirs = world.to().join("manifest.json");
    let mut app = world.app(Box::new(|_| true));
    app.meanwhile = Box::new(|copied| {
        assert!(!copied, "the name was refused, and nothing is copied yet");
        put(&theirs, "another's data");
        Ok(())
    });
    world.go_with(How::MoveByCopy, app).unwrap_err();
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "another's data");
    assert_eq!((held(&world.from()), world.in_use()), (whole(), world.from()));
}

/// Of what is copied first, of what is saved without the write lock, and the last.
#[test]
fn a_copy_that_is_not_the_same_is_refused_and_removed() {
    for name in ["axis/codes.0.bin", "strategies/s-1/1.json", "manifest.json"] {
        let world = World::new("differs");
        let copy = world.to().join(name);
        let spoilt = copy.clone();
        MEANWHILE.set(Some(Box::new(move || {
            if spoilt.exists() {
                fs::write(&spoilt, "SPOILT").unwrap();
            }
        })));
        let done = world.go(How::MoveByCopy);
        MEANWHILE.set(None);
        let error = done.unwrap_err();
        assert_eq!(error.path(), Some(copy.as_path()), "{error}");
        assert_eq!((held(&world.from()), world.in_use()), (whole(), world.from()));
        assert!(!world.to().exists());
    }
}

/// The steps of a copy that has made its mark and copied some of the files.
const SOME: usize = 10;

/// A half-made copy, its files marked by an old time.
fn half_made(world: &World) -> Vec<PathBuf> {
    assert!(cut_after(SOME, || world.go(How::Copy)).is_none());
    let copied = held(&world.to()).into_keys().map(|path| world.to().join(path));
    let copied: Vec<PathBuf> = copied.collect();
    for path in &copied {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .unwrap();
    }
    copied
}

#[test]
fn a_copy_that_goes_on_copies_only_what_is_not_there_whole() {
    let world = World::new("goes-on");
    let copied = half_made(&world);
    assert!(copied.len() > 2, "{copied:?}");
    fs::write(&copied[0], "CODES").unwrap(); // as long, and not the same
    world.go(How::Copy).unwrap();
    assert_eq!(held(&world.to()), whole());
    let old = |path: &PathBuf| {
        fs::metadata(path).unwrap().modified().unwrap()
            < std::time::SystemTime::now() - Duration::from_secs(1_000_000_000)
    };
    assert!(!old(&copied[0]) && copied[1..].iter().all(old));
}

#[test]
fn a_copy_that_goes_on_stops_at_the_first_no() {
    for piece in 0.. {
        let world = World::new("goes-on-stopped");
        half_made(&world);
        let mut n = 0;
        let on = |_| {
            n += 1;
            n != piece + 1
        };
        let done = world.go_with(How::Copy, world.app(Box::new(on)));
        if done.is_ok() {
            assert!(piece > FILES.len(), "{piece}");
            break;
        }
        assert!(matches!(done, Err(Error::Stopped)), "{done:?}");
    }
}

/// A strategy deleted since does not come back, and what the user has put into the half-made copy stays.
#[test]
fn a_copy_that_goes_on_has_what_the_data_has_now_and_the_user_s_own() {
    for (how, stopped) in [(How::Copy, false), (How::Copy, true), (How::Move, false)] {
        let world = World::new("goes-on-changed");
        assert!(cut_after(SOME, || world.go(How::Copy)).is_none());
        put(
            &world.to().join("strategies/s-9/1.json"),
            "copied before it was deleted",
        );
        put(&world.to().join("mine.txt"), "the user's");
        if stopped {
            put(&world.to().join("tmp/7-0-7.tmp"), "half-written by the copy cut short");
        }
        let app = world.app(Box::new(|_| !stopped));
        assert_eq!(world.go_with(how, app).is_err(), stopped);
        let mut expected = if stopped { Files::new() } else { whole() };
        expected.insert("mine.txt".into(), "the user's".into());
        assert_eq!(held(&world.to()), expected);
    }
}

#[test]
fn data_goes_only_into_a_new_or_empty_folder_or_a_copy_of_it_never_used() {
    let world = World::new("obstacles");
    let (from, base) = (world.from(), world.dir.path());
    let why = |to: &Path| obstacle(&from, to).unwrap();
    for inside in [from.clone(), from.join("deep/er"), base.into()] {
        assert_eq!(why(&inside), Some(Obstacle::Inside), "{inside:?}");
    }
    put(&base.join("full/mine.txt"), "x");
    put(&base.join("written/.lock"), "");
    put(&base.join("written/tmp/12-0-34.tmp"), "");
    let mark = |from: &Path| json!({"format": 1, "from": from}).to_string();
    put(&base.join("ours/relocating.json"), &mark(&from));
    let respelled = base.join("full/../old");
    put(&base.join("respelled/relocating.json"), &mark(&respelled));
    put(&base.join("other/relocating.json"), &mark(&base.join("elsewhere")));
    for (name, manifest) in [("whole", "never used"), ("used", "since then")] {
        put(&base.join(name).join(MARK), &mark(&from));
        put(&base.join(name).join("manifest.json"), manifest);
    }
    in_use(&base.join("used")).unwrap();
    let expected = [
        ("new/er", None),
        ("written", None),
        ("ours", None),
        ("respelled", None),
        ("full", Some(Obstacle::NotEmpty)),
        ("full/mine.txt", Some(Obstacle::NotEmpty)),
        ("other", Some(Obstacle::NotEmpty)),
        ("whole", None),
        ("used", Some(Obstacle::NotEmpty)),
    ];
    for (to, expected) in expected {
        assert_eq!(why(&base.join(to)), expected, "{to}");
    }
}

/// Not even a lock file is left in it.
#[test]
fn a_folder_that_is_refused_is_left_as_it_is() {
    let world = World::new("refused");
    let (from, base) = (world.from(), world.dir.path());
    put(&base.join("full/mine.txt"), "x");
    let every_path = || {
        let (mut found, mut folders) = (Vec::new(), vec![base.to_path_buf()]);
        while let Some(folder) = folders.pop() {
            let paths = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
            for path in paths {
                folders.extend(path.is_dir().then(|| path.clone()));
                found.push(path);
            }
        }
        found.sort();
        found
    };
    let before = every_path();
    for to in [base.join("full"), from.clone(), from.join("deep/er"), base.into()] {
        for moving in [false, true] {
            relocate(&from, &to, moving, &mut world.app(Box::new(|_| true))).unwrap_err();
            assert_eq!(every_path(), before, "{to:?}");
        }
    }
}

#[test]
fn nothing_is_moved_while_either_place_is_written() {
    for how in EVERY_WAY {
        let world = World::new("locked");
        for root in [world.from(), world.to()] {
            fs::create_dir_all(world.to()).unwrap();
            let held_by_another = WriteLock::acquire(&root, Duration::ZERO).unwrap();
            let refused = world.go(how).unwrap_err();
            assert!(
                matches!(&refused, Error::Locked { path } if path.starts_with(&root)),
                "{refused}"
            );
            drop(held_by_another);
            assert_eq!(held(&world.from()), whole());
            assert_eq!(world.in_use(), world.from());
        }
    }
}

#[cfg(unix)]
mod links {
    use super::*;
    use std::os::unix::fs::symlink;

    /// They would be copied as what they point to, or not at all.
    #[test]
    fn a_link_in_the_data_is_refused_by_its_name() {
        let world = World::new("links");
        put(&world.dir.path().join("elsewhere/a.txt"), "x");
        for target in ["elsewhere", "elsewhere/a.txt", "gone"] {
            let link = world.from().join("我的/link");
            symlink(world.dir.path().join(target), &link).unwrap();
            for refused in [size(&world.from()).map(drop), world.go(How::Copy).map(drop)] {
                assert!(
                    matches!(&refused, Err(Error::Linked { path }) if *path == link),
                    "{refused:?}"
                );
            }
            fs::remove_file(&link).unwrap();
        }
    }

    #[test]
    fn a_data_folder_that_is_a_link_is_copied_and_not_moved() {
        let world = World::new("linked-root");
        let real = world.dir.path().join("real");
        fs::rename(world.from(), &real).unwrap();
        symlink(&real, world.from()).unwrap();
        for how in [How::Move, How::MoveByCopy] {
            let refused = world.go(how);
            assert!(
                matches!(&refused, Err(Error::Linked { path }) if *path == world.from()),
                "{refused:?}"
            );
        }
        assert_eq!(
            obstacle(&world.from(), &real.join("in")).unwrap(),
            Some(Obstacle::Inside)
        );
        world.go(How::Copy).unwrap();
        assert_eq!((held(&world.to()), held(&real)), (whole(), whole()));
    }
}
