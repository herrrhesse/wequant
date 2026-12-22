//! Stock pools: pasted text read as Python reads it (pastes.json of the library fixture, tools/diff/pool_fixtures.py),
//! and what the App does with pools on data and with files the system closes. The operations' answers and files that
//! equal Python's are in library.rs and writes.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{call, detail, files};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::pools::parse::{Stocks, parse};

const ID: &str = "p-0000aaaa";

fn fixture(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/library-fixtures")
        .join(name);
    assert!(
        path.exists(),
        "generate the fixture: uv run python -m tools.fixtures library"
    );
    path
}

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// A writable copy of a home of the library fixture.
fn copy_of(home: &str, name: &str) -> (PathBuf, Context) {
    let copy = common::folder(name);
    for (path, bytes) in files(&fixture("homes").join(home)) {
        common::write(&copy.join(path), &bytes);
    }
    let context = context(&copy);
    (copy, context)
}

/// A home without data, with the pool ID; and the bytes of its file.
fn home(name: &str) -> (PathBuf, Context, Vec<u8>) {
    let home = common::folder(name);
    let pool = json!({"codes": ["600519.SH"], "created_at": "2026-01-01T00:00:00+00:00", "format": 1, "id": ID,
        "modified_at": "2026-01-01T00:00:00+00:00", "name": "自选"});
    let bytes = pool.to_string().into_bytes();
    common::write(&home.join(format!("pools/{ID}.json")), &bytes);
    let context = context(&home);
    (home, context, bytes)
}

#[test]
fn a_pasted_text_is_read_as_python_reads_it() {
    let found: Value = serde_json::from_slice(&fs::read(fixture("pastes.json")).unwrap()).unwrap();
    let stocks: Stocks = serde_json::from_value(found["stocks"].clone()).unwrap();
    let rows = found["rows"].as_array().unwrap();
    for row in rows {
        let text = row["text"].as_str().unwrap();
        let parsed = parse(text, &stocks);
        let unparsed: Vec<Value> = parsed
            .unparsed
            .iter()
            .map(|u| json!([u.item, u.reason, u.candidates]))
            .collect();
        let rust = json!({"text": text, "codes": parsed.codes, "duplicates": parsed.duplicates, "unparsed": unparsed});
        assert_eq!(&rust, row, "{text:?}");
    }
    assert!(rows.len() > 1400, "{}", rows.len());
}

/// Python lists them in the order of a set of strings, another in each process.
#[test]
fn a_code_with_two_exchanges_that_both_have_it_is_ambiguous_in_the_order_written() {
    let stocks: Stocks = ["123456.SH", "123456.SZ"].map(|code| (code.to_string(), None)).into();
    for (item, candidates) in [
        ("sz123456.SH", ["123456.SZ", "123456.SH"]),
        ("sh.123456.sz", ["123456.SH", "123456.SZ"]),
    ] {
        let parsed = parse(item, &stocks);
        assert_eq!(json!(parsed.unparsed[0].reason), json!("ambiguous"));
        assert_eq!(parsed.unparsed[0].candidates, candidates);
    }
}

/// On data, the answer names the stocks and says which codes the data has not; an import saves what it read.
#[test]
fn a_pool_saved_or_imported_on_data_names_its_stocks() {
    let (home, context) = copy_of("indexed", "pools-on-data");
    let codes = ["000041.SZ", "000011.SZ", "600999.SH"];
    let saved = call(&context, "pools_save", &json!({"name": "新的", "codes": codes}));
    let named = json!([{"code": codes[0], "name": "演示22"}, {"code": codes[1], "name": "同名"}, {"code": codes[2], "name": null}]);
    assert_eq!(
        (&saved["stocks"], &saved["missing"]),
        (&named, &json!([codes[2]])),
        "{saved}"
    );
    let text = "代码,名称\n000041,演示22\n999999\n同名";
    let imported = call(&context, "pools_import", &json!({"name": "导入", "text": text}));
    let pool = &imported["pool"];
    assert_eq!(
        pool["stocks"],
        json!([{"code": codes[0], "name": "演示22"}]),
        "{imported}"
    );
    assert_eq!(imported["duplicates"], json!(["演示22"]));
    let reasons: Vec<&Value> = imported["unparsed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| &u["reason"])
        .collect();
    assert_eq!(reasons, ["header", "header", "not_found", "ambiguous"]);
    let shown = call(&context, "pools_show", &json!({"id": pool["id"]}));
    assert_eq!(&shown, pool);
    let deleted = call(&context, "pools_delete", &json!({"id": pool["id"]}));
    assert_eq!(&deleted, pool);
    assert!(
        !home
            .join(format!("pools/{}.json", pool["id"].as_str().unwrap()))
            .exists()
    );
}

/// The exported file has a header and names: read again, they repeat the codes, and a stock without a name is its code.
#[test]
fn an_exported_pool_imports_as_the_same_list() {
    let (_, context) = copy_of("indexed", "pools-round-trip");
    let codes = json!(["600010.SH", "000031.SZ", "000041.SZ"]);
    let saved = call(&context, "pools_save", &json!({"name": "原来的", "codes": codes}));
    let exported = call(&context, "pools_export", &json!({"id": saved["id"]}));
    assert_eq!(exported["file_name"], json!("原来的.csv"));
    let again = call(
        &context,
        "pools_import",
        &json!({"name": "再来", "text": exported["csv"]}),
    );
    assert_eq!(again["pool"]["stocks"], saved["stocks"], "{again}");
    assert_ne!(again["pool"]["id"], saved["id"]);
}

/// A pool is the user's own, whatever became of the data: it is shown, saved and deleted without names. What needs the
/// data's stocks, or a file that would silently lack their names, is refused.
#[test]
fn pools_outlive_data_that_does_not_read() {
    let (home, context) = copy_of("broken-data", "pools-broken-data");
    let id = json!({"id": ID});
    let shown = call(&context, "pools_show", &id);
    assert_eq!(
        (&shown["stocks"][0]["name"], &shown["missing"]),
        (&json!(null), &json!([])),
        "{shown}"
    );
    let codes = json!(["600000.SH"]);
    let saved = call(
        &context,
        "pools_save",
        &json!({"id": ID, "name": "改名", "codes": codes}),
    );
    assert_eq!(saved["stocks"], json!([{"code": "600000.SH", "name": null}]), "{saved}");
    for (operation, body) in [
        ("pools_export", id.clone()),
        ("pools_parse", json!({"text": "600000"})),
        ("pools_import", json!({"text": "600000", "name": "a"})),
        ("pools_from_index", json!({"index": "000300.SH"})),
    ] {
        let before = files(&home);
        let refused = call(&context, operation, &body);
        assert_eq!(detail(&refused).0, "data_root_incomplete", "{operation}: {refused}");
        assert!(files(&home) == before, "{operation}");
    }
    assert_eq!(call(&context, "pools_delete", &id)["name"], json!("改名"));
}

/// The version asked for reads, but not the current one, which names the stocks.
#[test]
fn an_index_s_members_need_the_names_of_the_current_version() {
    let (home, context) = copy_of("indexed", "pools-index-names");
    let current: Value = serde_json::from_slice(&fs::read(home.join("manifest.json")).unwrap()).unwrap();
    let version = home.join(format!("versions/{}.json", current["current"]));
    fs::write(version, "{").unwrap();
    let refused = call(
        &context,
        "pools_from_index",
        &json!({"index": "000300.SH", "data_version": 2}),
    );
    assert_eq!(detail(&refused).0, "data_root_incomplete", "{refused}");
}

/// Python fails on a key that is missing and reads any type as it is; WeQuant never writes either.
#[test]
fn a_pool_s_file_with_a_key_missing_or_of_another_type_is_damaged() {
    let (home, context, bytes) = home("pools-wrong-types");
    let file = home.join(format!("pools/{ID}.json"));
    let good: Value = serde_json::from_slice(&bytes).unwrap();
    let mut damaged = vec![json!([good]), json!("x"), json!(null)];
    for key in ["codes", "created_at", "format", "id", "modified_at", "name"] {
        let mut without = good.clone();
        without.as_object_mut().unwrap().remove(key);
        damaged.push(without);
        for other in [
            json!(null),
            json!(0),
            json!(-1),
            json!(1.0),
            json!(true),
            json!([1]),
            json!({"a": "b"}),
        ] {
            let mut wrong = good.clone();
            wrong[key] = other;
            damaged.push(wrong);
        }
    }
    for value in damaged {
        fs::write(&file, value.to_string()).unwrap();
        for operation in ["pools_show", "pools_delete"] {
            let refused = call(&context, operation, &json!({"id": ID}));
            assert_eq!(detail(&refused).0, "bad_file", "{operation} {value}: {refused}");
        }
        assert_eq!(fs::read(&file).unwrap(), value.to_string().as_bytes());
    }
}

/// A file with a name close to a pool's is none: it is not opened by that name nor deleted, and the list names it.
#[test]
fn an_id_is_p_and_eight_lowercase_hexadecimal_digits_even_where_such_a_file_exists() {
    let (home, context, bytes) = home("pools-near-ids");
    let near = [
        "p-0000AAAB",
        "p-0000aaa",
        "p-0000aaaa0",
        "p-0000aaag",
        "p-gggggggg",
        "p-０000aa",
    ];
    for id in near {
        fs::write(home.join(format!("pools/{id}.json")), &bytes).unwrap();
        for operation in ["pools_show", "pools_delete", "pools_export"] {
            let refused = call(&context, operation, &json!({"id": id}));
            assert_eq!(
                refused["detail"][0]["code"],
                json!("unknown_pool"),
                "{operation} {id}: {refused}"
            );
        }
    }
    let listed = call(&context, "pools_list", &json!({}));
    assert_eq!(listed["rows"].as_array().unwrap().len(), 1, "{listed}");
    let mut named: Vec<String> = near.iter().map(|id| format!("{id}.json")).collect();
    named.sort();
    let unreadable = listed["unreadable"].as_array().unwrap();
    let files: Vec<&str> = unreadable.iter().map(|row| row["file"].as_str().unwrap()).collect();
    assert_eq!(files, named);
    assert!(
        unreadable.iter().all(|row| row["code"] == json!("bad_name")),
        "{listed}"
    );
}

#[test]
fn a_new_pool_s_file_is_named_by_eight_hexadecimal_digits() {
    let home = common::folder("pools-new-id");
    fs::create_dir_all(&home).unwrap();
    let made = call(&context(&home), "pools_save", &json!({"name": "a"}));
    let id = made["id"].as_str().unwrap();
    assert_eq!(id.len(), 10, "{id}");
    assert_eq!(call(&context(&home), "pools_show", &json!({"id": id})), made);
}

/// What says why the pool cannot be read, for a strategy that copied it: code's hint, and the check's warning.
#[allow(dead_code)] // only where the system closes files the test can
fn is_closed(context: &Context, code: &str, reason: &str) {
    let id = json!({"id": ID});
    for (operation, body) in [
        ("pools_show", id.clone()),
        ("pools_export", id.clone()),
        ("pools_delete", id.clone()),
        ("pools_save", json!({"id": ID, "name": "b"})),
    ] {
        let refused = call(context, operation, &body);
        let (found, loc, hint) = detail(&refused);
        assert_eq!((found, loc), (code, &json!(["id"])), "{operation}: {refused}");
        assert!(hint.contains(&format!("{ID}.json")), "{operation}: {hint}");
    }
    let stocks = json!({"codes": ["600519.SH"], "pool_id": ID});
    let checked = call(
        context,
        "strategy_validate",
        &json!({"strategy": {"pool": {"stocks": stocks}}}),
    );
    assert_eq!(checked["pool_drift"], json!(null), "{checked}");
    let warning = &checked["warnings"][0];
    assert_eq!(warning["code"], json!("pool_unreadable"), "{checked}");
    assert_eq!(warning["params"], json!({"pool": "", "reason": reason}));
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    /// path with other permissions while then runs; it must not run as root, whom none binds.
    fn with_mode(path: &Path, mode: u32, then: impl FnOnce()) {
        let before = fs::metadata(path).unwrap().permissions();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(then));
        fs::set_permissions(path, before).unwrap();
        done.unwrap_or_else(|why| std::panic::resume_unwind(why));
    }

    #[test]
    fn a_pool_the_user_may_not_read_is_neither_gone_nor_damaged() {
        let (home, context, bytes) = home("pools-no-read");
        call(&context, "pools_save", &json!({"name": "别的"}));
        let file = home.join(format!("pools/{ID}.json"));
        with_mode(&file, 0o000, || {
            is_closed(&context, "no_access", "没有权限");
            let listed = call(&context, "pools_list", &json!({}));
            assert_eq!(listed["rows"][0]["name"], json!("别的"), "{listed}");
            let unreadable = &listed["unreadable"][0];
            assert_eq!(
                (&unreadable["file"], &unreadable["code"]),
                (&json!(format!("{ID}.json")), &json!("no_access"))
            );
        });
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    #[test]
    fn a_pools_folder_that_is_not_listed_is_refused_not_empty() {
        let (home, context, _) = home("pools-no-list");
        with_mode(&home.join("pools"), 0o000, || {
            let refused = call(&context, "pools_list", &json!({}));
            let (code, loc, hint) = detail(&refused);
            assert_eq!((code, loc), ("no_access", &json!([])), "{refused}");
            assert!(hint.contains("请检查这个文件夹的权限"), "{hint}");
            is_closed(&context, "no_access", "没有权限");
        });
    }

    #[test]
    fn a_pool_that_cannot_be_written_or_deleted_stays_as_it_was() {
        let (home, context, _) = home("pools-no-write");
        let before = files(&home);
        with_mode(&home.join("pools"), 0o500, || {
            for (operation, body, says) in [
                ("pools_save", json!({"name": "a"}), "没有权限写入"),
                ("pools_save", json!({"id": ID, "name": "a"}), "没有权限写入"),
                ("pools_delete", json!({"id": ID}), "没有权限删除"),
            ] {
                let refused = call(&context, operation, &body);
                let (code, _, hint) = detail(&refused);
                assert_eq!(code, "no_access", "{operation}: {refused}");
                assert!(hint.starts_with(says), "{operation}: {hint}");
            }
        });
        assert!(files(&home) == before);
    }

    /// Python refuses it too (outside_data_root); reading through the link is fine.
    #[test]
    fn a_pools_folder_that_links_out_of_the_data_root_is_not_written_to() {
        let (outside, _, _) = home("pools-outside");
        let home = common::folder("pools-linked");
        fs::create_dir_all(&home).unwrap();
        symlink(outside.join("pools"), home.join("pools")).unwrap();
        let (context, before) = (context(&home), files(&outside));
        for (operation, body) in [
            ("pools_save", json!({"name": "a"})),
            ("pools_save", json!({"id": ID, "name": "a"})),
            ("pools_delete", json!({"id": ID})),
        ] {
            let refused = call(&context, operation, &body);
            let pools = home.join("pools");
            let message = format!(
                "{} resolves outside the data root {}; refusing to write or delete there",
                pools.display(),
                home.display()
            );
            assert_eq!(
                (&refused["detail"][0]["code"], &refused["message"]),
                (&json!("outside_data_root"), &json!(message))
            );
        }
        assert_eq!(call(&context, "pools_show", &json!({"id": ID}))["name"], json!("自选"));
        assert!(files(&outside) == before);
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn a_pool_another_program_has_open_is_neither_gone_nor_damaged() {
        let (home, context, bytes) = home("pools-open");
        let file = home.join(format!("pools/{ID}.json"));
        let open = File::options().read(true).share_mode(0).open(&file).unwrap();
        is_closed(&context, "file_in_use", "正被别的程序打开");
        let listed = call(&context, "pools_list", &json!({}));
        assert_eq!(listed["unreadable"][0]["code"], json!("file_in_use"), "{listed}");
        drop(open);
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    /// Another program that lets it be read, but not be deleted or replaced.
    #[test]
    fn a_pool_another_program_reads_is_not_deleted_and_the_answer_says_so() {
        const READ: u32 = 1; // FILE_SHARE_READ
        let (home, context, _) = home("pools-shared");
        let before = files(&home);
        let open = File::options()
            .read(true)
            .share_mode(READ)
            .open(home.join(format!("pools/{ID}.json")))
            .unwrap();
        for (operation, body) in [
            ("pools_delete", json!({"id": ID})),
            ("pools_save", json!({"id": ID, "name": "a"})),
        ] {
            let refused = call(&context, operation, &body);
            let detail = &refused["detail"][0];
            assert_eq!(refused["name"], json!("LOCKED"), "{operation}: {refused}");
            assert_eq!(
                (&detail["code"], &detail["hint"]),
                (&json!("file_in_use"), &json!(null)), // Python's own answer: the page has a sentence for the code
                "{operation}: {refused}"
            );
        }
        drop(open);
        assert!(files(&home) == before);
        assert_eq!(
            call(&context, "pools_delete", &json!({"id": ID}))["name"],
            json!("自选")
        );
    }
}
