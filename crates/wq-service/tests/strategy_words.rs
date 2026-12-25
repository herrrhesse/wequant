//! What a saved strategy may hold, kept in strategy_words.txt with the numbers it is saved under. An older WeQuant
//! tells a newer one's version, which it cannot read, by its number alone (saved_by_newer); without a higher number its
//! user is told of a mistake in a strategy that has none. So the list never changes without one.

use std::fmt::Write;
use std::path::Path;

use wq_core::expr::vocab::{FAMILIES, FIELDS, OPERATORS, PERIOD_FIELDS, PERIODS};
use wq_core::formula::names::known;
use wq_core::strategy::STRATEGY_VERSION;
use wq_service::json::JsonValue;
use wq_service::{library, schema};

const FILE: &str = "tests/strategy_words.txt";

/// The numbers, a line each, then the fields and values of a strategy, an expression and a formula.
fn words() -> String {
    let mut lines = format!(
        "STRATEGY_VERSION {STRATEGY_VERSION}\nmeta.json format {}\n",
        library::FORMAT
    );
    let (mut models, mut next) = (vec!["StrategySpec".to_string()], 0);
    while let Some(model) = models.get(next).cloned() {
        next += 1;
        let found = &schema::defs()[&model];
        for part in found.to_json().split("\"#/$defs/").skip(1) {
            let name = part.split('"').next().unwrap().to_string();
            if !models.contains(&name) {
                models.push(name);
            }
        }
        if let Some(required) = found.get("required") {
            writeln!(lines, "{model} requires {}", required.to_json()).unwrap();
        }
        for (field, value) in found
            .get("properties")
            .and_then(JsonValue::as_object)
            .into_iter()
            .flatten()
        {
            writeln!(lines, "{model}.{field} {}", without_words_for_people(value).to_json()).unwrap();
        }
    }
    let mut table = |what: &str, rows: &mut dyn Iterator<Item = String>| {
        rows.for_each(|row| writeln!(lines, "{what} {row}").unwrap());
    };
    table("field", &mut FIELDS.iter().map(|row| format!("{row:?}")));
    table("family", &mut FAMILIES.iter().map(|row| format!("{row:?}")));
    table("operator", &mut OPERATORS.iter().map(|row| format!("{row:?}")));
    table("period", &mut PERIODS.iter().map(|row| format!("{row:?}")));
    table("period field", &mut PERIOD_FIELDS.iter().map(|row| format!("{row:?}")));
    table("formula word", &mut known().iter().map(|word| word.to_string()));
    lines
}

fn without_words_for_people(schema: &JsonValue) -> JsonValue {
    match schema {
        JsonValue::Object(object) => JsonValue::Object(
            object
                .iter()
                .filter(|(key, _)| !["description", "title"].contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), without_words_for_people(value)))
                .collect(),
        ),
        JsonValue::Array(items) => JsonValue::Array(items.iter().map(without_words_for_people).collect()),
        other => other.clone(),
    }
}

/// The two numbers a list begins with.
fn numbers(words: &str) -> Vec<i64> {
    let last = |line: &str| line.rsplit(' ').next().and_then(|number| number.parse().ok());
    words
        .lines()
        .take(2)
        .map(|line| last(line).expect("a number"))
        .collect()
}

/// The lines that only one of the two has, as a diff.
fn changes(kept: &str, now: &str) -> String {
    let only = |sign: &str, a: &str, b: &str| -> String {
        let lines = a.lines().filter(|line| !b.lines().any(|other| other == *line));
        lines.map(|line| format!("{sign} {line}\n")).collect()
    };
    only("-", kept, now) + &only("+", now, kept)
}

/// WQ_SERVICE_BLESS=1 rewrites the file, once a number is higher.
#[test]
fn what_a_strategy_may_hold_changes_only_with_a_higher_number() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
    let (kept, now) = (std::fs::read_to_string(&path).unwrap(), words());
    if kept == now {
        return;
    }
    let raised = numbers(&now).iter().zip(numbers(&kept)).any(|(now, kept)| *now > kept);
    let changes = changes(&kept, &now);
    assert!(
        raised,
        "what a strategy may hold has changed, and an older WeQuant would call a strategy with it a mistake of its \
         user's. Raise STRATEGY_VERSION (crates/wq-core/src/strategy/strategy.rs), or library::FORMAT where the files \
         of every strategy change (docs/app-format.md), then run this again:\n{changes}"
    );
    if std::env::var("WQ_SERVICE_BLESS").is_ok_and(|v| v == "1") {
        std::fs::write(&path, &now).unwrap();
        return;
    }
    panic!(
        "{FILE} is not what a strategy may hold now; rewrite it: WQ_SERVICE_BLESS=1 cargo test -p wq-service --test \
         strategy_words\n{changes}"
    );
}
