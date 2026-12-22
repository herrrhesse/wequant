//! The panel against Python's (tools/diff/panel_fixtures.py): the whole demo home exported to the App format, read
//! panel by panel; every matrix compared cell for cell by its sha256, and every error by its words.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wq_core::panel::{Load, Panel, PanelError};
use wq_store::date::{iso, parse_iso};
use wq_store::{Matrix, Store, VersionMeta, Writer, fields, sha256_hex};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/panel-fixtures");

/// The fixture's folder, or a failure that says how to generate it.
fn fixture() -> &'static Path {
    let root = Path::new(FIXTURE);
    for needed in ["data/manifest.json", "expected.json"] {
        assert!(
            root.join(needed).is_file(),
            "the test fixture {} is missing ({needed}): generate it with `uv run python -m tools.fixtures panel`",
            root.display(),
        );
    }
    root
}

/// A copy of the fixture's data directory: opening a version writes its reader lock, which must not land in the
/// source tree.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let to = std::env::temp_dir().join(format!("wq-panel-fixture-{}-{nanos}", std::process::id()));
        copy_dir(&fixture().join("data"), &to);
        Scratch(to)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn expected() -> Value {
    serde_json::from_slice(&fs::read(fixture().join("expected.json")).unwrap()).unwrap()
}

fn day(found: &Value) -> Option<i32> {
    found.as_str().map(|text| parse_iso(text).unwrap())
}

fn strings(found: &Value) -> Vec<String> {
    found
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

/// Loads a panel as load_panel(**load) does.
fn load<'s>(store: &'s Store, load: &Value) -> Result<Panel<'s>, PanelError> {
    let codes = load.get("codes").map(strings);
    Panel::load(
        store,
        Load {
            start: day(&load["start"]),
            end: day(&load["end"]),
            codes: codes.as_deref(),
            after: day(&load["after"]),
        },
    )
}

fn f64_digest(values: &[f64]) -> String {
    sha256_hex(&values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())
}

fn i64_digest<T: Copy + Into<i64>>(m: &Matrix<T>) -> String {
    sha256_hex(
        &m.data()
            .iter()
            .flat_map(|&v| v.into().to_le_bytes())
            .collect::<Vec<u8>>(),
    )
}

fn mask_digest(m: &Matrix<bool>) -> String {
    i64_digest(&m.map(u8::from))
}

#[test]
fn every_panel_reads_what_the_python_panel_reads() {
    let copy = Scratch::new();
    let store = Store::open(&copy.0).unwrap();
    let panels = expected()["panels"].as_array().unwrap().clone();
    let mut compared = 0;
    for case in &panels {
        let name = case["name"].as_str().unwrap();
        let panel = load(&store, &case["load"]).unwrap();
        assert_eq!(panel.codes(), strings(&case["codes"]), "{name}");
        let dates: Vec<String> = panel.dates().iter().map(|&d| iso(d)).collect();
        assert_eq!(dates, strings(&case["dates"]), "{name}");
        assert_eq!(json!(panel.calendar_offset()), case["calendar_offset"], "{name}");
        assert_eq!(panel.after(), day(&case["after"]), "{name}");
        for (key, digest) in case["f64"].as_object().unwrap() {
            let found = match key.as_str() {
                "factor" => panel.factor().unwrap().clone(),
                "limit_up_price" => panel.limit_up_price().unwrap().clone(),
                "limit_down_price" => panel.limit_down_price().unwrap().clone(),
                "on_bars:limit_up" => panel.on_bars(panel.limit_up().unwrap()).unwrap(),
                "on_bars:st" => panel.on_bars(panel.st().unwrap()).unwrap(),
                field => match field.strip_prefix("adj_") {
                    Some(price) => panel.adjusted(price).unwrap().clone(),
                    None => panel.raw(field).unwrap().clone(),
                },
            };
            assert_eq!(f64_digest(found.data()), *digest, "{name}: {key}");
            compared += 1;
        }
        for (key, digest) in case["i64"].as_object().unwrap() {
            let found = match key.as_str() {
                "status" => i64_digest(panel.status().unwrap()),
                "list_days" => i64_digest(panel.list_days().unwrap()),
                "delisting" => i64_digest(panel.delisting().unwrap()),
                "listed" => mask_digest(panel.listed().unwrap()),
                "traded" => mask_digest(panel.traded().unwrap()),
                "suspended" => mask_digest(panel.suspended().unwrap()),
                "missing" => mask_digest(panel.missing().unwrap()),
                "st" => mask_digest(panel.st().unwrap()),
                "st_known" => mask_digest(panel.st_known().unwrap()),
                "limit_known" => mask_digest(panel.limit_known().unwrap()),
                "limit_up" => mask_digest(panel.limit_up().unwrap()),
                "limit_down" => mask_digest(panel.limit_down().unwrap()),
                "limit_locked" => mask_digest(panel.limit_locked().unwrap()),
                other => {
                    let index = other.strip_prefix("member:").expect("a known i64 key");
                    i64_digest(&panel.member(index).unwrap())
                }
            };
            assert_eq!(found, *digest, "{name}: {key}");
            compared += 1;
        }
        let vectors = &case["vectors"];
        assert_eq!(json!(panel.boards()), vectors["boards"], "{name}");
        assert_eq!(json!(panel.exchanges()), vectors["exchanges"], "{name}");
        assert_eq!(json!(panel.named()), vectors["named"], "{name}");
        assert_eq!(json!(panel.list_days_bound()), vectors["list_days_bound"], "{name}");
        assert_eq!(json!(panel.delisting_days()), vectors["delisting_days"], "{name}");
        for (index, span) in case["index_span"].as_object().unwrap() {
            let found = panel.index_span(index).unwrap().map(|(a, b)| [iso(a), iso(b)]);
            assert_eq!(json!(found), *span, "{name}: span of {index}");
        }
        for (index, digest) in case["index_close"].as_object().unwrap() {
            assert_eq!(
                f64_digest(&panel.index_close(index).unwrap()),
                *digest,
                "{name}: close of {index}"
            );
        }
        for row in case["rows"].as_array().unwrap() {
            let found = match panel.row(day(&row["day"]).unwrap()) {
                Ok(at) => json!({"day": row["day"], "row": at}),
                Err(PanelError::NotInPanel { code, message }) => {
                    json!({"day": row["day"], "not_in_panel": code, "message": message})
                }
                Err(other) => panic!("{other}"),
            };
            assert_eq!(found, *row, "{name}");
        }
    }
    assert_eq!(panels.len(), 5, "every panel of the fixture");
    assert_eq!(compared, 5 * (17 + 15), "every matrix of every panel was compared");
}

/// Without codes a panel holds every code the version holds, sorted by code, as Python's panel orders them; the
/// App's axis orders them by first day, so the fixture's panel of every code tells the two apart.
#[test]
fn a_panel_of_every_code_is_in_python_s_column_order_not_the_axis_s() {
    let copy = Scratch::new();
    let store = Store::open(&copy.0).unwrap();
    let panel = Panel::load(&store, Load::default()).unwrap();
    let python = strings(&expected()["panels"][0]["codes"]);
    assert_eq!(panel.codes(), python);
    let securities = store.securities().unwrap();
    let held: Vec<&String> = store
        .codes()
        .iter()
        .zip(securities)
        .filter(|(_, s)| s.is_some())
        .map(|(c, _)| c)
        .collect();
    assert_eq!(
        held.len(),
        python.len(),
        "the version holds every code of Python's panel"
    );
    assert!(
        held.iter().zip(&python).any(|(axis, sorted)| *axis != sorted),
        "the axis order is Python's: the test proves nothing"
    );
}

#[test]
fn a_load_or_a_field_python_refuses_is_refused_in_python_s_words() {
    let copy = Scratch::new();
    let store = Store::open(&copy.0).unwrap();
    let expected = expected();
    for case in expected["load_errors"].as_array().unwrap() {
        let found = match load(&store, &case["load"]) {
            Ok(_) => panic!("{} loaded", case["load"]),
            Err(PanelError::NotInPanel { code, message }) => {
                json!({"load": case["load"], "not_in_panel": code, "message": message})
            }
            Err(PanelError::Invalid(message)) => json!({"load": case["load"], "invalid": message}),
            Err(other) => panic!("{other}"),
        };
        assert_eq!(found, *case);
    }
    let codes = vec!["688013.SH".to_string(), "600070.SH".to_string()];
    let panel = Panel::load(
        &store,
        Load {
            codes: Some(&codes),
            ..Load::default()
        },
    )
    .unwrap();
    for case in expected["fields"].as_array().unwrap() {
        let field = case["field"].as_str().unwrap();
        let found = match case["method"].as_str().unwrap() {
            "raw" => panel.raw(field).map(|_| ()),
            _ => panel.adjusted(field).map(|_| ()),
        };
        let Err(PanelError::Invalid(message)) = found else {
            panic!("{case} read")
        };
        assert_eq!(message, case["invalid"].as_str().unwrap());
    }
    assert_eq!(expected["load_errors"].as_array().unwrap().len(), 7);
}

/// Commits a version of root that keeps every file and grid of the current one but changed, which put writes anew.
fn commit_changing(root: &Path, changed: &str, put: impl FnOnce(&Store, &mut Writer)) {
    let base = Store::open(root).unwrap();
    let doc = base.doc();
    let mut writer = Writer::begin(root).unwrap();
    for key in doc.files.keys().chain(doc.grid.keys()).filter(|key| *key != changed) {
        writer.keep(key).unwrap();
    }
    put(&base, &mut writer);
    writer.commit(VersionMeta::new("test")).unwrap();
}

/// The App's axis keeps a code its version no longer holds (securities null there, docs/app-format.md); it is no code
/// of the version's panels: not among every code, and unknown when asked for.
#[test]
fn a_code_on_the_axis_the_version_does_not_hold_is_not_in_its_panel() {
    let copy = Scratch::new();
    let dropped = "600070.SH";
    commit_changing(&copy.0, fields::SECURITIES, |base, writer| {
        let mut securities = base.securities().unwrap().to_vec();
        securities[base.column_of(dropped).unwrap()] = None;
        writer.put_securities(&securities).unwrap();
    });
    let store = Store::open(&copy.0).unwrap();
    assert!(store.column_of(dropped).is_some(), "the axis keeps the code");
    let every = Panel::load(&store, Load::default()).unwrap();
    assert_eq!(
        every.codes().len(),
        store.securities().unwrap().iter().flatten().count()
    );
    assert!(!every.codes().iter().any(|code| code == dropped));
    let asked = vec![dropped.to_string()];
    let Err(PanelError::NotInPanel { code, message }) = Panel::load(
        &store,
        Load {
            codes: Some(&asked),
            ..Load::default()
        },
    ) else {
        panic!("{dropped} is in a panel of a version that does not hold it");
    };
    assert_eq!(
        (code, message.as_str()),
        ("unknown_code", "unknown codes: ['600070.SH']")
    );
}

/// limit_up and limit_down are a close at the limit price, not past it (Python's ==): a close above the up limit or
/// below the down limit, which the App's checks would void but a version can hold, is at neither.
#[test]
fn a_close_past_a_limit_is_at_neither_limit() {
    let copy = Scratch::new();
    let code = "000071.SZ";
    let (above, below) = (100, 101); // two rows where a limit applies
    commit_changing(&copy.0, "close", |base, writer| {
        let all = 0..base.calendar().len();
        let col = base.column_of(code).unwrap();
        let state = base
            .field::<i8>("limit_state")
            .unwrap()
            .matrix_cols(all.clone(), &[col])
            .unwrap();
        assert!([above, below].iter().all(|&row| state.get(row, 0) == fields::LIMITED));
        let mut close = base.field::<i32>("close").unwrap().matrix(all.clone()).unwrap();
        let up = base
            .field::<i32>("limit_up")
            .unwrap()
            .matrix_cols(all.clone(), &[col])
            .unwrap();
        let down = base
            .field::<i32>("limit_down")
            .unwrap()
            .matrix_cols(all, &[col])
            .unwrap();
        close.set(above, col, up.get(above, 0) + 10);
        close.set(below, col, down.get(below, 0) - 10);
        writer.put_field("close", &close).unwrap();
    });
    let store = Store::open(&copy.0).unwrap();
    let asked = vec![code.to_string()];
    let panel = Panel::load(
        &store,
        Load {
            codes: Some(&asked),
            ..Load::default()
        },
    )
    .unwrap();
    let close = panel.raw("close").unwrap();
    assert!(close.get(above, 0) > panel.limit_up_price().unwrap().get(above, 0));
    assert!(close.get(below, 0) < panel.limit_down_price().unwrap().get(below, 0));
    assert!(!panel.limit_up().unwrap().get(above, 0));
    assert!(!panel.limit_down().unwrap().get(below, 0));
}
