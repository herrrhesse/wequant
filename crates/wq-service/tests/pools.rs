//! Stock pools: how pasted text is read, and what the App does with pools on data and with files the system closes. The
//! usual answers, and the files of a pool, are in answers.rs.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::home::{Home, Stock, weekdays};
use common::{call, detail, files, homes};
use serde_json::{Value, json};
use wq_service::Context;
use wq_service::models::ParseReason;
use wq_service::pools::parse::{Stocks, parse};

const ID: &str = "p-0000aaaa";

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// A home whose data has 600000.SH 甲, and 000001.SZ and 000002.SZ with one name.
fn on_data(name: &str) -> (PathBuf, Context) {
    let home = common::folder(name);
    let stock = |code, name| Stock::new(code, name, &[10.0, 11.0]);
    let stocks = vec![
        stock("000001.SZ", "同名"),
        stock("000002.SZ", "同名"),
        stock("600000.SH", "甲"),
    ];
    Home::new(weekdays("2025-01-06", 2), stocks).write(&home);
    let context = context(&home);
    (home, context)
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

/// 600000.SH 甲, 600001.SH 乙, 600002.SH without a name, and 000001.SZ and 000002.SZ with one name.
fn stocks() -> Stocks {
    let named = [
        ("600000.SH", Some("甲")),
        ("600001.SH", Some("乙")),
        ("600002.SH", None),
        ("000001.SZ", Some("同名")),
        ("000002.SZ", Some("同名")),
    ];
    named
        .map(|(code, name)| (code.to_string(), name.map(String::from)))
        .into()
}

#[test]
fn a_stock_is_named_by_its_code_in_any_usual_form_or_by_its_name() {
    for item in [
        "600000",
        "600000.SH",
        "600000.sh",
        "sh600000",
        "SH.600000",
        "sh600000.SH",
        "甲",
    ] {
        assert_eq!(parse(item, &stocks()).codes, ["600000.SH"], "{item}");
    }
}

#[test]
fn a_list_is_split_at_white_space_and_separators_and_a_stock_named_again_is_a_duplicate() {
    let parsed = parse(
        "\u{feff}600001，乙;000001；600002、sh600001|甲\u{3000}600000\r\n",
        &stocks(),
    );
    assert_eq!(
        parsed.codes,
        ["600001.SH", "000001.SZ", "600002.SH", "600000.SH"],
        "as first named"
    );
    assert_eq!(parsed.duplicates, ["乙", "sh600001", "600000"]);
    assert_eq!(parsed.unparsed, []);
}

#[test]
fn an_item_that_names_no_one_stock_says_why() {
    for (item, reason) in [
        ("代码", ParseReason::Header),
        ("Symbol", ParseReason::Header),
        ("600000.SZ", ParseReason::NotFound), // the other exchange's
        ("600999", ParseReason::NotFound),
        ("60000", ParseReason::NotFound),
        ("6000000", ParseReason::NotFound),
        ("丙", ParseReason::NotFound),
        ("sh000300", ParseReason::NotAStock),
        ("510300", ParseReason::NotAStock),
        ("430047", ParseReason::Beijing),
        ("600000.BJ", ParseReason::Beijing),
    ] {
        let parsed = parse(item, &stocks());
        let unparsed = &parsed.unparsed[0];
        assert_eq!((unparsed.item.as_str(), &unparsed.reason), (item, &reason));
        assert!(unparsed.candidates.is_empty(), "{item}");
    }
    let shared = parse("同名", &stocks()).unparsed.remove(0);
    assert_eq!(
        (shared.reason, shared.candidates),
        (ParseReason::Ambiguous, vec!["000001.SZ".into(), "000002.SZ".into()])
    );
}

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
    let (home, context) = on_data("pools-on-data");
    let codes = ["600000.SH", "000001.SZ", "600999.SH"];
    let saved = call(&context, "pools_save", &json!({"name": "新的", "codes": codes}));
    let named =
        json!([{"code": codes[0], "name": "甲"}, {"code": codes[1], "name": "同名"}, {"code": codes[2], "name": null}]);
    assert_eq!(
        (&saved["stocks"], &saved["missing"]),
        (&named, &json!([codes[2]])),
        "{saved}"
    );
    let text = "代码,名称\n600000,甲\n999999\n同名";
    let imported = call(&context, "pools_import", &json!({"name": "导入", "text": text}));
    let pool = &imported["pool"];
    assert_eq!(pool["stocks"], json!([{"code": codes[0], "name": "甲"}]), "{imported}");
    assert_eq!(imported["duplicates"], json!(["甲"]));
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
    let (_, context) = on_data("pools-round-trip");
    let codes = json!(["600000.SH", "000001.SZ"]);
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
    let (home, context, _) = home("pools-broken-data");
    homes::growing(3).write(&home);
    fs::write(home.join("versions/1.json"), "{").unwrap();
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
    let home = homes::versions("pools-index-names", 2);
    fs::write(home.join("versions/2.json"), "{").unwrap();
    let older = json!({"index": "000300.SH", "data_version": 1});
    let refused = call(&context(&home), "pools_from_index", &older);
    assert_eq!(detail(&refused).0, "data_root_incomplete", "{refused}");
}

/// WeQuant writes neither.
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

    /// Reading through the link is fine.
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
                (&json!("file_in_use"), &json!(null)), // the page has a sentence for the code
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
