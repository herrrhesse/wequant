//! Strategies a newer WeQuant saved versions of. Their files are sound: a version with something this program does not
//! know is refused as such (saved_by_newer) and stays as it is, and the others open. The refusal of a whole strategy,
//! for its meta.json's format, is in the library fixture (meta-newer).

mod common;

use std::fs;
use std::path::PathBuf;

use common::{call, files, folder};
use serde_json::{Value, json};
use wq_core::canonical::digest;
use wq_core::strategy::{STRATEGY_VERSION, identity};
use wq_service::operations::OPERATIONS;
use wq_service::{Context, pyjson, schema};

const NEWER: &str = "这个策略的第 2 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看。可以先在「修改历史」里打开其他版本";
const NONE_OPENS: &str = "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";

/// A home with the strategy s1, of as many versions: the k-th is rebalanced every k weeks.
struct Home(PathBuf, Context);

impl Home {
    fn new(name: &str, versions: i64, as_code: bool) -> Home {
        let home = folder(&format!("newer-{name}"));
        fs::create_dir_all(&home).unwrap();
        let context = Context {
            home: Some(home.clone()),
            ..Context::default()
        };
        let home = Home(home, context);
        for every in 1..=versions {
            assert_eq!(home.save(every, as_code)["created"], true);
        }
        home
    }

    fn ask(&self, operation: &str, body: Value) -> Value {
        call(&self.1, operation, &body)
    }

    fn save(&self, every: i64, as_code: bool) -> Value {
        let content = json!({"every": every});
        let note = format!("{every} 周");
        self.ask(
            "strategy_save",
            match as_code {
                true => json!({"id": "s1", "name": "动量", "note": note, "code": content.to_string()}),
                false => json!({"id": "s1", "name": "动量", "note": note, "strategy": content}),
            },
        )
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join("strategies/s1").join(name)
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.file(name)).unwrap()).unwrap()
    }

    /// Version n as a program of that STRATEGY_VERSION saved it, with more in its form.
    fn saved_under(&self, version: i64, n: usize, more: Value) {
        let (name, mut form) = (format!("{n}.json"), self.json(&format!("{n}.json")));
        form.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        fs::write(self.file(&name), format!("{form}\n")).unwrap();
        let value = pyjson::form(&pyjson::loads(&form.to_string()).unwrap());
        self.index(
            n,
            json!({"strategy_version": version, "strategy_hash": digest(&identity(&value))}),
        );
    }

    /// Version n by a newer program, with a field this one does not know.
    fn newer(&self, n: usize) {
        self.saved_under(STRATEGY_VERSION + 1, n, json!({"new_rule": {"days": 3}}));
    }

    /// What meta.json says of version n, changed.
    fn index(&self, n: usize, change: Value) {
        let mut meta = self.json("meta.json");
        let version = meta["versions"][n - 1].as_object_mut().unwrap();
        version.extend(change.as_object().unwrap().clone());
        fs::write(self.file("meta.json"), meta.to_string()).unwrap();
    }

    /// The numbers and hints of the versions strategy_versions names as unreadable.
    fn unreadable(&self) -> Vec<(i64, String)> {
        let versions = self.ask("strategy_versions", json!({"id": "s1"}));
        let named = versions["unreadable"].as_array().cloned().unwrap_or_default();
        let pair = |v: &Value| (v["n"].as_i64().unwrap(), v["hint"].as_str().unwrap().to_string());
        named.iter().map(pair).collect()
    }
}

/// The code and hint of a refusal, which has one detail.
fn refused(answer: &Value) -> (&str, &str) {
    let detail = &answer["detail"][0];
    let text = |key: &str| detail[key].as_str().unwrap_or_else(|| panic!("no {key}: {answer}"));
    (text("code"), text("hint"))
}

/// Every operation that opens the strategy s1, by its number of the current version: those with a saved strategy in
/// their request, whichever they are by then, and those of one strategy.
fn that_open_it() -> Vec<(&'static str, Value)> {
    let takes_saved = |model: &str| schema::defs()[model].to_json().contains(r#""saved":{"#);
    let ported = OPERATIONS.iter().filter(|o| o.ported && takes_saved(&(o.request)()));
    let asked = |operation: &str| match operation {
        "explain" => json!({"saved": {"id": "s1"}, "code": "600000.SH", "date": "2024-01-02"}),
        "backtest_sweep" => json!({"saved": {"id": "s1"}, "vary": [{"at": ["strategy", "top_n"], "values": [1]}]}),
        _ => json!({"saved": {"id": "s1"}}),
    };
    let mut found: Vec<_> = ported.map(|o| (o.name, asked(o.name))).collect();
    assert!(found.len() >= 3, "{found:?}");
    found.push(("strategy_show", json!({"id": "s1"})));
    found.push(("strategy_export", json!({"ids": ["s1"]})));
    found
}

#[test]
fn no_operation_reads_an_earlier_version_in_place_of_a_newer_one() {
    for as_code in [false, true] {
        let home = Home::new(&format!("current-{as_code}"), 2, as_code);
        home.newer(2);
        for (operation, body) in that_open_it() {
            let answer = home.ask(operation, body);
            assert_eq!(refused(&answer), ("saved_by_newer", NEWER), "{operation}: {answer}");
        }
    }
}

#[test]
fn the_versions_beside_a_newer_one_open_and_the_strategy_stays_in_the_list() {
    let home = Home::new("beside", 3, false);
    home.newer(2);
    let hint = "第 2 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
    assert_eq!(home.unreadable(), [(2, hint.to_string())]);
    for n in [1, 3] {
        assert_eq!(
            home.ask("strategy_show", json!({"id": "s1", "n": n}))["strategy"]["every"],
            n
        );
    }
    let list = home.ask("strategy_list", json!({}));
    assert_eq!(
        (&list["rows"][0]["id"], list.get("unreadable")),
        (&json!("s1"), None),
        "{list}"
    );
}

/// What was saved from an earlier version comes after the newer one, whose file, note and STRATEGY_VERSION stay.
#[test]
fn saving_after_a_newer_version_leaves_it_as_it_is() {
    let home = Home::new("after", 2, false);
    home.newer(2);
    let (file, index) = (home.json("2.json"), home.json("meta.json")["versions"][1].clone());
    let saved = home.save(1, false); // the first version's content
    assert_eq!((&saved["n"], &saved["created"]), (&json!(3), &json!(true)), "{saved}");
    home.ask("strategy_archive", json!({"id": "s1"}));
    assert_eq!(
        (home.json("2.json"), home.json("meta.json")["versions"][1].clone()),
        (file, index)
    );
    assert_eq!(home.ask("strategy_show", json!({"id": "s1"}))["strategy"]["every"], 1);
}

/// A newer program may hash the same content otherwise: that version does not open here, so the content is saved.
#[test]
fn content_only_a_newer_version_holds_is_saved() {
    let home = Home::new("same", 2, false);
    home.index(
        2,
        json!({"strategy_version": STRATEGY_VERSION + 1, "strategy_hash": "0123456789abcdef"}),
    );
    assert_eq!(
        refused(&home.ask("strategy_show", json!({"id": "s1"}))),
        ("saved_by_newer", NEWER)
    );
    let saved = home.save(2, false);
    assert_eq!((&saved["n"], &saved["created"]), (&json!(3), &json!(true)), "{saved}");
}

#[test]
fn a_strategy_only_a_newer_program_opens_is_refused_whole_and_left_as_it_is() {
    let home = Home::new("whole", 2, false);
    home.newer(1);
    home.newer(2);
    let before = files(&home.0);
    let list = home.ask("strategy_list", json!({}));
    let named = json!([{"id": "s1", "name": "动量", "code": "saved_by_newer", "hint": NONE_OPENS}]);
    assert_eq!((&list["rows"], &list["unreadable"]), (&json!([]), &named));
    let mut every = that_open_it();
    every.push(("strategy_show", json!({"id": "s1", "n": 1})));
    every.push(("strategy_archive", json!({"id": "s1"})));
    every.push(("strategy_save", json!({"id": "s1", "strategy": {"every": 5}})));
    for (operation, body) in every {
        let answer = home.ask(operation, body);
        assert_eq!(
            refused(&answer),
            ("saved_by_newer", NONE_OPENS),
            "{operation}: {answer}"
        );
    }
    assert_eq!(files(&home.0), before);
}

/// Updating WeQuant opens one of them, so the strategy is never called damaged, whichever is the current one.
#[test]
fn a_strategy_of_damaged_and_newer_versions_is_a_newer_one() {
    for (damaged, newer) in [(1, 2), (2, 1)] {
        let home = Home::new(&format!("damaged-{damaged}"), 2, false);
        home.newer(newer);
        fs::write(home.file(&format!("{damaged}.json")), "{").unwrap();
        let answer = home.ask("strategy_show", json!({"id": "s1"}));
        assert_eq!(refused(&answer), ("saved_by_newer", NONE_OPENS), "{damaged} is damaged");
    }
}

#[test]
fn a_damaged_version_beside_a_newer_one_is_still_called_damaged() {
    let home = Home::new("both", 3, false);
    home.newer(2);
    fs::write(home.file("3.json"), "{").unwrap();
    let hint = "这个策略的第 3 版读不出来，打不开。可以在「修改历史」里打开其他版本";
    let answer = home.ask("strategy_show", json!({"id": "s1"}));
    assert_eq!(refused(&answer), ("hash_mismatch", hint));
}

#[test]
fn a_history_with_a_newer_version_is_not_exported_and_the_current_one_is() {
    let home = Home::new("history", 3, false);
    home.newer(2);
    let whole = home.ask("strategy_export", json!({"ids": ["s1"], "history": true}));
    let hint = "第 2 版是用更新版本的 WeQuant 保存的（没有坏），没法连历史一起导出；可以只导出当前版本";
    assert_eq!(refused(&whole), ("saved_by_newer", hint));
    let current = home.ask("strategy_export", json!({"ids": ["s1"]}));
    assert!(current["bytes"].as_i64().is_some_and(|bytes| bytes > 0), "{current}");
}

/// As in Python: its meaning may differ, which the warning says.
#[test]
fn a_newer_version_this_program_knows_all_of_opens() {
    let home = Home::new("known", 2, false);
    home.saved_under(STRATEGY_VERSION + 1, 2, json!({}));
    let shown = home.ask("strategy_show", json!({"id": "s1"}));
    assert_eq!(
        (&shown["n"], &shown["warnings"][0]["code"]),
        (&json!(2), &json!("strategy_version_changed"))
    );
    assert_eq!(home.unreadable(), []);
    assert_eq!(home.save(2, false)["created"], false);
}

/// Only the number tells a newer program's version: that is why what a strategy may hold never grows without it
/// (strategy_words.rs).
#[test]
fn what_is_not_known_under_a_number_this_program_knows_is_a_mistake() {
    for version in 1..=STRATEGY_VERSION {
        let home = Home::new(&format!("number-{version}"), 1, false);
        home.saved_under(version, 1, json!({"new_rule": 1}));
        let shown = home.ask("strategy_show", json!({"id": "s1"}));
        assert_eq!(shown["detail"][0]["code"], "unknown_key", "{shown}");
    }
}
