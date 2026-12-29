//! Data roots of the tests: the demo market as the App builds it, made once for each test program and copied for each
//! test, and small ones written cell by cell.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use wq_service::Context;
use wq_source::fake::FakeServer;

use super::home::{Home, Stock, weekdays};
use super::{call, folder};

/// A copy of the demo market (wq_data::fake::demo): version 1 ends on Tuesday 2025-12-30, version 2, in use, a day
/// later. With two strategies, a pool and five backtests, one of which is pinned.
pub fn demo(test: &str) -> PathBuf {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    let to = folder(test);
    copy(MADE.get_or_init(made), &to);
    to
}

fn made() -> PathBuf {
    let home = folder(&format!("demo-of-{}", env!("CARGO_CRATE_NAME")));
    let server = FakeServer::answering(wq_data::fake::demo());
    let mut context = Context {
        home: Some(home.clone()),
        baostock: Some(server.address()),
        ..Context::default()
    };
    let done = |context: &Context, operation: &str, request: Value| {
        let answer = call(context, operation, &request);
        assert!(answer["detail"].is_null(), "{operation}: {answer}");
        answer
    };
    context.fresh.token = || "0000abcd".into();
    context.fresh.now = || "2025-12-31T01:00:00+00:00".into();
    done(&context, "data_build", json!({"years": 3, "scope": {"all": true}}));
    context.fresh.now = || "2026-01-01T01:00:00+00:00".into();
    done(&context, "data_update", json!({}));
    for (id, name, strategy) in [("momentum", "动量", momentum()), ("calm", "低波动", calm())] {
        done(
            &context,
            "strategy_save",
            json!({"id": id, "name": name, "strategy": strategy}),
        );
    }
    done(
        &context,
        "pools_save",
        json!({"name": "自选", "codes": ["600010.SH", "000011.SZ"]}),
    );
    let runs = backtests().map(|(now, request)| {
        context.fresh.now = now;
        done(&context, "backtest", request)["run_id"].take()
    });
    done(&context, "runs_pin", json!({"id": runs[1]}));
    let long_ago = SystemTime::now() - Duration::from_secs(3600); // a list reads a record just written again
    for run in fs::read_dir(home.join("runs")).unwrap().map(Result::unwrap) {
        let run = fs::File::options().write(true).open(run.path()).unwrap();
        run.set_modified(long_ago).unwrap();
    }
    home
}

fn momentum() -> Value {
    json!({
        "factors": [{"name": "mom20", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]}],
        "top_n": 10
    })
}

fn calm() -> Value {
    json!({
        "pool": {"index": "000300.SH", "exclude_st": true},
        "factors": [{"name": "calm", "expr": ["STD", ["DIV", "close", ["REF", "close", 1]], 20], "prefer": "low"}],
        "top_n": 5
    })
}

/// Oldest first. The second sells what it has held for 15 days.
fn backtests() -> [(fn() -> String, Value); 5] {
    let with = |mut strategy: Value, more: Value| {
        strategy
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        strategy
    };
    let sell = json!({"sell": {"stop_loss": 0.08, "max_hold_days": 15}, "backups": 2});
    let asked = |strategy: Value, start: &str| json!({"strategy": strategy, "start": start, "benchmark": "000300.SH"});
    [
        (|| "2026-01-01T02:00:00+00:00".into(), asked(momentum(), "2025-01-02")),
        (
            || "2026-01-01T03:00:00+00:00".into(),
            asked(with(momentum(), sell), "2025-01-02"),
        ),
        (|| "2026-01-01T04:00:00+00:00".into(), asked(calm(), "2025-01-02")),
        (|| "2026-01-01T05:00:00+00:00".into(), asked(calm(), "2025-07-01")),
        (|| "2026-01-01T06:00:00+00:00".into(), asked(momentum(), "2025-11-17")),
    ]
}

/// A data root of so many versions, the last in use: each is a day longer than the one before, so that none of its
/// files is the same.
pub fn versions(test: &str, count: usize) -> PathBuf {
    let home = folder(test);
    for n in 0..count {
        growing(3 + n).write(&home);
    }
    home
}

/// 600000.SH and 600001.SH over so many days from Monday 2024-12-23.
pub fn growing(days: usize) -> Home {
    let dates = weekdays("2024-12-23", days);
    let last = *dates.last().unwrap();
    let prices = |from: f64| (0..days).map(|day| from + day as f64 / 10.0).collect::<Vec<_>>();
    let stocks = vec![
        Stock::new("600000.SH", "甲", &prices(10.0)),
        Stock::new("600001.SH", "乙", &prices(20.0)),
    ];
    Home::new(dates, stocks).noted("600001.SH", last, "event_added")
}

/// from, a folder, in the place of to, each file as old as it was: Windows copies the time along, other systems do not.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
            continue;
        }
        fs::copy(entry.path(), &target).unwrap();
        let copied = fs::File::options().write(true).open(&target).unwrap();
        copied
            .set_modified(entry.metadata().unwrap().modified().unwrap())
            .unwrap();
    }
}
