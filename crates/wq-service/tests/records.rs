//! The records that an export makes of Python's runs (tests/library-fixtures/records, tools/diff/run_fixtures.py) hold
//! what Python has in them.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use wq_core::record::{Frames, Tables, parts};
use wq_service::pyjson::loads;
use wq_service::runs::{Archive, Record};
use wq_store::{RecordFile, record_bytes};

/// Every record of the fixture, with what Python has in it, to the last digit: serde_json reads some numbers one off.
fn records() -> Vec<(Record, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library-fixtures/records");
    let listed = Archive::new(&folder).listed().unwrap();
    assert!(listed.unreadable.is_empty(), "{:?}", listed.unreadable);
    assert!(listed.runs.len() > 5, "the fixture is there");
    let archive = Archive::new(&folder);
    let runs = listed.runs.iter().map(|run| &run.about.id);
    runs.map(|id| {
        let has = fs::read_to_string(folder.join(format!("{id}.json"))).unwrap();
        (archive.open(id).unwrap(), loads(&has).unwrap().to_serde())
    })
    .collect()
}

fn frames(tables: Tables) -> Frames {
    Frames {
        ledger: tables.ledger().unwrap(),
        benchmark: tables.benchmark().unwrap(),
        picks: tables.picks().unwrap(),
        funnel: tables.funnel().unwrap(),
        verdicts: tables.verdicts().unwrap(),
        decisions: tables.decisions().unwrap(),
        anomalies: tables.anomalies().unwrap(),
        exits: tables.exits().unwrap(),
        dates: tables.dates,
        codes: tables.codes,
    }
}

/// The rows as Python's frames have them: a day as days since 1970-01-01, a float as its bits, NaN and None as null.
fn as_python(frames: &Frames) -> Value {
    let (day, code) = (|row: usize| frames.dates[row], |col: usize| &frames.codes[col]);
    let real = |value: f64| (!value.is_nan()).then(|| value.to_bits());
    let maybe = |value: Option<f64>| value.and_then(real);
    let ledger = &frames.ledger;
    let daily = ledger.daily.iter().enumerate().map(|(i, d)| {
        let mut row = vec![json!(day(d.row))];
        row.extend([d.equity, d.cash, d.bought, d.sold].map(|value| json!(real(value))));
        row.extend(frames.benchmark.as_ref().map(|closes| json!(real(closes[i]))));
        row
    });
    let positions = ledger.positions.iter();
    let positions = positions.map(|p| json!([day(p.row), code(p.col), real(p.shares), real(p.value)]));
    let orders = ledger.orders.iter().map(|o| {
        let costs = [o.commission, o.stamp_tax, o.transfer_fee, o.slippage].map(real);
        let [commission, stamp_tax, transfer_fee, slippage] = costs;
        json!([
            day(o.row),
            code(o.col),
            o.status.name(),
            o.side,
            real(o.requested),
            real(o.shares),
            maybe(o.price),
            real(o.value),
            maybe(o.day_amount),
            commission,
            stamp_tax,
            transfer_fee,
            slippage,
            o.reason.map(|reason| reason.name()),
        ])
    });
    let delisted = ledger.delisted.iter().map(|c| {
        json!([
            day(c.row),
            code(c.col),
            c.treatment.name(),
            real(c.shares),
            real(c.value),
            real(c.cash)
        ])
    });
    let picks = frames.picks.iter().map(|p| {
        let (weight, raw_weight) = (maybe(p.weight), maybe(p.raw_weight));
        json!([
            day(p.row),
            code(p.col),
            p.role,
            p.rank,
            real(p.score),
            weight,
            raw_weight,
            p.capped
        ])
    });
    let funnel = frames
        .funnel
        .iter()
        .map(|s| json!([day(s.row), *s.step, s.passed, s.left]));
    let detail = frames.decisions.iter().map(|d| {
        let mut row = vec![json!(day(d.row)), json!(code(d.col))];
        row.extend(d.verdicts.iter().map(|verdict| json!(verdict)));
        let sell = d.sell.as_ref();
        let (kind, step) = (sell.map(|sell| &*sell.kind), sell.and_then(|sell| sell.step.as_deref()));
        let (rank, limit) = (sell.and_then(|sell| sell.rank), sell.and_then(|sell| sell.limit));
        let rest = json!([d.scored, d.rank, d.held, *d.action, kind, step, rank, limit]);
        row.extend(rest.as_array().unwrap().clone());
        row
    });
    let anomalies = frames.anomalies.iter().map(|u| {
        json!([
            day(u.row),
            code(u.col),
            *u.channel,
            u.anomaly_date,
            *u.kind,
            *u.class,
            *u.level,
            u.root.as_deref(),
            u.full_history,
            u.decision.as_deref(),
            u.order_status.as_deref(),
            maybe(u.value),
            maybe(u.share),
            u.seq,
        ])
    });
    let mut found = json!({
        "daily": daily.collect::<Vec<_>>(),
        "positions": positions.collect::<Vec<_>>(),
        "orders": orders.collect::<Vec<_>>(),
        "delisted": delisted.collect::<Vec<_>>(),
        "picks": picks.collect::<Vec<_>>(),
        "funnel": funnel.collect::<Vec<_>>(),
        "verdicts": frames.verdicts.iter().map(|name| &**name).collect::<Vec<_>>(),
        "detail": detail.collect::<Vec<_>>(),
        "anomalies": anomalies.collect::<Vec<_>>(),
    });
    if let Some(exits) = &frames.exits {
        let exits = exits.iter().map(|e| {
            json!([
                day(e.row),
                code(e.col),
                *e.rule,
                e.first,
                maybe(e.value),
                real(e.cost),
                maybe(e.close),
                real(e.peak),
                e.days,
                e.limit,
                e.name.as_deref(),
                e.period.as_deref(),
            ])
        });
        found["exits"] = exits.collect();
    }
    found
}

/// Each under its own id, so the App makes the same id of the same inputs.
#[test]
fn a_record_holds_what_python_has_in_the_run() {
    for (run, has) in records() {
        let name = has["name"].as_str().unwrap();
        assert_eq!(run.summary.metrics, has["metrics"].as_str().unwrap(), "{name}");
        let warnings = run.warnings().unwrap().into_iter();
        let warnings: Vec<Value> = warnings
            .map(|found| json!([found.code, found.text, found.params]))
            .collect();
        assert_eq!(json!(warnings), has["warnings"], "{name}");
        let found = as_python(&frames(run.tables().unwrap()));
        let names = |of: &Value| of.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&found), names(&has["tables"]), "{name}");
        for (table, rows) in has["tables"].as_object().unwrap() {
            let (found, has) = (found[table].as_array().unwrap(), rows.as_array().unwrap());
            assert_eq!(found.len(), has.len(), "{name} {table}");
            for (i, pair) in found.iter().zip(has).enumerate() {
                assert_eq!(pair.0, pair.1, "{name} {table} row {i}");
            }
        }
    }
}

/// The whole file too: the converter lays a record out as the App does.
#[test]
fn what_is_read_makes_the_same_bytes_again() {
    for (run, has) in records() {
        let made = parts(&frames(run.tables().unwrap())).unwrap();
        let file = RecordFile::open(run.path()).unwrap();
        let tables = file.parts().iter().filter(|part| !part.name.ends_with(".json"));
        let there: Vec<_> = tables
            .map(|part| (part.name.as_str(), file.part(&part.name).unwrap().unwrap()))
            .collect();
        assert!(made == there, "{}", has["name"]);
        let all = file.parts().iter().map(|part| part.name.as_str());
        let all: Vec<_> = all.map(|name| (name, file.part(name).unwrap().unwrap())).collect();
        assert!(
            record_bytes(&all).unwrap() == fs::read(run.path()).unwrap(),
            "{}",
            has["name"]
        );
    }
}
