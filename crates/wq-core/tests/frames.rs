//! The tables made of a decision, and the decision rows, against Python's (tools/diff/frames_fixtures.py): every column
//! by name, in order, and every value, a float by its bits.

mod common;

use common::section::{Python, bits, choice, fixture, listed, strategy, text};
use serde_json::{Value as Json, json};
use wq_core::strategy::{
    Choice, Int, Section, Strategy, cross_section, decision_rows, detail, funnel, picks, rejects, stock_rows, upcoming,
};

/// What a table's rows and columns stand for.
struct Axes {
    dates: Vec<String>,
    codes: Vec<String>,
}

/// A float that is never null: its bits, or "nan".
fn number(v: f64) -> Json {
    bits(v).map_or(json!("nan"), |b| json!(b))
}

/// A column of a table as the fixture writes it: its name, then a value for each of the table's rows.
fn column<T, V: Into<Json>>(name: &str, rows: impl IntoIterator<Item = T>, value: impl Fn(T) -> V) -> Json {
    json!([
        name,
        rows.into_iter().map(|row| value(row).into()).collect::<Vec<Json>>()
    ])
}

fn verdict_columns(verdicts: &[(&str, Vec<Option<bool>>)]) -> Vec<Json> {
    let columns = verdicts.iter();
    columns
        .map(|(name, values)| column(name, values, |v| json!(v)))
        .collect()
}

impl Axes {
    fn picks(&self, section: &Section, choices: &[Choice]) -> Vec<Json> {
        let rows = picks(section, choices);
        vec![
            column("date", &rows, |p| json!(self.dates[p.row])),
            column("code", &rows, |p| json!(self.codes[p.col])),
            column("role", &rows, |p| json!(p.role)),
            column("rank", &rows, |p| json!(p.rank)),
            column("score", &rows, |p| number(p.score)),
            column("weight", &rows, |p| p.weight.map(number)),
            column("raw_weight", &rows, |p| p.raw_weight.map(number)),
            column("capped", &rows, |p| json!(p.capped)),
        ]
    }

    fn funnel(&self, strategy: &Strategy, section: &Section, choices: &[Choice]) -> Vec<Json> {
        let rows = funnel(strategy, section, choices);
        vec![
            column("date", &rows, |f| json!(self.dates[f.row])),
            column("step", &rows, |f| json!(f.step)),
            column("passed", &rows, |f| json!(f.passed)),
            column("left", &rows, |f| json!(f.left)),
        ]
    }

    fn detail(&self, strategy: &Strategy, section: &Section, choices: &[Choice]) -> Vec<Json> {
        let found = detail(strategy, section, choices);
        let limit = |limit: &Int| match limit {
            Int::Small(n) => json!(n),
            Int::Big(digits) => json!(digits),
        };
        let mut columns = vec![
            column("date", &found.cells, |c| json!(self.dates[c.0])),
            column("code", &found.cells, |c| json!(self.codes[c.1])),
        ];
        columns.extend(verdict_columns(&found.verdicts));
        columns.extend([
            column("scored", &found.scored, |v| json!(v)),
            column("rank", &found.rank, |v| json!(v)),
            column("held", &found.held, |v| json!(v)),
            column("action", &found.action, |v| json!(v)),
            column("sell_kind", &found.sell, |s| s.as_ref().map(|s| json!(s.kind))),
            column("sell_step", &found.sell, |s| json!(s.as_ref().and_then(|s| s.step))),
            column("sell_rank", &found.sell, |s| json!(s.as_ref().and_then(|s| s.rank))),
            column("sell_limit", &found.sell, |s| {
                s.as_ref().and_then(|s| s.limit).map(limit)
            }),
        ]);
        columns
    }

    fn stocks(&self, section: &Section, choice: &Choice, i: usize) -> Vec<Json> {
        let found = stock_rows(section, choice, i);
        let mut columns = vec![column("code", &self.codes, |code| json!(code))];
        columns.extend(verdict_columns(&found.verdicts));
        columns.push(column("scored", &found.scored, |v| json!(v)));
        let floats = |name: &str, values: &[Option<f64>]| column(name, values, |v| v.map(number));
        columns.extend(found.values.iter().map(|(name, values)| floats(name, values)));
        columns.extend([
            floats("score", &found.score),
            column("rank", &found.rank, |v| json!(v)),
            column("role", &found.role, |v| json!(v)),
            floats("weight", &found.weight),
            floats("raw_weight", &found.raw_weight),
            column("capped", &found.capped, |v| json!(v)),
        ]);
        columns
    }

    fn rejects(&self, strategy: &Strategy, section: &Section, i: usize) -> Vec<Json> {
        let rows = rejects(strategy, section, i);
        vec![
            column("code", &rows, |r| json!(self.codes[r.col])),
            column("step", &rows, |r| json!(r.step)),
            column("kind", &rows, |r| json!(r.kind)),
            column("passed", &rows, |r| json!(r.passed)),
            column("value", &rows, |r| r.value.map(number)),
            column("missing", &rows, |r| json!(r.missing)),
        ]
    }
}

#[test]
fn every_table_is_python_s() {
    let cases = fixture("frames", "frames.json");
    let mut differ = Vec::new();
    for case in listed(&cases) {
        let strategy = strategy(case);
        let section = cross_section(&strategy, Python(case).evaluated());
        let axes = Axes {
            dates: listed(&case["dates"]).iter().map(text).collect(),
            codes: listed(&case["codes"]).iter().map(text).collect(),
        };
        for (k, python) in listed(&case["decisions"]).iter().enumerate() {
            let choices: Vec<Choice> = listed(&python["choices"])
                .iter()
                .map(|found| choice(found, axes.codes.len()))
                .collect();
            let days = 0..choices.len();
            let found = json!({
                "picks": axes.picks(&section, &choices),
                "funnel": axes.funnel(&strategy, &section, &choices),
                "detail": axes.detail(&strategy, &section, &choices),
                "stocks": days.clone().map(|i| axes.stocks(&section, &choices[i], i)).collect::<Vec<_>>(),
                "rejects": days.map(|i| axes.rejects(&strategy, &section, i)).collect::<Vec<_>>(),
            });
            for (table, rows) in found.as_object().unwrap() {
                if *rows != python[table] {
                    differ.push(format!(
                        "{}, choice {k}: {table}\n{rows}\n{}",
                        case["name"], python[table]
                    ));
                }
            }
        }
    }
    common::report("tables", listed(&cases).len(), &differ);
}

#[test]
fn every_decision_row_is_python_s() {
    let cases = fixture("frames", "decisions.json");
    let mut differ = Vec::new();
    for case in listed(&cases) {
        let dates: Vec<i32> = serde_json::from_value(case["dates"].clone()).unwrap();
        let at = |name: &str| case[name].as_u64().unwrap() as usize;
        let (period, every) = (case["period"].as_str().unwrap(), Int::from(at("every") as i64));
        let rows = decision_rows(&dates, at("base"), at("last"), period, &every);
        let next = upcoming(&dates, period, &every, at("first"), at("count"));
        if (json!(rows), json!(next)) != (case["rows"].clone(), case["upcoming"].clone()) {
            differ.push(format!("{case}: {rows:?}, {next:?}"));
        }
    }
    common::report("calendars", listed(&cases).len(), &differ);
}

#[test]
fn no_day_decides_without_a_calendar() {
    assert!(upcoming(&[], "week", &Int::from(1), 0, 3).is_empty());
}
