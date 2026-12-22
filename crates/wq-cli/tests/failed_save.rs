//! strategy save writes up to three files: the code, the version, meta.json. Whichever cannot be written, the library
//! stays as it was. A process of its own, so that the temporary file each of them goes through has a name known before
//! (the process id and a count from 0): a folder there makes that one write fail.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// wq op strategy_save over home, the write numbered blocked (from 0) kept from its temporary file.
fn save(home: &Path, body: &Value, blocked: Option<usize>) -> Value {
    let block = blocked.map_or(String::new(), |n| {
        format!("mkdir \"$2/strategies/s1/.wequant-$$.{n}.tmp\" && ")
    });
    let mut child = Command::new("sh")
        .args([
            "-c",
            &format!("{block}exec \"$1\" op strategy_save --home \"$2\""),
            "sh",
        ])
        .args([Path::new(env!("CARGO_BIN_EXE_wq")), home])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.to_string().as_bytes())
        .unwrap();
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

/// The files of the strategy s1 but its lock.
fn files(home: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let entries = fs::read_dir(home.join("strategies/s1")).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    let kept = paths.filter(|path| path.is_file() && !path.ends_with(".lock"));
    kept.map(|path| (path.clone(), fs::read(path).unwrap())).collect()
}

#[test]
fn a_save_that_cannot_write_one_of_its_files_leaves_the_library_as_it_was() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("failed-save");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let code = |top_n: u32| {
        let factor = json!({"name": "涨幅", "expr": {"text": "C / REF(C, 20)"}});
        json!({"id": "s1", "code": json!({"factors": [factor], "top_n": top_n}).to_string()})
    };
    assert_eq!(save(&home, &code(1), None)["created"], json!(true));
    let before = files(&home);
    assert_eq!(before.len(), 3);
    for blocked in 0..3 {
        let answer = save(&home, &code(2), Some(blocked));
        assert!(
            answer["exit"].as_i64().is_some_and(|exit| exit > 0),
            "write {blocked}: {answer}"
        );
        assert_eq!(files(&home), before, "write {blocked}");
    }
    let saved = save(&home, &code(2), None);
    assert_eq!((&saved["created"], &saved["n"]), (&json!(true), &json!(2)), "{saved}");
}
