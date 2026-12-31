//! What the log says of the jobs that download. Alone in its file: the log has one listener in a process.

mod common;

use std::sync::Mutex;

use common::market::Setup;
use serde_json::{Value, json};
use wq_service::events;
use wq_source::fake::{Action, Fault};

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Runs a job: the lines that say how it began and ended, without how long it took, and the requests it sent.
fn told(setup: &Setup, kind: &str, name: &str, request: Value) -> (Vec<String>, usize) {
    let requests = || setup.server.requests().len();
    let before = requests();
    LINES.lock().unwrap().clear();
    let id = setup.start_job(kind, request);
    setup.hurried(&id);
    let lines = LINES.lock().unwrap();
    let own = lines.iter().filter_map(|line| line.strip_prefix(&format!("{name} ")));
    let without_time = |line: &str| match line.split_once("用了 ") {
        Some((how, rest)) => format!("{how}{}", rest.split_once('，').unwrap().1),
        None => line.to_string(),
    };
    (own.map(without_time).collect(), requests() - before)
}

/// A year back from the build is Saturday 2025-01-11. 600000.SH does not come then, comes when the user has the gaps
/// filled, and is the same downloaded again; then BaoStock has this computer on its blacklist.
#[test]
fn the_log_says_how_each_download_began_and_what_came_of_it() {
    events::listen_log(Box::new(|line| LINES.lock().unwrap().push(line.into())));
    let setup = Setup::new("download-log");
    let bars = "query_history_k_data_plus";
    setup
        .server
        .fault(Fault::new(bars, Action::Close).with_field("sh.600000").times(4));
    let build = json!({"years": 1, "scope": {"stocks": ["600000.SH", "002001.SZ"]}});
    let (lines, requests) = told(&setup, "data_build", "首次建库", build);
    assert_eq!(
        lines,
        [
            "开始：自定义名单 2 只，最近 1 年；今天已经问了 0 次".to_string(),
            format!("完成：问了 {requests} 次，存成版本 20260109.1"),
            "没有取全的股票 1 只：600000.SH".into(),
        ]
    );

    let (lines, requests) = told(&setup, "data_fill", "补齐缺的行情", json!({}));
    let data = "现有数据 自定义名单 2 只，2025-01-13 到 2026-01-09";
    assert_eq!(
        lines,
        [
            format!("开始：{data}；今天已经问了 0 次"),
            format!("完成：问了 {requests} 次，存成版本 20260109.2"),
        ]
    );

    let again = json!({"code": "600000.SH"});
    let (lines, requests) = told(&setup, "data_refetch", "重新下载一只股票", again.clone());
    assert_eq!(lines[1..], [format!("完成：问了 {requests} 次，没有存新版本")]);

    let blocked = Action::Error {
        code: "10001011".into(),
        message: "黑名单用户".into(),
    };
    setup.server.fault(Fault::new(bars, blocked));
    let (lines, _) = told(&setup, "data_refetch", "重新下载一只股票", again);
    assert!(
        lines[1].starts_with("失败：") && lines[1].contains("10001011"),
        "{lines:?}"
    );
}
