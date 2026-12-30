//! What runs_list, runs_show, runs_report and runs_diff answer of a file
//! that does not read, of the App's own runs, of one computed by rules that have changed since. The runs are those of
//! the demo market (common/homes.rs), or made of them.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use wq_core::canonical::digest;
use wq_core::record::{Exit, Use, parts};
use wq_service::Context;
use wq_service::json::{JsonValue, form_of};
use wq_service::pyjson::loads;
use wq_service::runs::{Archive, Seen};
use wq_store::{RecordFile, Store, record_bytes};

mod common;

use common::{call, detail, frames, homes, while_closed};

fn context(home: &Path) -> Context {
    Context {
        home: Some(home.to_path_buf()),
        ..Context::default()
    }
}

/// The ids of a home's runs, as the list has them.
fn ids(home: &Path) -> Vec<String> {
    let rows = call(&context(home), "runs_list", &json!({}))["rows"].clone();
    let id = |row: &Value| row["id"].as_str().unwrap().to_string();
    rows.as_array().unwrap().iter().map(id).collect()
}

fn path_of(home: &Path, id: &str) -> PathBuf {
    home.join("runs").join(format!("{id}.wqrun"))
}

fn show(home: &Path, id: &str) -> Value {
    call(&context(home), "runs_show", &json!({"id": id}))
}

/// The list's row of a run.
fn row(home: &Path, id: &str) -> Value {
    let rows = call(&context(home), "runs_list", &json!({}))["rows"].clone();
    let found = rows.as_array().unwrap().iter().find(|row| row["id"] == id);
    found.unwrap_or_else(|| panic!("no {id} in {rows}")).clone()
}

/// A run saved in home, the newest there with its run.json and made.json changed by change: its id.
fn saved(home: &Path, change: impl FnOnce(&mut Value, &mut Value)) -> String {
    saved_with(home, change, vec![])
}

/// So, with the tables given for its own.
fn saved_with(home: &Path, change: impl FnOnce(&mut Value, &mut Value), tables: Vec<(&str, Vec<u8>)>) -> String {
    let file = RecordFile::open(&path_of(home, &ids(home)[0])).unwrap();
    let read = |name: &str| file.part(name).unwrap().unwrap().into_owned();
    let document = |name: &str| loads(&String::from_utf8(read(name)).unwrap()).unwrap().to_serde();
    let (mut run, mut made) = (document("run.json"), document("made.json"));
    change(&mut run, &mut made);
    let id = digest(&form_of(&JsonValue::from(run["inputs"].clone())));
    run["id"] = json!(id);
    let mut parts = tables;
    let kept = file.parts().iter().map(|part| part.name.as_str());
    let kept: Vec<&str> = kept.filter(|name| parts.iter().all(|(of, _)| of != name)).collect();
    parts.extend(kept.into_iter().map(|name| match name {
        "run.json" => (name, run.to_string().into_bytes()),
        "made.json" => (name, made.to_string().into_bytes()),
        name => (name, read(name)),
    }));
    Archive::new(home).save(&id, &record_bytes(&parts).unwrap()).unwrap();
    id
}

/// The file with byte n another: a newer format's (byte 8), or damaged.
fn with_byte(path: &Path, n: usize, byte: u8) {
    let mut bytes = fs::read(path).unwrap();
    bytes[n] = byte;
    fs::write(path, bytes).unwrap();
}

/// Each by its code, at the id asked for, and in the words the list has: whatever page or strategy that is asked for,
/// and without counting them.
#[test]
fn a_file_that_does_not_read_is_named_by_the_list_as_the_others_refuse_it() {
    let home = homes::demo("runs-unread");
    let all = ids(&home);
    let [damaged, newer, copied, ..] = &all[..] else {
        panic!("{all:?}")
    };
    with_byte(&path_of(&home, damaged), 80, 0xff);
    with_byte(&path_of(&home, newer), 8, 0xff);
    let copy = home.join("runs").join("a copy.wqrun");
    fs::copy(path_of(&home, copied), &copy).unwrap();
    for file in [path_of(&home, damaged), path_of(&home, newer), copy] {
        let written = UNIX_EPOCH + Duration::from_secs(1_772_600_767);
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(written).unwrap();
    }
    let page = call(
        &context(&home),
        "runs_list",
        &json!({"limit": 1, "strategy_hash": "0".repeat(16)}),
    );
    assert_eq!((&page["total"], &page["rows"]), (&json!(0), &json!([])));
    let page = call(&context(&home), "runs_list", &json!({"limit": 1}));
    assert_eq!(page["total"], all.len() - 2);
    let unreadable = page["unreadable"].as_array().unwrap();
    let mut expected = vec![
        (format!("{damaged}.wqrun"), json!(damaged), "bad_file"),
        (format!("{newer}.wqrun"), json!(newer), "saved_by_newer"),
        ("a copy.wqrun".to_string(), Value::Null, "bad_name"),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(unreadable.len(), expected.len(), "{unreadable:?}");
    for (found, (file, id, code)) in unreadable.iter().zip(&expected) {
        assert_eq!(
            (&found["file"], &found["id"], &found["code"]),
            (&json!(file), id, &json!(code))
        );
        assert_eq!(
            found["bytes"],
            fs::metadata(home.join("runs").join(file)).unwrap().len()
        );
        assert_eq!(found["modified_at"], "2026-03-04T05:06:07+00:00");
    }
    let hint = |id: &str| unreadable.iter().find(|found| found["id"] == id).unwrap()["hint"].clone();
    for (id, code) in [(damaged, "bad_file"), (newer, "saved_by_newer")] {
        for operation in [
            "runs_show",
            "runs_report",
            "runs_orders",
            "runs_anomalies",
            "runs_trades",
        ] {
            let answer = call(&context(&home), operation, &json!({"id": id}));
            assert_eq!(
                detail(&answer),
                (code, &json!(["id"]), hint(id).as_str().unwrap()),
                "{operation}"
            );
        }
        let answer = call(&context(&home), "runs_diff", &json!({"a": copied, "b": id}));
        assert_eq!(detail(&answer), (code, &json!(["b"]), hint(id).as_str().unwrap()));
    }
}

/// Its strategy has a field this program does not know. Beside an algorithm of a newer version it is a newer program's;
/// without one no program wrote it.
#[test]
fn a_run_of_a_strategy_only_a_newer_program_opens_is_no_damaged_one() {
    let home = homes::demo("runs-newer-strategy");
    let with = |versions: fn(&mut Value)| {
        saved(&home, |run, _| {
            run["inputs"]["description"]["strategy"]["mood"] = json!("calm");
            versions(&mut run["inputs"]["versions"]);
        })
    };
    assert_eq!(detail(&show(&home, &with(|_| ()))).0, "bad_file");
    let newer = with(|versions| versions["strategy"] = json!(1000));
    let hint = "这条回测记录是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
    let answer = show(&home, &newer);
    assert_eq!(detail(&answer), ("saved_by_newer", &json!(["id"]), hint));
    assert_eq!(row(&home, &newer)["rerunnable"], false);
}

/// The system does not let it be read now: it is there, and neither damaged nor unknown. The list has not shown it
/// before.
#[test]
fn a_run_that_may_not_be_read_is_named_and_refused_as_such() {
    let home = homes::demo("runs-closed");
    let files = fs::read_dir(home.join("runs")).unwrap();
    let id = files.map(|file| file.unwrap().path()).min().unwrap();
    let id = id.file_stem().unwrap().to_str().unwrap().to_string();
    let (page, shown) = while_closed(&path_of(&home, &id), || {
        (call(&context(&home), "runs_list", &json!({})), show(&home, &id))
    });
    let code = if cfg!(windows) { "file_in_use" } else { "no_access" };
    assert_eq!(
        (&page["unreadable"][0]["id"], &page["unreadable"][0]["code"]),
        (&json!(id), &json!(code))
    );
    assert_eq!(detail(&shown).0, code);
    assert!(home.join("settings.json").is_file(), "it pins a run");
    let listed = while_closed(&home.join("settings.json"), || {
        call(&context(&home), "runs_list", &json!({}))
    });
    assert_eq!(
        listed["detail"][0]["code"], code,
        "which runs are pinned is not known: {listed}"
    );
}

/// Its file is the same, so it does not go from the page while, say, another program copies it: what opens the run
/// says why it cannot. A clean-up reads every file, and deletes none it cannot read.
#[test]
fn a_listed_run_that_may_not_be_read_any_more_stays_in_the_list_and_on_the_disk() {
    let home = homes::demo("runs-closed-later");
    let (archive, seen) = (Archive::new(&home), Seen::new()); // runs_list's own is shared by the tests beside this one
    let list = || {
        let found = archive.listed_again(&seen, SystemTime::now()).unwrap();
        let ids = found.runs.iter().map(|run| run.about.id.clone());
        (ids.collect::<Vec<_>>(), found.unreadable.len())
    };
    fs::write(home.join("settings.json"), r#"{"runs_limit_gb": 0.000001}"#).unwrap(); // and no pins
    let before = list();
    let oldest = before.0[0].clone();
    let (after, shown, cleaned) = while_closed(&path_of(&home, &oldest), || {
        (
            list(),
            show(&home, &oldest),
            call(&context(&home), "storage_cleanup", &json!({})),
        )
    });
    assert_eq!(after, before);
    let code = if cfg!(windows) { "file_in_use" } else { "no_access" };
    assert_eq!(detail(&shown).0, code);
    assert_eq!(cleaned["runs_removed"], json!(before.0[1..]), "{cleaned}");
    assert_eq!(list().0, [oldest]);
}

/// The list reads no table, so a run whose tables are damaged is in it; it is refused once it is opened.
#[test]
fn a_run_with_a_damaged_table_is_refused_when_it_is_opened() {
    let home = homes::demo("runs-table");
    let id = ids(&home).remove(0);
    let last = fs::metadata(path_of(&home, &id)).unwrap().len() as usize - 9;
    with_byte(&path_of(&home, &id), last, 0x5a);
    assert_eq!(row(&home, &id)["id"], id);
    assert_eq!(detail(&show(&home, &id)).0, "bad_file");
}

/// Its sha256 is right, so it is no accident of a disk; none of its numbers can be told.
#[test]
fn a_run_of_no_days_is_refused_as_damaged_by_all_that_open_it() {
    let home = homes::demo("runs-no-days");
    let newest = Archive::new(&home).open(&ids(&home)[0]).unwrap();
    let mut found = frames(newest.tables().unwrap());
    let ledger = &mut found.ledger;
    ledger.daily.truncate(1);
    (ledger.positions, ledger.orders, ledger.delisted) = (vec![], vec![], vec![]);
    found.benchmark = found.benchmark.map(|closes| closes[..1].to_vec());
    (found.picks, found.funnel, found.decisions) = (vec![], vec![], vec![]);
    (found.anomalies, found.exits) = (vec![], None);
    let tables = parts(&found).unwrap();
    let id = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        tables,
    );
    for operation in ["runs_show", "runs_report"] {
        let answer = call(&context(&home), operation, &json!({"id": id}));
        assert_eq!(detail(&answer).0, "bad_file", "{operation}");
    }
}

/// An order on a stock's anomalous day, the seq-th of the run.
fn on_an_anomaly(level: &str, seq: u32) -> Use {
    Use {
        row: 1,
        col: 0,
        channel: "fill".into(),
        anomaly_date: 19_000,
        kind: "event_added".into(),
        class: "adjustment".into(),
        level: level.into(),
        root: None,
        full_history: None,
        decision: None,
        order_status: Some("filled".into()),
        seq,
        value: None,
        share: None,
    }
}

/// The newest run's tables, but these uses of anomalous data.
fn with_uses(home: &Path, uses: Vec<Use>) -> Vec<(&'static str, Vec<u8>)> {
    let newest = Archive::new(home).open(&ids(home)[0]).unwrap();
    let mut found = frames(newest.tables().unwrap());
    found.anomalies = uses;
    parts(&found).unwrap()
}

/// A use of data the run was to leave out is one that leaving out the day cannot take back; a notice never is.
#[test]
fn the_uses_of_the_levels_a_run_leaves_out_are_told() {
    let home = homes::demo("runs-left-out");
    let levels = ["error", "suspicious", "suspicious", "notice"];
    let uses = with_uses(&home, levels.map(|level| on_an_anomaly(level, 0)).to_vec());
    for (anomalies, suspicious, unavoidable) in
        [("flag", false, 0), ("exclude_day", false, 1), ("exclude_day", true, 3)]
    {
        let data = json!({"anomalies": anomalies, "exclude_suspicious": suspicious});
        let id = saved_with(
            &home,
            |run, _| run["inputs"]["description"]["data"] = data,
            uses.clone(),
        );
        let shown = &show(&home, &id)["anomalies"];
        assert_eq!(shown["unavoidable"], unavoidable, "{anomalies} {suspicious}");
    }
}

/// runs_anomalies has the others.
#[test]
fn a_run_counts_every_use_of_anomalous_data_and_shows_the_first_20() {
    let home = homes::demo("runs-uses");
    let uses = with_uses(&home, (0..21).map(|seq| on_an_anomaly("error", seq)).collect());
    let id = saved_with(&home, |run, _| run["inputs"]["description"]["cash"] = json!(1e5), uses);
    let shown = &show(&home, &id)["anomalies"];
    let sample: Vec<u64> = shown["sample"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["seq"].as_u64().unwrap())
        .collect();
    assert_eq!((&shown["fills"], sample), (&json!(21), (0..20).collect()));
}

/// Of two holdings of the same value the one with the lower code comes first, whichever the record has first.
#[test]
fn a_day_s_holdings_are_listed_by_value_and_then_by_code() {
    let home = homes::demo("runs-same-value");
    let newest = Archive::new(&home).open(&ids(&home)[0]).unwrap();
    let mut found = frames(newest.tables().unwrap());
    let last = found.ledger.positions.last().unwrap().row;
    let mut held: Vec<_> = found
        .ledger
        .positions
        .iter_mut()
        .filter(|one| one.row == last)
        .collect();
    assert!(held.len() > 2, "{held:?}");
    held[0].value = 1.0;
    held.iter_mut().skip(1).for_each(|one| one.value = 2.0);
    let mut expected: Vec<String> = held.iter().skip(1).map(|one| found.codes[one.col].clone()).collect();
    expected.sort();
    expected.push(found.codes[held[0].col].clone());
    let date = wq_store::date::iso(found.dates[last]);
    let tables = parts(&found).unwrap();
    let id = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        tables,
    );
    let day = call(&context(&home), "runs_day", &json!({"id": id, "date": date}));
    let listed: Vec<&str> = day["positions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["code"].as_str().unwrap())
        .collect();
    assert_eq!(listed, expected);
}

/// A stock that could not be sold in time has been held for longer than the most.
#[test]
fn an_order_for_the_longest_time_held_tells_the_days_and_the_most() {
    let home = homes::demo("runs-max-hold");
    let archive = Archive::new(&home);
    let all = ids(&home)
        .into_iter()
        .map(|id| frames(archive.open(&id).unwrap().tables().unwrap()));
    let is_marked = |exit: &Exit| &*exit.rule == "max_hold";
    let mut found = all
        .into_iter()
        .find(|run| run.exits.iter().flatten().any(is_marked))
        .expect("a run with such a sale");
    for exit in found.exits.iter_mut().flatten().filter(|exit| is_marked(exit)) {
        (exit.days, exit.limit) = (Some(17), Some(15));
    }
    let tables = parts(&found).unwrap();
    let id = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        tables,
    );
    let first = found.exits.iter().flatten().find(|exit| is_marked(exit)).unwrap().row;
    let start = wq_store::date::iso(found.dates[first]);
    let page = call(
        &context(&home),
        "runs_orders",
        &json!({"id": id, "limit": 500, "start": start}),
    );
    let rows = page["rows"].as_array().unwrap();
    let told: Vec<&Value> = rows
        .iter()
        .filter(|row| row["cause"] == "max_hold")
        .map(|row| &row["cause_params"])
        .collect();
    assert!(!told.is_empty(), "{page}");
    assert!(
        told.iter()
            .all(|params| (&params["days"], &params["limit"]) == (&json!(17), &json!(15))),
        "{told:?}"
    );
}

/// Another version of WeQuant may have had other metrics.
#[test]
fn a_metric_that_only_one_of_two_runs_has_differs_between_them() {
    let home = homes::demo("runs-metrics");
    let old = ids(&home).remove(0);
    let metric = |unit: &str, value: Value| json!({"value": value, "unit": unit, "reason": null});
    let metrics = json!({"metrics": {"trading_days": metric("days", json!(3)), "fresh": metric("ratio", json!(0.5))}});
    let new = saved_with(
        &home,
        |run, _| run["inputs"]["description"]["cash"] = json!(1e5),
        vec![("metrics.json", metrics.to_string().into_bytes())],
    );
    let differ = |a: &str, b: &str| {
        let found = call(&context(&home), "runs_diff", &json!({"a": a, "b": b}));
        let mut metrics = found["metrics"].as_array().into_iter().flatten();
        let fresh = metrics.find(|one| one["name"] == "fresh");
        fresh.unwrap_or_else(|| panic!("{found}")).clone()
    };
    let expected = |a: Value, b: Value| json!({"name": "fresh", "unit": "ratio", "a": a, "b": b});
    assert_eq!(differ(&old, &new), expected(Value::Null, json!(0.5)));
    assert_eq!(differ(&new, &old), expected(json!(0.5), Value::Null));
}

/// By the version file it read, not by its number: another data folder has other versions of the same numbers.
#[test]
fn a_run_of_the_app_can_be_run_again_while_the_very_data_it_read_is_kept() {
    let home = homes::demo("runs-again");
    let data = Store::open(&home).unwrap();
    let key = data.digest().to_string();
    for (version, key, again) in [
        (data.id(), &key, true),
        (data.id(), &"0".repeat(64), false),
        (99, &key, false),
    ] {
        let id = saved(&home, |run, made| {
            run["inputs"]["data_key"] = json!(key);
            run["inputs"]["description"]["cash"] = json!(1e5 + version as f64); // another run for each
            made["from"] = json!("app");
            made["store_version"] = json!(version);
        });
        let row = row(&home, &id);
        assert_eq!(row["rerunnable"], again, "{version} {key}");
        assert_eq!((row.get("from_python"), row.get("outdated")), (None, None), "{row}");
        assert_eq!(show(&home, &id)["rerunnable"], again);
    }
}

/// Run again, it would come out otherwise, though its data is there.
#[test]
fn a_run_by_rules_that_have_changed_since_says_so_and_is_not_run_again() {
    let home = homes::demo("runs-outdated");
    let data = Store::open(&home).unwrap();
    for (from, converted) in [("app", Value::Null), ("python", json!(true))] {
        let id = saved(&home, |run, made| {
            run["inputs"]["data_key"] = json!(data.digest());
            run["inputs"]["versions"]["execution"] = json!(1);
            made["from"] = json!(from);
            made["store_version"] = json!(data.id());
        });
        for found in [row(&home, &id), show(&home, &id)] {
            assert_eq!(
                (&found["from_python"], &found["outdated"], &found["rerunnable"]),
                (&converted, &json!(true), &json!(false))
            );
        }
    }
}

/// None is made up: the rules may have changed since.
#[test]
fn a_run_whose_fees_were_not_recorded_says_so_and_shows_none() {
    let home = homes::demo("runs-fees");
    let before = show(&home, &ids(&home)[0]);
    let id = saved(&home, |run, _| {
        run["fees"] = Value::Null;
        run["inputs"]["description"]["cash"] = json!(1e5);
    });
    let shown = show(&home, &id);
    assert_eq!(shown["fees"], json!([]));
    let mut warnings = before["warnings"].as_array().unwrap().clone();
    warnings.push(shown["warnings"].as_array().unwrap().last().unwrap().clone());
    assert_eq!(shown["warnings"], json!(warnings));
    assert_eq!(warnings.last().unwrap()["code"], "fees_unknown");
}

/// The version in use may be damaged, or there may be none: what a run says of itself needs no data. Only the names of
/// its stocks come from there.
#[test]
fn runs_are_read_without_their_data() {
    let home = homes::demo("runs-no-data");
    let id = ids(&home).remove(0);
    let day = show(&home, &id)["end"].clone();
    let asked = [
        ("runs_list", json!({})),
        ("runs_show", json!({"id": id})),
        ("runs_orders", json!({"id": id, "limit": 500})),
        ("runs_day", json!({"id": id, "date": day})),
        ("runs_anomalies", json!({"id": id})),
        ("runs_trades", json!({"id": id, "limit": 500})),
    ];
    let answers = || {
        asked
            .each_ref()
            .map(|(operation, body)| call(&context(&home), operation, body))
    };
    let mut with_data = answers();
    fs::write(home.join("manifest.json"), "{").unwrap();
    let named = with_data.iter_mut().map(unnamed).sum::<usize>();
    assert!(named > 0, "no stock had a name");
    assert_eq!(answers(), with_data);
}

/// The answer with every stock's name taken out: how many there were.
fn unnamed(answer: &mut Value) -> usize {
    let mut names = 0;
    for rows in ["rows", "positions", "decisions", "orders"] {
        for row in answer.get_mut(rows).and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(name) = row.get_mut("name") {
                names += usize::from(!name.is_null());
                *name = Value::Null;
            }
        }
    }
    names
}

/// The lines of a CSV file of runs_table_export, each its cells; none of them has a comma of its own here.
fn table(home: &Path, request: &Value) -> Vec<Vec<String>> {
    let written = call(&context(home), "runs_table_export", request);
    let text = fs::read_to_string(written["path"].as_str().unwrap_or_else(|| panic!("{written}"))).unwrap();
    let lines = text.strip_prefix('\u{feff}').unwrap().strip_suffix("\r\n").unwrap();
    let lines: Vec<Vec<String>> = lines
        .split("\r\n")
        .map(|line| line.split(',').map(String::from).collect())
        .collect();
    assert_eq!(written["rows"], lines.len() - 1, "without the header");
    lines
}

/// The numbers of an answer's row, as the file has them.
fn cells(row: &Value, names: &[&str]) -> Vec<String> {
    let cell = |name: &&str| match &row[*name] {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        number => number.as_f64().unwrap().to_string(),
    };
    names.iter().map(cell).collect()
}

#[test]
fn a_run_s_orders_are_written_as_the_page_has_them() {
    let home = homes::demo("runs-orders-table");
    let id = ids(&home).remove(0);
    let page = |body: Value| call(&context(&home), "runs_orders", &body)["rows"].clone();
    let lines = table(&home, &json!({"id": id, "table": "orders"}));
    let rows = page(json!({"id": id, "limit": 500}));
    let rows = rows.as_array().unwrap();
    assert!(!rows.is_empty() && rows.len() < 500);
    assert_eq!(lines.len(), rows.len() + 1);
    let numbers = [
        "shares",
        "price",
        "value",
        "commission",
        "stamp_tax",
        "transfer_fee",
        "slippage",
    ];
    for (line, row) in lines[1..].iter().zip(rows) {
        assert_eq!(line[..3], cells(row, &["date", "code", "name"]));
        assert_eq!(line[3], if row["side"] == "buy" { "买" } else { "卖" });
        let whole = row["requested"].is_null();
        assert_eq!(line[5] == "全部持仓", whole, "{line:?}");
        assert_eq!(line[6..13], cells(row, &numbers));
        assert_eq!(line[14].is_empty(), row["reason"].is_null(), "{line:?}");
    }
    let first = &rows[0];
    let bought = format!("新进入持有名单买入（排第 {} 名）", first["cause_params"]["rank"]);
    assert_eq!((&first["cause"], &lines[1][13]), (&json!("enter"), &bought));

    let missed: Vec<&Value> = rows.iter().filter(|row| row["reason"] == "limit_up").collect();
    let request = json!({"id": id, "table": "orders", "status": "rejected", "reason": "limit_up"});
    assert_eq!(table(&home, &request).len(), missed.len() + 1);
}

/// 5.35 rather than 5.350000000000001 for a weight of 0.0535.
#[test]
fn what_a_run_held_each_day_is_written_as_the_page_has_it() {
    let home = homes::demo("runs-positions-table");
    let id = ids(&home).remove(0);
    let lines = table(&home, &json!({"id": id, "table": "positions"}));
    let shown = show(&home, &id);
    let days = shown["daily"].as_array().unwrap();
    let held: u64 = days.iter().map(|day| day["positions"].as_u64().unwrap()).sum();
    assert_eq!(lines.len() as u64, held + 1);
    assert!(lines[1..].is_sorted_by_key(|line| &line[0]));
    let day = &lines[lines.len() / 2][0];
    let on_the_day = lines.iter().filter(|line| line[0] == *day);
    let shown = call(&context(&home), "runs_day", &json!({"id": id, "date": day}))["positions"].clone();
    let shown = shown.as_array().unwrap();
    assert_eq!(on_the_day.clone().count(), shown.len());
    for (line, row) in on_the_day.zip(shown) {
        assert_eq!(line[1..5], cells(row, &["code", "name", "shares", "value"]));
        let (written, weight) = (line[5].parse::<f64>().unwrap(), row["weight"].as_f64().unwrap());
        assert!(
            (written - weight * 100.0).abs() < 1e-9 && line[5].len() < 14,
            "{line:?}"
        );
    }
    let refused = json!({"id": id, "table": "positions", "status": "rejected"});
    let refused = call(&context(&home), "runs_table_export", &refused);
    assert_eq!(
        (detail(&refused).0, detail(&refused).1),
        ("requires", &json!(["status"]))
    );
}

/// What is kept of the run opened last is of its file as it is now.
#[test]
fn a_run_opened_again_is_read_again_once_its_file_changed_or_is_gone() {
    let home = homes::demo("runs-last");
    let id = ids(&home).remove(0);
    let orders = || call(&context(&home), "runs_orders", &json!({"id": id}));
    let before = File::options().write(true).open(path_of(&home, &id)).unwrap();
    before
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_772_600_767))
        .unwrap();
    drop(before);
    let first = orders();
    assert_eq!(orders(), first);
    let last = fs::metadata(path_of(&home, &id)).unwrap().len() as usize - 9;
    with_byte(&path_of(&home, &id), last, 0x5a);
    assert_eq!(detail(&orders()).0, "bad_file");
    fs::remove_file(path_of(&home, &id)).unwrap();
    assert_eq!(orders()["detail"][0]["code"], "unknown_run");
}
