//! data_refetch as a job: what it answers and refuses. The versions it makes are tested in wq-data, tests/refetch.rs.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::detail;
use common::market::{STOCKS, Setup};
use serde_json::{Value, json};
use wq_source::Query;

/// BaoStock once gave 600000.SH ten times its volume on Monday 2025-11-03, and gives the right one now.
#[test]
fn a_stock_downloaded_again_says_what_is_different() {
    let is_right = Arc::new(AtomicBool::new(false));
    let (answers, right) = (wq_data::fake::made_up(STOCKS), is_right.clone());
    let setup = Setup::answered(
        "refetch",
        Box::new(move |query: &Query| {
            let mut answer = answers(query);
            let volume = answer.fields.iter().position(|field| field == "volume");
            for row in &mut answer.rows {
                let is_it = ["sh.600000", "2025-11-03"]
                    .iter()
                    .all(|text| row.iter().any(|t| t == text));
                if let Some(volume) = volume.filter(|_| is_it && !right.load(Ordering::SeqCst)) {
                    row[volume] += "0";
                }
            }
            answer
        }),
    );
    let stocks = json!({"stocks": ["600000.SH", "002001.SZ"]});
    setup.ask("data_build", json!({"years": 1, "scope": stocks}));
    let again = || {
        let id = setup.start_job("data_refetch", json!({"code": "600000.SH"}));
        setup.hurried(&id);
        setup.ask("jobs_result", id)
    };
    let same = again();
    assert_eq!(
        (&same["status"], &same["data_version"]),
        (&json!("same"), &json!(1)),
        "{same}"
    );
    assert_eq!((&same["first"], same.get("kept")), (&Value::Null, None));

    is_right.store(true, Ordering::SeqCst);
    let changed = again();
    let expected = json!({
        "status": "changed",
        "text": "600000.SH 股票1 已经重新下载，存成了新版本：1 天的成交数据变了（2025-11-03）",
        "code": "600000.SH",
        "name": "股票1",
        "data_version": 2,
        "data_version_name": changed["data_version_name"],
        "days": {"price": 0, "volume": 1, "status": 0},
        "factors": false,
        "first": "2025-11-03",
        "last": "2025-11-03",
        "factors_kept": false,
        "requests": 4,
    });
    assert_eq!(changed, expected);
    let unknown = setup.ask("data_refetch", json!({"code": "600999.SH"}));
    assert_eq!(detail(&unknown).0, "unknown_code");
}
