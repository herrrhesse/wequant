//! `wq rederive` and `wq validate` run as the program on a copy of the merge fixtures' overrides scenario: its
//! expected folder holds version 3, derived with an overrides file that names one code (600020.SH, forced), and the
//! malformed file of the update that stopped after it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SCENARIO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../wq-data/tests/merge-fixtures/overrides/expected"
);
const MERGER: &str = "[\"600020.SH\"]\nkind = \"merger\"\nevidence = \"公告\"\nsource = \"交易所\"\n";
const WARNING: &str = "warning: overrides/delisting.toml";

fn wq(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wq")).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A fresh copy of the scenario's folder, named for the test.
fn copy(name: &str) -> PathBuf {
    let from = Path::new(SCENARIO);
    assert!(
        from.join("manifest.json").is_file(),
        "the merge fixtures are missing ({SCENARIO}): generate them with `uv run python -m tools.fixtures merge`"
    );
    let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wq-cli-{name}"));
    let _ = fs::remove_dir_all(&to);
    copy_dir(from, &to);
    to
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

fn manifest(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap()
}

#[test]
fn a_rederive_commits_a_version_derived_with_the_overrides_file_as_it_is_now() {
    let root = copy("rederive");
    fs::write(root.join("overrides/delisting.toml"), MERGER).unwrap();
    let dir = root.to_str().unwrap();
    assert!(
        text(&wq(&["validate", dir]).stdout).contains(WARNING),
        "validate warns about the changed file"
    );
    let before = manifest(&root);

    let done = wq(&["rederive", dir]);

    assert!(done.status.success(), "{}", text(&done.stderr));
    let reported: Value = serde_json::from_slice(&done.stdout).unwrap();
    // the next id after the last one, on the old current version; the file changes 600020.SH from forced to merger
    let expected = json!({"version": before["last_id"].as_u64().unwrap() + 1, "parent": before["current"], "delistings_changed": 1});
    assert_eq!(reported, expected);
    assert_eq!(manifest(&root)["current"], expected["version"]);
    let validated = wq(&["validate", dir]);
    assert!(validated.status.success(), "{}", text(&validated.stdout));
    assert!(
        !text(&validated.stdout).contains(WARNING),
        "{}",
        text(&validated.stdout)
    );
}

#[test]
fn a_malformed_overrides_file_stops_the_rederive_with_its_explanation_and_writes_nothing() {
    let root = copy("malformed");
    let before = (
        fs::read(root.join("manifest.json")).unwrap(),
        fs::read_dir(root.join("versions")).unwrap().count(),
    );

    let done = wq(&["rederive", root.to_str().unwrap()]);

    assert_eq!(done.status.code(), Some(1));
    let said = text(&done.stderr);
    assert!(
        said.starts_with("wq rederive: 覆盖文件 overrides/delisting.toml 的第 1 项"),
        "{said}"
    );
    assert!(
        said.contains("kind 是 \"delisted\"") && said.contains("数据库没有改动"),
        "{said}"
    );
    let after = (
        fs::read(root.join("manifest.json")).unwrap(),
        fs::read_dir(root.join("versions")).unwrap().count(),
    );
    assert_eq!(after, before);
}
