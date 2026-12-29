//! `wq op` hands out the answer's text as wq-service writes it, nothing rewritten: its stdout is call_body's text byte
//! for byte, and its exit code call_body's.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use wq_service::operations::OPERATIONS;
use wq_service::{Context, call_body};

/// `wq op name --home home` on body: its stdout and exit code.
fn wq_op(name: &str, body: &[u8], home: &Path) -> (Vec<u8>, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wq"))
        .args(["op", name, "--home"])
        .arg(home)
        .env_remove("WEQUANT_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("wq starts");
    // wq op reads all of stdin before it writes, so the body goes in whole first
    child.stdin.take().unwrap().write_all(body).expect("wq reads stdin");
    let done = child.wait_with_output().expect("wq ends");
    (done.stdout, done.status.code().expect("wq exits"))
}

/// Every operation on what is no request of its, one on bodies that are no JSON, and some that read, on a folder
/// without data.
#[test]
fn wq_op_prints_what_the_service_answers() {
    let home = std::env::temp_dir().join(format!("wq-op-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let context = Context {
        home: Some(home.clone()),
        ..Context::default()
    };
    let unknown = "{\"没有这一项\": \"\\ud800\"}".as_bytes();
    let read = [
        "data_status",
        "data_versions",
        "strategy_list",
        "pools_list",
        "settings_show",
        "no_such_op",
    ];
    let broken: [&[u8]; 3] = [b"", b"{\"a\": ", b"{\"a\": \"\xff\"}"];
    let cases = (OPERATIONS.iter().map(|operation| (operation.name, unknown)))
        .chain(read.map(|name| (name, &b"{}"[..])))
        .chain(broken.map(|body| ("labels", body)));
    for (name, body) in cases {
        let (text, exit) = call_body(&context, name, body);
        let (stdout, code) = wq_op(name, body, &home);
        let body = String::from_utf8_lossy(body);
        assert_eq!(String::from_utf8_lossy(&stdout), text, "{name} {body}");
        assert_eq!(code, i32::from(exit.code()), "{name} {body}");
    }
    std::fs::remove_dir_all(&home).unwrap();
}
