//! `wq ops` lists every operation of the contract, the App's own included, sorted by name, with the ported flag of
//! wq-service's operation table; it reads no data.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use wq_service::app_only;
use wq_service::operations::find;

const SNAPSHOT: &str = include_str!("../../../frontend/contract/service-models.schema.json");

/// `wq ops` for a user whose home folder and $WEQUANT_HOME do not exist: exit code, the listed names and flags.
fn wq_ops() -> (i32, Vec<(String, bool)>) {
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wq-cli-ops-missing");
    let output = Command::new(env!("CARGO_BIN_EXE_wq"))
        .arg("ops")
        .env("HOME", &missing)
        .env("USERPROFILE", &missing)
        .env("WEQUANT_HOME", &missing)
        .output()
        .unwrap();
    assert!(!missing.exists(), "wq ops made {}", missing.display());
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let listed = rows
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap().to_string(),
                row["ported"].as_bool().unwrap(),
            )
        })
        .collect();
    (output.status.code().unwrap(), listed)
}

#[test]
fn the_names_are_the_python_snapshot_s_operations_and_the_app_s_own() {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).unwrap();
    let python = snapshot["operations"].as_array().unwrap().iter();
    let expected: BTreeSet<String> = python
        .map(|o| o["operation"].as_str().unwrap().to_string())
        .chain(app_only::OPERATIONS.iter().map(|(name, _)| name.to_string()))
        .collect();
    let (code, listed) = wq_ops();
    let names: Vec<String> = listed.into_iter().map(|(name, _)| name).collect();
    assert_eq!(code, 0);
    assert_eq!(names, expected.into_iter().collect::<Vec<_>>()); // sorted, each once
}

#[test]
fn ported_is_the_operation_table_s_flag() {
    let (_, listed) = wq_ops();
    for (name, ported) in &listed {
        assert_eq!(*ported, find(name).is_some_and(|o| o.ported), "{name}");
    }
    let ported: Vec<&str> = listed.iter().filter(|(_, p)| *p).map(|(n, _)| n.as_str()).collect();
    assert!(
        ported.contains(&"labels") && ported.contains(&"folder_check"),
        "{ported:?}"
    );
}
