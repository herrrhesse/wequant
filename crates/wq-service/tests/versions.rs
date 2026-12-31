//! data_versions, data_version_change and data_status' rolled_back_from, on a copy of the demo market that
//! updates go on from (wq_data::fake). What a change does to the roles is tested in wq-store, tests/changes.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::market::waited;
use common::{broken_in_use, call, detail, files, folder, homes, stop_jobs};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::jobs::Queue;
use wq_source::fake::{Action, FakeServer, Fault};
use wq_store::Store;
use wq_store::date::{parse_timestamp, timestamp};

/// The evenings of the trading days after the data's last one, Wednesday 2025-12-31.
const EVENINGS: [fn() -> String; 4] = [
    || "2026-01-01T11:00:00+00:00".into(),
    || "2026-01-02T11:00:00+00:00".into(),
    || "2026-01-05T11:00:00+00:00".into(),
    || "2026-01-06T11:00:00+00:00".into(),
];

struct Demo {
    home: PathBuf,
    server: FakeServer,
    context: Context,
}

impl Demo {
    /// With so many updates, one a day: version 2 is the data's own, each update adds one.
    fn updated(times: usize, test: &str) -> Demo {
        let home = homes::demo(test);
        let settings = folder(&format!("{test}-settings")).join("settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let server = FakeServer::answering(wq_data::fake::after(&Store::open(&home).unwrap(), EVENINGS.len()).unwrap());
        let mut context = Context {
            home: Some(home.clone()),
            jobs: Some(Queue::beside(&settings)),
            settings: Some(settings),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = EVENINGS[0];
        let mut demo = Demo { home, server, context };
        (0..times).for_each(|n| demo.update(n));
        demo
    }

    /// The update of the evening n, from 0.
    fn update(&mut self, n: usize) {
        self.context.fresh.now = EVENINGS[n];
        assert_eq!(self.ask("data_update", json!({}))["status"], "updated");
    }

    fn ask(&self, operation: &str, request: Value) -> Value {
        call(&self.context, operation, &request)
    }

    fn versions(&self) -> Value {
        self.ask("data_versions", json!({}))
    }

    /// The version of a number in the list.
    fn version(&self, id: i64) -> Value {
        let list = self.versions();
        let mut all = list["versions"].as_array().unwrap().iter();
        all.find(|version| version["id"] == id).unwrap().clone()
    }

    fn asked(&self, action: &str, version: i64, dry_run: bool) -> Value {
        let state = &self.versions()["state"];
        let request = json!({"action": action, "version": version, "state": state, "dry_run": dry_run});
        self.ask("data_version_change", request)
    }

    fn change(&self, action: &str, version: i64) -> Value {
        let changed = self.asked(action, version, false);
        assert!(changed["detail"].is_null(), "{action} {version}: {changed}");
        changed
    }

    /// The numbers of the versions kept, newest first, each with its roles.
    fn roles(&self) -> Vec<(i64, Vec<String>)> {
        let list = self.versions();
        let of = |version: &Value| {
            let roles = version["roles"].as_array().unwrap().iter();
            let roles = roles.map(|role| role.as_str().unwrap().to_string());
            (version["id"].as_i64().unwrap(), roles.collect())
        };
        list["versions"].as_array().unwrap().iter().map(of).collect()
    }

    fn file(&self, path: &str) -> PathBuf {
        self.home.join(path)
    }

    fn record(&self, id: i64) -> Value {
        self.read(&format!("versions/{id}.json"))
    }

    fn manifest(&self) -> Value {
        self.read("manifest.json")
    }

    fn read(&self, path: &str) -> Value {
        serde_json::from_slice(&fs::read(self.file(path)).unwrap()).unwrap()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        stop_jobs(&self.context);
    }
}

fn ids(versions: &Value) -> Vec<i64> {
    let ids = versions.as_array().unwrap().iter();
    ids.map(|version| version["id"].as_i64().unwrap()).collect()
}

/// Of a version's data files, one no other version has.
fn own_file(demo: &Demo, id: i64) -> String {
    demo.record(id)["files"]["axis/calendar"]["path"]
        .as_str()
        .unwrap()
        .into()
}

fn cut(path: &Path) {
    let bytes = fs::read(path).unwrap();
    fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
}

#[test]
fn each_version_kept_says_what_it_is_for_and_what_data_status_says_of_it() {
    let mut demo = Demo::updated(1, "versions-list");
    demo.change("mark_reliable", 2);
    demo.update(1);
    let owned = |roles: &[&str]| roles.iter().map(|role| role.to_string()).collect::<Vec<_>>();
    let expected = [
        (4, owned(&["current"])),
        (3, owned(&["previous", "candidate"])),
        (2, owned(&["reliable"])),
    ];
    assert_eq!(demo.roles(), expected);
    for id in 2..=4 {
        let version = demo.version(id);
        let status = demo.ask("data_status", json!({"data_version": id}));
        let known = status["version_list"].as_array().unwrap().iter();
        let known = known.clone().find(|known| known["id"] == id).unwrap();
        for field in [
            "name",
            "reason",
            "reason_code",
            "reason_params",
            "last_trade_date",
            "created_at",
        ] {
            assert_eq!(version[field], known[field], "{id} {field}");
        }
        assert_eq!(version["scope_label"], status["scope"]["layers"][0]["label"], "{id}");
        assert_eq!(version["first_date"], demo.record(id)["calendar"]["first"], "{id}");
        assert_eq!(version["stock_count"], demo.record(id)["codes"], "{id}");
        assert_eq!(
            (&version["readable"], &version["hint"]),
            (&json!(true), &Value::Null),
            "{id}"
        );
        assert_eq!(
            version["reliable_by"],
            if id == 2 { json!("user") } else { Value::Null },
            "{id}"
        );
        let born = parse_timestamp(version["created_at"].as_str().unwrap()).unwrap();
        let full = json!(timestamp(born + 7 * 86_400));
        assert_eq!(version["full_at"], if id == 3 { full } else { Value::Null }, "{id}");
    }
}

/// One's record or one of its data files is cut or gone. Its record tells the rest where it reads.
#[test]
fn a_version_that_cannot_be_used_is_listed_with_what_is_wrong_and_can_be_left() {
    type Spoil = fn(&Path);
    let gone: Spoil = |path| fs::remove_file(path).unwrap();
    for (n, (of_the_record, spoil)) in [(true, cut as Spoil), (true, gone), (false, cut), (false, gone)]
        .into_iter()
        .enumerate()
    {
        let demo = Demo::updated(2, &format!("versions-damaged-{n}"));
        let path = if of_the_record {
            "versions/4.json".to_string()
        } else {
            own_file(&demo, 4)
        };
        spoil(&demo.file(&path));

        let used = demo.version(4);
        assert_eq!(
            (&used["readable"], &used["roles"]),
            (&json!(false), &json!(["current"]))
        );
        assert_eq!(used["name"].is_null(), of_the_record, "{used}");
        let said = used["hint"].as_str().unwrap();
        assert!(
            said.contains(&path) && said.contains("不见了") == !demo.file(&path).exists(),
            "{said}"
        );
        assert_eq!(
            said.contains("今日页都用不了"),
            of_the_record,
            "without it nothing opens: {said}"
        );
        assert_eq!(
            said.contains("清理"),
            of_the_record,
            "old files wait only for a record: {said}"
        );
        let unusable = demo.asked("mark_reliable", 4, true);
        assert_eq!(detail(&unusable), ("data_root_incomplete", &json!(["version"]), said));
        let start = demo.ask("setup_status", json!({}));
        assert_eq!(
            (&start["has_data"], &start["needs_setup"]),
            (&json!(true), &json!(false)),
            "the pages open, where the user goes back"
        );
        let status = demo.ask("data_status", json!({}));
        let hint = broken_in_use(&path, !demo.file(&path).exists(), true);
        assert_eq!(detail(&status), ("data_root_incomplete", &json!([]), hint.as_str()));

        let left = demo.change("use", 3);
        assert_eq!(left["removed_by_next_version"][0]["id"], 4);
        assert_eq!(demo.ask("data_status", json!({}))["current_version"], 3);
        let from = &demo.ask("data_status", json!({}))["rolled_back_from"];
        assert_eq!((&from["id"], &from["readable"]), (&json!(4), &json!(false)));
        let back = demo.asked("use", 4, false);
        let (code, _, hint) = detail(&back);
        assert_eq!(
            (code, hint.contains("不能退回到它")),
            ("data_root_incomplete", true),
            "{hint}"
        );
    }
}

/// The pages open here too: they say which file to restore.
#[test]
fn the_only_version_kept_has_no_way_out_but_its_file() {
    for (n, (of_the_record, gone)) in [(true, false), (true, true), (false, true)].into_iter().enumerate() {
        let demo = Demo::updated(0, &format!("versions-only-{n}"));
        let mut manifest = demo.manifest();
        (manifest["previous"], manifest["marks"]) = (Value::Null, json!({}));
        fs::write(demo.file("manifest.json"), manifest.to_string()).unwrap();
        fs::remove_file(demo.file("versions/1.json")).unwrap();
        let path = match of_the_record {
            true => "versions/2.json".to_string(),
            false => own_file(&demo, 2),
        };
        match gone {
            true => fs::remove_file(demo.file(&path)).unwrap(),
            false => cut(&demo.file(&path)),
        }
        assert_eq!(demo.ask("setup_status", json!({}))["has_data"], true);
        let hint = broken_in_use(&path, gone, false);
        assert_eq!(detail(&demo.ask("data_status", json!({}))).2, hint);
        assert_eq!(demo.roles(), [(2, vec!["current".to_string()])]);
        assert_eq!(demo.version(2)["readable"], false);
    }
}

/// Nothing is wrong with the files then: neither damage nor a backup is spoken of. The user can go back all the same.
#[test]
fn a_version_in_use_of_another_format_is_not_called_damaged() {
    for (n, (step, said)) in [(1, "请先更新"), (-1, "格式旧了")].into_iter().enumerate() {
        let demo = Demo::updated(1, &format!("versions-other-format-{n}"));
        let mut record = demo.record(3);
        record["format"] = json!(record["format"].as_i64().unwrap() + step);
        fs::write(demo.file("versions/3.json"), record.to_string()).unwrap();
        assert_eq!(demo.ask("setup_status", json!({}))["has_data"], true);
        let used = demo.version(3);
        let status = demo.ask("data_status", json!({}));
        for hint in [detail(&status).2, used["hint"].as_str().unwrap()] {
            assert!(hint.contains(said), "{hint}");
            let damaged = ["备份", "不完整", "不见了"];
            assert!(damaged.iter().all(|word| !hint.contains(word)), "{hint}");
        }
        demo.change("use", 2);
        assert_eq!(demo.ask("data_status", json!({}))["current_version"], 2);
    }
}

#[test]
fn a_dry_run_answers_as_the_change_and_changes_no_file() {
    let mut demo = Demo::updated(1, "versions-dry-run");
    demo.change("mark_reliable", 2);
    demo.update(1);
    demo.update(2); // 5 is in use, 4 before it, 3 the candidate and 2 reliable
    let back = demo.asked("use", 2, true);
    assert_eq!(
        (ids(&back["removed"]), ids(&back["built_on_it"])),
        (vec![3, 4], vec![5])
    );
    for (action, version, removed, by_next, built_on_it) in [
        ("mark_bad", 3, vec![3], vec![4], vec![4, 5]),
        ("use", 4, vec![], vec![5], vec![5]),
        ("mark_reliable", 5, vec![2], vec![], vec![]),
        ("clear_reliable", 5, vec![], vec![5], vec![]),
        ("use", 5, vec![], vec![4], vec![]),
    ] {
        let before = files(&demo.home);
        let would = demo.asked(action, version, true);
        assert_eq!(files(&demo.home), before, "{action} {version}");
        let kept = demo.roles();
        let done = demo.change(action, version);
        assert_eq!(done, would, "{action} {version}");
        let found = (
            ids(&done["removed"]),
            ids(&done["removed_by_next_version"]),
            ids(&done["built_on_it"]),
        );
        assert_eq!(found, (removed.clone(), by_next, built_on_it), "{action} {version}");
        let left: Vec<i64> = kept
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !removed.contains(id))
            .collect();
        assert_eq!(
            demo.roles().iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            left,
            "{action} {version}"
        );
    }
}

/// 4 goes on from 2, to which the user went back from 3.
#[test]
fn a_version_made_after_going_back_is_not_built_on_the_one_left() {
    let mut demo = Demo::updated(1, "versions-built-on");
    demo.change("mark_reliable", 3);
    demo.change("use", 2);
    demo.update(1);
    for (action, version, built_on_it) in [("mark_bad", 3, vec![]), ("mark_reliable", 2, vec![4])] {
        let would = demo.asked(action, version, true);
        assert_eq!(ids(&would["built_on_it"]), built_on_it, "{version}");
    }
}

/// 3 is watched until the user marks it, then 4 is, until the user goes back behind it.
#[test]
fn a_change_says_what_is_reliable_what_is_watched_and_where_the_next_update_begins() {
    let mut demo = Demo::updated(0, "versions-after");
    demo.change("mark_reliable", 2);
    demo.update(0);
    demo.update(1);
    let reliable = json!({"id": 3, "name": demo.version(3)["name"]});
    let marked = demo.change("mark_reliable", 3);
    let fourth = demo.version(4);
    let watched = json!({"id": 4, "name": fourth["name"], "full_at": fourth["full_at"]});
    assert!(fourth["full_at"].is_string(), "{fourth}");
    assert_eq!(
        (&marked["reliable_after"], &marked["candidate_after"]),
        (&reliable, &watched)
    );
    assert_eq!(marked["next_update_from"], "2026-01-05");
    let back = demo.change("use", 3);
    assert_eq!(
        (&back["reliable_after"], &back["candidate_after"]),
        (&reliable, &Value::Null)
    );
    assert_eq!(back["next_update_from"], "2026-01-02");
    fs::remove_file(demo.file("trading_days.json")).unwrap();
    let cleared = demo.change("clear_reliable", 3);
    assert_eq!(
        (&cleared["reliable_after"], &cleared["next_update_from"]),
        (&Value::Null, &Value::Null)
    );
}

#[test]
fn a_change_that_is_refused_says_why_at_the_field_it_is_about() {
    let demo = Demo::updated(1, "versions-refused");
    let before = files(&demo.home);
    let old = json!({"action": "use", "version": 2, "state": "0123456789abcdef", "dry_run": false});
    let refusals = [
        (demo.ask("data_version_change", old), "versions_changed", "state"),
        (demo.asked("use", 8, false), "version_not_kept", "version"),
        (demo.asked("use", 3, false), "change_not_possible", "version"),
        (demo.asked("mark_bad", 3, false), "change_not_possible", "version"),
        (demo.asked("clear_reliable", 2, false), "change_not_possible", "version"),
    ];
    assert_eq!(files(&demo.home), before);
    demo.change("mark_bad", 2);
    let again = (demo.asked("mark_bad", 2, false), "change_not_possible", "version");
    demo.change("mark_reliable", 2);
    let marked = (demo.asked("mark_reliable", 2, false), "change_not_possible", "version");
    let mut manifest = demo.manifest();
    manifest["marks"]["reliable"]["by"] = "auto".into();
    fs::write(demo.file("manifest.json"), manifest.to_string()).unwrap();
    assert_eq!(demo.version(2)["reliable_by"], "auto");
    let chosen = (demo.asked("clear_reliable", 2, false), "change_not_possible", "version");

    let refusals = refusals.into_iter().chain([again, marked, chosen]);
    let mut hints: Vec<String> = refusals
        .map(|(answer, code, field)| {
            let (found, loc, hint) = detail(&answer);
            assert_eq!((found, loc), (code, &json!([field])), "{answer}");
            hint.to_string()
        })
        .collect();
    hints.sort();
    hints.dedup();
    assert_eq!(hints.len(), 8, "each in words of its own: {hints:?}");
}

/// An update of other data waits for an answer, and one of these data behind it; then this one waits for it.
#[test]
fn nothing_is_changed_while_a_job_of_the_same_data_is_not_finished() {
    let demo = Demo::updated(1, "versions-jobs");
    let mut elsewhere = demo.context.clone();
    elsewhere.home = Some(homes::demo("versions-jobs-elsewhere"));
    demo.server
        .fault(Fault::new("query_trade_dates", Action::Stall).times(100));
    let start =
        |context: &Context| call(context, "jobs_start", &json!({"kind": "data_update", "request": {}}))["id"].clone();
    let show = |id: &Value| demo.ask("jobs_show", json!({"id": id}));
    let cancel = |id: &Value| {
        demo.ask("jobs_cancel", json!({"id": id}));
        waited(|| !show(id)["ended_at"].is_null());
    };
    let other = start(&elsewhere);
    waited(|| show(&other)["state"] == "running");
    demo.change("use", 2);

    let update = start(&demo.context);
    let before = files(&demo.home);
    for state in ["queued", "running"] {
        waited(|| show(&update)["state"] == state);
        for dry_run in [true, false] {
            let refused = demo.asked("use", 3, dry_run);
            assert_eq!((&refused["name"], detail(&refused).0), (&json!("LOCKED"), "store_busy"));
            assert!(detail(&refused).2.contains("任务"), "{state}: {refused}");
        }
        assert_eq!(files(&demo.home), before, "{state}");
        cancel(&other); // now it is the update's turn
    }
    cancel(&update);
    demo.change("use", 3);
}

#[test]
fn nothing_is_changed_while_another_program_writes_the_data() {
    let demo = Demo::updated(0, "versions-writer");
    let writer = wq_store::WriteLock::acquire(&demo.home, Duration::ZERO).unwrap();
    let refused = demo.asked("use", 1, false);
    assert_eq!(refused["detail"][0]["code"], "store_busy", "{refused}");
    drop(writer);
    demo.change("use", 1);
}

#[test]
fn data_status_says_which_version_was_in_use_before_going_back_until_there_is_a_new_one() {
    let mut demo = Demo::updated(2, "versions-rolled-back");
    let from = |demo: &Demo| demo.ask("data_status", json!({}))["rolled_back_from"].clone();
    assert_eq!(
        (from(&demo), &demo.versions()["rolled_back_from"]),
        (Value::Null, &Value::Null)
    );
    let name = demo.version(4)["name"].clone();
    demo.change("use", 3);
    let list = demo.versions();
    let mut said = json!({"id": 4, "name": name, "readable": true, "kept": false, "state": list["state"]});
    assert_eq!((from(&demo), &list["rolled_back_from"]), (said.clone(), &json!(4)));
    demo.change("mark_reliable", 4);
    said["kept"] = json!(true);
    said["state"] = demo.versions()["state"].clone();
    assert_eq!(from(&demo), said);
    demo.update(2);
    assert_eq!(
        (from(&demo), &demo.versions()["rolled_back_from"]),
        (Value::Null, &Value::Null)
    );
}

/// The version in use breaks each rule in turn. It is the first of the App's own updates.
#[test]
fn the_list_says_why_the_version_in_use_is_not_watched() {
    let demo = Demo::updated(1, "versions-no-candidate");
    assert_eq!(demo.versions()["no_candidate"], Value::Null, "it is watched");
    let error = json!({"table": "bars", "code": "600000.SH", "date": "2026-01-05", "kind": "missing_bar",
        "action": "recorded", "detail": "{}", "source": "test"});
    let with_error = format!("{error}\n");
    let own = format!("issues/{}.jsonl", wq_store::sha256_hex(with_error.as_bytes()));
    fs::write(demo.file(&own), &with_error).unwrap();
    let issues = json!({"path": own, "sha256": wq_store::sha256_hex(with_error.as_bytes()), "bytes": with_error.len()});

    let paths = ["manifest.json", "versions/3.json", "checks/3.json"];
    let whole = paths.map(|path| -> Value { serde_json::from_slice(&fs::read(demo.file(path)).unwrap()).unwrap() });
    let why = |change: &dyn Fn(&mut [Value; 3])| {
        let mut files = whole.clone();
        files[0]["marks"] = json!({});
        change(&mut files);
        for (path, file) in paths.iter().zip(&files) {
            fs::write(demo.file(path), file.to_string()).unwrap();
        }
        demo.versions()["no_candidate"].clone()
    };
    let mark = |version: u64| json!({"version": version, "by": "user", "at": "2026-01-05T11:00:00+00:00"});
    let reason = json!([{"version": 3, "why": "error_issue", "detail": "", "at": "2026-01-05T11:00:00+00:00"}]);
    assert_eq!(why(&|[_, _, check]| check["errors"] = json!(1)), "check_failed");
    assert_eq!(why(&|[_, _, check]| check["values"] = json!(false)), "not_checked");
    assert_eq!(
        why(&|[_, record, _]| record["reason"]["code"] = json!("rederive")),
        "not_updated_here"
    );
    assert_eq!(
        why(&|[_, record, _]| record["files"]["issues"] = issues.clone()),
        "new_errors"
    );
    let of_a_build = |[_, record, _]: &mut [Value; 3]| {
        record["files"]["issues"] = issues.clone();
        record["reason"]["code"] = json!("first_build");
    };
    assert_eq!(why(&of_a_build), "first_build_errors");
    assert_eq!(
        why(&|[manifest, ..]| manifest["ruled_out"] = reason.clone()),
        "ruled_out"
    );
    let reliable = |[manifest, ..]: &mut [Value; 3]| manifest["marks"] = json!({"reliable": mark(3)});
    assert_eq!(why(&reliable), Value::Null, "it is the reliable version itself");
    let another = |[manifest, _, check]: &mut [Value; 3]| {
        manifest["marks"] = json!({"candidate": mark(2)});
        check["errors"] = json!(1);
    };
    assert_eq!(why(&another), Value::Null, "another is watched");
    assert_eq!(
        why(&|[manifest, _, _]| manifest["current"] = json!(9)),
        Value::Null,
        "it does not read"
    );
}

/// Of several reasons, the user's own comes first, then the errors.
#[test]
fn one_reason_is_given_for_a_version_that_is_never_chosen() {
    let demo = Demo::updated(1, "versions-ruled-out");
    let path = demo.file("manifest.json");
    let mut manifest = demo.manifest();
    let mut reasons = Vec::new();
    for why in ["rolled_back", "error_issue", "marked_bad"] {
        reasons.push(json!({"version": 2, "why": why, "detail": "", "at": "2026-01-05T11:00:00+00:00"}));
        manifest["ruled_out"] = json!(reasons);
        fs::write(&path, manifest.to_string()).unwrap();
        assert_eq!(demo.version(2)["ruled_out"], why);
    }
}
