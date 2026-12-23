//! data_update on a copy of the library fixture's data, against a server that goes on where the data ends
//! (wq_data::fake): what it answers and what the other operations say afterwards. The data an update makes is tested in
//! wq-data, tests/update.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{call, copy, detail};
use serde_json::{Value, json};
use wq_service::Context;
use wq_source::fake::FakeServer;
use wq_store::Store;

const OVERRIDES: &str = "overrides/delisting.toml";

/// The demo data, whose last day is Wednesday 2025-12-31, and a server with the trading days after it.
struct Demo {
    home: PathBuf,
    server: FakeServer,
    context: Context,
}

impl Demo {
    /// On Tuesday 2026-01-06 in the evening, the market having traded on so many days since: Monday first, by the
    /// data's own calendar.
    fn after(days: usize, test: &str) -> Demo {
        let home = copy("demo", test);
        let answers = wq_data::fake::after(&Store::open(&home).unwrap(), days).unwrap();
        let server = FakeServer::answering(answers);
        let mut context = Context {
            home: Some(home.clone()),
            baostock: Some(server.address()),
            ..Context::default()
        };
        context.fresh.now = || "2026-01-06T11:00:00+00:00".into();
        Demo { home, server, context }
    }

    fn ask(&self, operation: &str) -> Value {
        call(&self.context, operation, &json!({}))
    }

    fn put_overrides(&self, bytes: &[u8]) {
        fs::create_dir_all(self.home.join("overrides")).unwrap();
        fs::write(self.home.join(OVERRIDES), bytes).unwrap();
    }

    fn pending(&self) -> Value {
        self.ask("data_delistings")["overrides_pending"].take()
    }
}

#[test]
fn an_update_answers_what_it_added_and_leaves_none_due() {
    let demo = Demo::after(2, "update-days");
    let before = demo.ask("data_status");
    assert_eq!(before["update_due"], true);

    let done = demo.ask("data_update");
    let after = demo.ask("data_status");
    let requests = demo.server.requests();
    let sent = requests.iter().filter(|request| request.method() != "logout").count();
    let expected = [
        ("ok", json!(true)),
        ("status", json!("updated")),
        ("previous_version", before["current_version"].clone()),
        ("data_version", after["current_version"].clone()),
        ("data_version_name", after["data_version_name"].clone()),
        ("days", json!(["2026-01-05", "2026-01-06"])),
        ("waiting", Value::Null),
        ("indexes", json!({"000300.SH": 2})),
        ("problems", json!([])),
        ("requests", json!(sent)),
        ("joined", json!(0)),
        ("text", json!("更新完成：新增 2 个交易日，数据到 2026-01-06")),
    ];
    for (field, value) in expected {
        assert_eq!(done[field], value, "{field}: {done}");
    }
    assert_ne!(done["data_version"], done["previous_version"]);
    assert_eq!(after["last_trade_date"], "2026-01-06");
    assert_eq!(after["update_due"], false);
}

/// Without a calendar an update is due by the weekdays, which are holidays here. It brings no new day, but a calendar
/// that knows.
#[test]
fn an_update_that_was_only_estimated_is_not_due_once_it_was_made() {
    let demo = Demo::after(0, "update-estimate");
    fs::remove_file(demo.home.join("trading_days.json")).unwrap();
    assert_eq!(demo.ask("data_status")["update_due"], true);
    let done = demo.ask("data_update");
    assert_eq!((&done["ok"], &done["status"]), (&json!(true), &json!("up_to_date")));
    assert_eq!(done["days"], json!([]));
    assert_eq!(done["data_version"], done["previous_version"]);
    assert!(demo.home.join("trading_days.json").is_file());
    assert_eq!(demo.ask("data_status")["update_due"], false);
}

/// Whatever the day: it is five in the afternoon of the data's last day, so no day can have closed since.
#[test]
fn an_update_is_due_while_the_calendar_does_not_read_and_mends_it() {
    let mut demo = Demo::after(0, "update-calendar");
    demo.context.fresh.now = || "2025-12-31T09:00:00+00:00".into();
    assert_eq!(demo.ask("data_status")["update_due"], false);
    fs::write(demo.home.join("trading_days.json"), "{").unwrap();
    assert_eq!(demo.ask("data_status")["update_due"], true);
    assert_eq!(demo.ask("data_update")["status"], "up_to_date");
    assert_eq!(demo.ask("data_status")["update_due"], false);
}

/// data_delistings says that the next update takes the file.
#[test]
fn an_update_without_a_new_day_takes_the_overrides_file_that_changed() {
    let demo = Demo::after(0, "update-overrides");
    demo.put_overrides("# 没有要改的\n".as_bytes());
    assert_eq!(demo.pending()["code"], "changed");
    let done = demo.ask("data_update");
    assert_eq!(done["status"], "up_to_date");
    assert_ne!(done["data_version"], done["previous_version"]);
    assert_eq!(demo.pending(), Value::Null);
    let again = demo.ask("data_update");
    assert_eq!(again["data_version"], again["previous_version"]);
    assert_ne!(again["text"], done["text"], "the text says what was done");
}

/// Before anything is asked of BaoStock, and in the words data_delistings has for it.
#[test]
fn a_mistake_in_the_overrides_file_stops_the_update_before_it_connects() {
    let demo = Demo::after(2, "update-bad-overrides");
    for mistake in ["000001.SZ = 1".as_bytes(), b"\xff"] {
        demo.put_overrides(mistake);
        let refused = demo.ask("data_update");
        let pending = demo.pending();
        assert_eq!(refused["name"], "USAGE");
        let (code, loc, hint) = detail(&refused);
        assert_eq!((code, loc), ("bad_file", &json!([])));
        assert_eq!(pending["code"], code);
        assert_eq!(hint, format!("{}。改好后再更新一次", pending["hint"].as_str().unwrap()));
    }
    assert_eq!(demo.server.connections(), 0);
}

/// The file may be whole: the answer is that of every file the system keeps closed, not of one with a mistake.
fn stops_at_a_closed_file(demo: &Demo, name: &str, code: &str) {
    let refused = demo.ask("data_update");
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!(name), code),
        "{refused}"
    );
    assert_eq!(demo.server.connections(), 0);
}

#[cfg(unix)]
#[test]
fn an_overrides_file_without_permission_stops_the_update_as_any_closed_file() {
    use std::os::unix::fs::PermissionsExt;
    let demo = Demo::after(2, "update-closed-overrides");
    demo.put_overrides(b"");
    let file = demo.home.join(OVERRIDES);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(
        fs::read(&file).is_err(),
        "permissions bind no root user: run the tests as another one"
    );
    stops_at_a_closed_file(&demo, "USAGE", "no_access");
}

#[cfg(windows)]
#[test]
fn an_overrides_file_in_use_stops_the_update_as_any_closed_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let demo = Demo::after(2, "update-closed-overrides");
    demo.put_overrides(b"");
    let file = demo.home.join(OVERRIDES);
    let _open = fs::File::options().read(true).share_mode(0).open(file).unwrap();
    stops_at_a_closed_file(&demo, "LOCKED", "file_in_use");
}

/// Even where it leads back into the data root.
#[cfg(unix)]
#[test]
fn an_update_writes_through_no_link() {
    for folder in ["raw", "raw/baostock"] {
        let demo = Demo::after(2, "update-linked");
        let (real, link) = (demo.home.join("elsewhere"), demo.home.join(folder));
        fs::create_dir_all(&real).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let refused = demo.ask("data_update");
        assert_eq!(
            (&refused["name"], detail(&refused).0),
            (&json!("USAGE"), "outside_data_root"),
            "{folder}"
        );
        assert_eq!(demo.server.connections(), 0);
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0);
    }
}

#[test]
fn a_build_that_may_not_reach_baostock_says_so() {
    let mut demo = Demo::after(2, "update-refused");
    demo.context.baostock = None;
    let refused = demo.ask("data_update");
    assert_eq!(
        (&refused["name"], detail(&refused).0),
        (&json!("UNREACHABLE"), "source_missing")
    );
}

/// An update cut short while it fetched the history of new index members: the next one goes on with it.
#[test]
fn an_update_is_due_while_the_data_lacks_the_history_of_new_members() {
    let demo = Demo::after(0, "update-joining");
    demo.ask("data_update");
    assert_eq!(demo.ask("data_status")["update_due"], false);
    edit_version(&demo.home, |version| {
        version["source"]["joining_since"] = json!("2025-12-01")
    });
    assert_eq!(demo.ask("data_status")["update_due"], true);
}

fn edit_version(home: &Path, edit: impl Fn(&mut Value)) {
    let path = home.join(format!("versions/{}.json", Store::open(home).unwrap().id()));
    let mut version = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    edit(&mut version);
    fs::write(&path, version.to_string()).unwrap();
}
