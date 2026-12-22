//! data_delistings where the user's overrides file is not the one the version was made with: the kinds stay the
//! version's own, as a backtest uses them, and the answer says what is up with the file (overrides_pending). The
//! answers with the same file, which equal Python's, are in library.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{call, files};
use serde_json::{Value, json};
use wq_service::Context;
use wq_store::Store;

const ENTRY: &str = "[\"600002.SH\"]\nkind = \"merger\"\nevidence = \"公告\"\nsource = \"公司网站\"\n";
const CHANGED: &str = "退市类型的覆盖文件 overrides/delisting.toml 改过，这里还没有用上：下次更新数据时生效";

/// A copy of a home of the library fixture; leavers was made with an overrides file, kinds without one.
fn copy_of(home: &str, name: &str) -> (PathBuf, Context) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/library-fixtures/homes")
        .join(home);
    assert!(
        source.exists(),
        "generate the fixture: uv run python -m tools.fixtures library"
    );
    let copy = common::folder(name);
    for (path, bytes) in files(&source) {
        common::write(&copy.join(path), &bytes);
    }
    let context = Context {
        home: Some(copy.clone()),
        ..Context::default()
    };
    (copy, context)
}

fn delistings(context: &Context, version: Option<i64>) -> Value {
    let found = call(context, "data_delistings", &json!({"data_version": version}));
    assert!(found["rows"].is_array(), "{found}");
    found
}

/// answer with overrides_pending taken out, and that.
fn split(mut answer: Value) -> (Value, Option<Value>) {
    let pending = answer.as_object_mut().unwrap().remove("overrides_pending");
    (answer, pending)
}

fn overrides(home: &Path) -> PathBuf {
    home.join("overrides/delisting.toml")
}

/// The answer is as it was before, but says code and hint.
fn is_pending(context: &Context, before: &Value, code: &str, hint: &str) {
    let expected = Some(json!({"code": code, "hint": hint}));
    assert_eq!(split(delistings(context, None)), (before.clone(), expected));
}

/// Python fails on the whole list where one never traded: its last close is no number (library.rs has the answers).
#[test]
fn a_stock_that_never_traded_is_listed_and_counted_without_a_last_bar() {
    for (name, untraded) in [("leavers", 0), ("untraded-1", 1), ("untraded-3", 3)] {
        let (_, context) = copy_of(name, &format!("delistings-{name}"));
        let found = delistings(&context, None);
        let rows = found["rows"].as_array().unwrap();
        let without = |field: &str| rows.iter().filter(|row| row[field].is_null()).count();
        assert_eq!(
            (without("last_bar"), without("last_close")),
            (untraded, untraded),
            "{name}"
        );
        assert_eq!(rows.len(), 13 + untraded, "{name}");
        let counts = &found["counts"];
        assert_eq!(counts["total"], json!(rows.len()), "{name}");
        for group in ["kind", "treatment", "classified_by"] {
            let of = |value: &str| rows.iter().filter(|row| row[group] == json!(value)).count();
            for (value, count) in counts[group].as_object().unwrap() {
                assert_eq!(count, &json!(of(value)), "{name}: {group} {value}");
            }
            let sum: u64 = counts[group]
                .as_object()
                .unwrap()
                .values()
                .map(|n| n.as_u64().unwrap())
                .sum();
            assert_eq!(sum, rows.len() as u64, "{name}: {group}");
        }
    }
}

#[test]
fn an_overrides_file_added_changed_or_removed_waits_for_the_next_update() {
    for (name, made_with_one) in [("leavers", true), ("kinds", false)] {
        let (home, context) = copy_of(name, &format!("delistings-changed-{name}"));
        let before = delistings(&context, None);
        assert_eq!(before["overrides"], json!(made_with_one));
        assert_eq!(before.get("overrides_pending"), None, "{before}");
        common::write(&overrides(&home), ENTRY.as_bytes());
        is_pending(&context, &before, "changed", CHANGED);
        fs::remove_file(overrides(&home)).unwrap();
        match made_with_one {
            true => is_pending(&context, &before, "changed", CHANGED),
            false => assert_eq!(delistings(&context, None), before),
        }
    }
}

/// The next update stops at a mistake, so it is said now, with the entry it is in.
#[test]
fn a_mistake_in_the_overrides_file_is_named() {
    let (home, context) = copy_of("leavers", "delistings-mistake");
    let before = delistings(&context, None);
    let file = "覆盖文件 overrides/delisting.toml";
    let wrong_kind = ENTRY.replace("merger", "sold");
    for (text, hint) in [
        (
            format!("{ENTRY}\n[\"600000\"]\n").into_bytes(),
            format!("{file} 的第 2 项 [\"600000\"]（第 6 行）：\"600000\" 不是 600000.SH 这样的代码"),
        ),
        (
            wrong_kind.into_bytes(),
            format!(
                "{file} 的第 1 项 [\"600002.SH\"]（第 1 行）：kind 是 \"sold\"，只能是 forced、merger 或 suspension"
            ),
        ),
        (b"\xff".to_vec(), format!("{file} 不是 UTF-8 编码的文字")),
    ] {
        common::write(&overrides(&home), &text);
        is_pending(&context, &before, "bad_file", &hint);
    }
}

/// An older version keeps its kinds for good: "with the next update" would be wrong of it.
#[test]
fn nothing_is_said_of_an_older_version_when_the_file_changes() {
    let (home, context) = copy_of("leavers", "delistings-older");
    let before = delistings(&context, Some(1));
    for text in [ENTRY.as_bytes(), b"not toml"] {
        common::write(&overrides(&home), text);
        assert_eq!(delistings(&context, Some(1)), before);
    }
    let current = delistings(&context, Some(2));
    assert_eq!(current["overrides_pending"]["code"], json!("bad_file"), "{current}");
}

/// The file changed after version 2, and version 3 was made with it: neither has anything pending.
#[test]
fn a_file_the_current_version_was_made_with_is_not_pending_for_the_version_before_it() {
    let (home, context) = copy_of("leavers", "delistings-rederived");
    let kind = |answer: &Value| {
        let rows = answer["rows"].as_array().unwrap().iter();
        let mut rows = rows.filter(|row| row["code"] == json!("600002.SH"));
        rows.next().unwrap()["kind"].clone()
    };
    let before = delistings(&context, Some(2));
    assert_eq!(kind(&before), json!("forced"));
    common::write(&overrides(&home), ENTRY.as_bytes());
    let plan = wq_data::merge::rederive(&Store::open(&home).unwrap()).unwrap();
    wq_data::merge::commit(&home, plan, None).unwrap();
    assert_eq!(delistings(&context, Some(2)), before);
    let current = delistings(&context, None);
    assert_eq!((&current["data_version"], kind(&current)), (&json!(3), json!("merger")));
    assert_eq!(current.get("overrides_pending"), None, "{current}");
}

#[cfg(unix)]
#[test]
fn an_overrides_file_the_user_may_not_read_is_said_with_the_hint_of_every_such_file() {
    use std::os::unix::fs::PermissionsExt;

    let (home, context) = copy_of("leavers", "delistings-no-access");
    let before = delistings(&context, None);
    let file = overrides(&home);
    let hint = format!("没有权限打开 {}，请检查这个文件的权限", file.display());
    for closed in [file.as_path(), file.parent().unwrap()] {
        let mode = fs::metadata(closed).unwrap().permissions();
        fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).unwrap();
        let found = std::panic::catch_unwind(|| is_pending(&context, &before, "no_access", &hint));
        fs::set_permissions(closed, mode).unwrap();
        found.unwrap_or_else(|why| std::panic::resume_unwind(why));
    }
    assert_eq!(delistings(&context, None), before);
}

#[cfg(windows)]
#[test]
fn an_overrides_file_another_program_has_open_is_said_with_the_hint_of_every_such_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let (home, context) = copy_of("leavers", "delistings-in-use");
    let before = delistings(&context, None);
    let open = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(overrides(&home))
        .unwrap();
    let pending = split(delistings(&context, None));
    drop(open);
    assert_eq!(pending.0, before);
    let pending = pending.1.unwrap();
    assert_eq!(pending["code"], json!("file_in_use"), "{pending}");
    assert!(
        pending["hint"]
            .as_str()
            .unwrap()
            .ends_with("正被别的程序打开，关掉那个程序后再试")
    );
}
