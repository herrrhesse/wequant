//! The merge against its Python reference (tools/app_merge): each scenario of the merge fixtures
//! (tools/diff/merge_fixtures.py), merged step by step from a copy of its base, commits versions whose every data file
//! is byte for byte the Python export of the reference's merge, with its scope; a step the reference stops at stops
//! here with the same kind, and the flag table is the reference's.
//!
//! The fixtures are generated, not committed (D20): `uv run python -m tools.fixtures merge` writes them (CI caches
//! them under a key of their generators). Without them these tests fail; they never pass by skipping.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use wq_data::merge::{
    self, CHECKS, CONFLICTS, Day, Histories, HistoryInput, KINDS, MergeError, Params, RawInput, Refill, Stop, Wanted,
};
use wq_source::Table;
use wq_store::date::parse_iso;
use wq_store::delistings;
use wq_store::issue_kinds::issue_level;
use wq_store::scope::Scope;
use wq_store::version::VERSION_FORMAT;
use wq_store::{GridElement, Store, read_version};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/merge-fixtures");
const STAMP: &str = "2026-01-01T00:00:00+00:00";

fn fixtures() -> &'static Path {
    let root = Path::new(FIXTURES);
    assert!(
        root.join("flags.json").is_file(),
        "the merge fixtures are missing ({}): generate them with `uv run python -m tools.fixtures merge`",
        root.display()
    );
    root
}

/// Every scenario directory, by name.
fn scenarios() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("base").is_dir())
        .collect();
    found.sort();
    assert!(!found.is_empty(), "no scenario in {}", fixtures().display());
    found
}

/// A copy of a directory in the temporary folder, removed with it: opening a version writes its reader lock, and
/// a merge writes new versions, neither of which may land in the fixtures.
struct Scratch(PathBuf);

impl Scratch {
    fn copy(from: &Path, name: &str) -> Scratch {
        // Tests run in parallel and the clock can read the same on two of them: the counter keeps their copies apart.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let to = std::env::temp_dir().join(format!("wq-merge-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&to); // left by a run that crashed under the same pid
        copy_dir(from, &to);
        Scratch(to)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// One step of a scenario: what to merge, the raw answers, and the stop the reference reached, if any.
struct Step {
    params: Params,
    /// Each day's snapshot, and the other answers.
    daily: BTreeMap<i32, Table>,
    raw: RawInput,
    /// The overrides file's new text, put in the data directory before the step.
    overrides: Option<String>,
    stop: Option<String>,
    /// The days are the version's: refill them.
    refill: bool,
    fed: Option<Fed>,
}

/// A merge of histories: which one, the stocks and days the reference reads for it, each stock's rows and the member
/// lists.
struct Fed {
    kind: Fill,
    stocks: Vec<Wanted>,
    histories: BTreeMap<String, Table>,
    members: BTreeMap<String, BTreeMap<i32, Table>>,
}

/// Over the step's days, from its first or up to its last.
enum Fill {
    /// The first version of an empty home, of this scope.
    First(Scope),
    /// The days before the version's first.
    Backfill,
    /// The stocks of a scope of this name, from a day on.
    Extend(Scope, String),
    /// New members, after an update of the days after them.
    Join,
}

impl Fed {
    fn read(value: &Value, raw: &Path) -> Fed {
        let scope = || {
            let scope = &value["scope"];
            let all = scope["all"].as_bool().unwrap();
            Scope::new(all, &texts(&scope["indexes"]), &texts(&scope["stocks"])).unwrap()
        };
        let asked = fs::read_dir(raw.join("members_on"))
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().path());
        let day = |value: &Value| parse_iso(value.as_str().unwrap()).unwrap();
        let stocks = value["stocks"].as_array().unwrap().iter();
        Fed {
            kind: match value["kind"].as_str().unwrap() {
                "first_build" => Fill::First(scope()),
                "backfill" => Fill::Backfill,
                "extend" => Fill::Extend(scope(), value["name"].as_str().unwrap().to_string()),
                "join" => Fill::Join,
                kind => panic!("histories of kind {kind}"),
            },
            stocks: stocks
                .map(|stock| Wanted {
                    code: stock["code"].as_str().unwrap().to_string(),
                    first: day(&stock["first"]),
                    last: day(&stock["last"]),
                })
                .collect(),
            histories: tables(&raw.join("history"), str::to_string),
            members: asked
                .map(|dir| {
                    let index = dir.file_name().unwrap().to_string_lossy().to_string();
                    (index, tables(&dir, |stem| parse_iso(stem).unwrap()))
                })
                .collect(),
        }
    }
}

fn texts(value: &Value) -> Vec<String> {
    let texts = value.as_array().unwrap().iter();
    texts.map(|v| v.as_str().unwrap().to_string()).collect()
}

fn steps(scenario: &Path) -> Vec<Step> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(scenario.join("steps"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    dirs.sort_by_key(|d| d.file_name().unwrap().to_string_lossy().parse::<u32>().unwrap());
    dirs.iter().map(|dir| step(dir)).collect()
}

fn step(dir: &Path) -> Step {
    let merge = json(&dir.join("merge.json"));
    let strings = |key: &str| texts(&merge[key]);
    let raw = dir.join("raw");
    let days: Vec<i32> = strings("days").iter().map(|d| parse_iso(d).unwrap()).collect();
    let last = days.last().copied().unwrap_or_default(); // the day the reference asks for a member list as of
    Step {
        params: Params {
            days,
            factor_codes: strings("factor_codes"),
        },
        daily: tables(&raw.join("daily"), |stem| parse_iso(stem).unwrap()),
        raw: RawInput {
            client: merge["client"].as_str().unwrap().to_string(),
            snapshots: BTreeMap::new(),
            histories: BTreeMap::new(),
            daily_factors: tables(&raw.join("daily_factor"), |stem| parse_iso(stem).unwrap()),
            factors: tables(&raw.join("adjust_factor"), str::to_string),
            stock_basic: raw
                .join("stock_basic.json")
                .exists()
                .then(|| table(&raw.join("stock_basic.json"))),
            index_bars: tables(&raw.join("index_bars"), str::to_string),
            members: tables(&raw.join("members"), str::to_string)
                .into_iter()
                .map(|(index, list)| (index, BTreeMap::from([(last, list)])))
                .collect(),
        },
        overrides: fs::read_to_string(dir.join("overrides.toml")).ok(),
        stop: merge["stop"].as_str().map(str::to_string),
        refill: merge["refill"].as_bool().unwrap(),
        fed: merge.get("histories").map(|found| Fed::read(found, &raw)),
    }
}

/// The JSON tables of a folder, keyed by their file stems.
fn tables<K: Ord>(dir: &Path, key: impl Fn(&str) -> K) -> BTreeMap<K, Table> {
    let Ok(entries) = fs::read_dir(dir) else {
        return BTreeMap::new();
    };
    entries
        .map(|e| e.unwrap().path())
        .map(|path| (key(path.file_stem().unwrap().to_str().unwrap()), table(&path)))
        .collect()
}

/// One JSON table: {"fields", "rows"}.
fn table(path: &Path) -> Table {
    let value = json(path);
    Table {
        fields: texts(&value["fields"]),
        rows: value["rows"].as_array().unwrap().iter().map(texts).collect(),
    }
}

/// Plan and commit one step on root.
fn run(root: &Path, step: &Step) -> Result<u64, MergeError> {
    if let Some(text) = &step.overrides {
        let path = root.join(wq_store::delistings::OVERRIDES);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    if let Some(found) = &step.fed {
        return merge::commit(root, fed(root, step, found)?, Some(STAMP.into()));
    }
    let store = Store::open(root).unwrap();
    let plan = if step.refill {
        let mut refill = Refill::begin(&store, &step.raw.client, &step.params.days)?;
        for day in refill.days().to_vec() {
            refill.day(step.daily.get(&day), step.raw.daily_factors.get(&day))?;
        }
        refill.finish()?
    } else {
        planned(&store, step)?
    };
    drop(store);
    merge::commit(root, plan, Some(STAMP.into()))
}

/// The plan of a merge of days. As in the reference, the days are looked at before their answers: one that does not
/// read is told of where the merge misses it.
fn planned(store: &Store, step: &Step) -> Result<merge::Plan, MergeError> {
    let (mut raw, mut unread) = (step.raw.clone(), None);
    for (&day, answer) in &step.daily {
        match Day::read(day, answer, &raw.client) {
            Ok(read) => drop(raw.snapshots.insert(day, read)),
            Err(stop) => unread = unread.or(Some(stop)),
        }
    }
    match (merge::plan(store, raw, &step.params), unread) {
        (Err(MergeError::Stop(Stop::SnapshotMissing { .. })), Some(stop)) => Err(stop.into()),
        (plan, _) => plan,
    }
}

/// The plan of a merge of histories, its stocks fed in the order they would be downloaded.
fn fed(root: &Path, step: &Step, fed: &Fed) -> Result<merge::Plan, MergeError> {
    let basic = step.raw.stock_basic.clone().unwrap_or_default();
    let input = HistoryInput {
        client: step.raw.client.clone(),
        stock_basic: basic.clone(),
        index_bars: step.raw.index_bars.clone(),
        members: fed.members.clone(),
    };
    let (days, client) = (&step.params.days, step.raw.client.as_str());
    let store = (!matches!(fed.kind, Fill::First(_))).then(|| Store::open(root).unwrap());
    let store = || store.as_ref().unwrap();
    let mut histories = match &fed.kind {
        Fill::First(scope) => Histories::first_build(root, scope, days, input)?,
        Fill::Backfill => Histories::earlier(store(), days, input)?,
        Fill::Extend(scope, name) => Histories::widening(store(), (scope, name), days[0], (basic, client))?,
        Fill::Join => Histories::joining(store(), (step.raw.stock_basic.clone(), client))?.unwrap(),
    };
    assert_eq!(histories.stocks(), fed.stocks, "the stocks and days to read");
    for stock in &fed.stocks {
        if let Some(history) = fed.histories.get(&stock.code) {
            histories.stock(&stock.code, history)?;
        }
    }
    histories.finish(&step.raw.factors)
}

/// What a step's version says it was made for.
fn reason(step: &Step) -> &'static str {
    match (step.fed.as_ref().map(|fed| &fed.kind), step.refill) {
        (Some(Fill::First(_)), _) => "first_build",
        (Some(Fill::Backfill), _) => "history_backfill",
        (Some(Fill::Extend(..)), _) => "scope_extend",
        (Some(Fill::Join), _) => "members_joined",
        (None, true) => "refill",
        (None, false) => "daily_update",
    }
}

#[test]
fn every_version_is_the_python_bytes() {
    let (mut differences, mut versions, mut stops, mut files) = (Vec::new(), 0, 0, 0);
    for scenario in scenarios() {
        let name = scenario.file_name().unwrap().to_string_lossy().to_string();
        let scratch = Scratch::copy(&scenario.join("base"), &name);
        let expected = scenario.join("expected");
        for (k, step) in steps(&scenario).iter().enumerate() {
            match (run(&scratch.0, step), &step.stop) {
                (Ok(version), None) => {
                    differences.extend(compare(&name, &scratch.0, &expected, (version, reason(step))));
                    versions += 1;
                    files += read_version(&expected, version).unwrap().all_files().len();
                }
                (Err(MergeError::Stop(stop)), Some(kind)) if stop.kind() == kind => stops += 1,
                (outcome, stop) => {
                    differences.push(format!("{name} step {}: {outcome:?}, the reference: {stop:?}", k + 1))
                }
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    println!("{versions} versions merged with all {files} data files the reference's, {stops} stops the reference's");
    assert!(
        versions >= 20 && stops >= 20,
        "the fixtures hold fewer merges or stops than they should"
    );
}

/// Every kind of the flag table, the rows only the App's merge writes, has a level: none counts as unknown.
#[test]
fn every_kind_of_the_flag_table_has_a_level() {
    let unknown: Vec<_> = KINDS.iter().map(|k| k.0).filter(|k| issue_level(k).is_none()).collect();
    assert!(unknown.is_empty(), "kinds without a level: {unknown:?}");
}

/// Every kind in the issues of every version of the reference's merges (whose bytes the merges here write) has a
/// level: none counts as unknown.
#[test]
fn every_issue_the_merges_record_is_of_a_kind_with_a_level() {
    let mut kinds = BTreeSet::new();
    for scenario in scenarios() {
        let expected = scenario.join("expected");
        // A build that stops leaves no version.
        for entry in fs::read_dir(expected.join("versions")).into_iter().flatten() {
            let id = entry
                .unwrap()
                .path()
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .parse()
                .unwrap();
            let issues = &read_version(&expected, id).unwrap().files[wq_store::fields::ISSUES];
            for line in fs::read_to_string(expected.join(&issues.path)).unwrap().lines() {
                let row: Value = serde_json::from_str(line).unwrap();
                kinds.insert(row["kind"].as_str().unwrap().to_string());
            }
        }
    }
    let unknown: Vec<_> = kinds.iter().filter(|k| issue_level(k).is_none()).collect();
    assert!(unknown.is_empty(), "kinds without a level: {unknown:?}");
    assert!(
        kinds.len() >= 10,
        "the fixtures record fewer kinds than they should: {kinds:?}"
    );
}

/// The data files of version in root against the same version of expected, and its reason: one line per difference.
fn compare(name: &str, root: &Path, expected: &Path, (version, reason): (u64, &str)) -> Vec<String> {
    let (ours, theirs) = (
        read_version(root, version).unwrap(),
        read_version(expected, version).unwrap(),
    );
    let mut found = Vec::new();
    for (role, entry) in &theirs.files {
        match ours.files.get(role) {
            Some(mine) if mine.sha256 == entry.sha256 => {}
            _ => found.push(format!(
                "{name} v{version} {role}: {}",
                file_difference(root, expected, version, role)
            )),
        }
    }
    for (field, entry) in &theirs.grid {
        let blocks = |e: &wq_store::version::GridEntry| -> Vec<(i32, u64, String)> {
            e.blocks.iter().map(|b| (b.year, b.cols, b.sha256.clone())).collect()
        };
        if ours.grid.get(field).map(blocks) != Some(blocks(entry)) {
            found.push(format!(
                "{name} v{version} grid {field}: {}",
                cell_difference(root, expected, version, field)
            ));
        }
    }
    if ours.reason.code != reason {
        found.push(format!("{name} v{version}: reason {}", ours.reason.code));
    }
    if ours.scope != theirs.scope {
        found.push(format!(
            "{name} v{version}: scope {:?}, the reference's {:?}",
            ours.scope, theirs.scope
        ));
    }
    found
}

/// The scope key of a version file, as JSON (null without one).
fn scope_of(root: &Path, version: u64) -> Value {
    serde_json::to_value(read_version(root, version).unwrap().scope).unwrap()
}

/// The home's scope key, as the generator read it from the Python manifest, reaches the exported version and every
/// version of the reference's merges: the scopes the merges here are compared with.
#[test]
fn the_export_and_the_reference_keep_the_scope_of_the_home() {
    let mut scoped = 0;
    let widened = |scenario: &Path| {
        let fed = steps(scenario).into_iter().filter_map(|step| step.fed);
        fed.into_iter().any(|fed| matches!(fed.kind, Fill::Extend(..)))
    };
    let homes = scenarios().into_iter().filter(|s| s.join("scope.json").is_file());
    for scenario in homes.filter(|s| !widened(s)) {
        let home = json(&scenario.join("scope.json"));
        assert_eq!(scope_of(&scenario.join("base"), 1), home, "{}", scenario.display());
        let expected = scenario.join("expected");
        for entry in fs::read_dir(expected.join("versions")).unwrap() {
            let id: u64 = entry
                .unwrap()
                .path()
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .parse()
                .unwrap();
            assert_eq!(scope_of(&expected, id), home, "{} version {id}", scenario.display());
        }
        scoped += usize::from(!home.is_null());
    }
    assert!(
        scoped >= 5,
        "the fixtures hold {scoped} homes with a scope, fewer than they should"
    );
}

fn name_of(root: &Path, version: u64) -> String {
    read_version(root, version).unwrap().name
}

/// Every step of a scenario that makes a version, run on a copy of its base: the names of the base (Python's, as exported) and of each
/// version made. The App commits a day once where Python commits it twice (the merge, then its limit check), so its
/// numbers are its own, not those of the reference's versions.
fn names(scenario: &str) -> Vec<String> {
    let scenario = fixtures().join(scenario);
    let scratch = Scratch::copy(&scenario.join("base"), "names");
    let root = &scratch.0;
    let mut found = vec![name_of(root, 1)];
    for step in steps(&scenario).iter().filter(|step| step.stop.is_none()) {
        let version = run(root, step).unwrap();
        found.push(name_of(root, version));
    }
    assert!(wq_store::validate(root).ok());
    found
}

#[test]
fn an_update_names_its_version_by_the_last_day_it_adds() {
    assert_eq!(names("chain"), ["20261106.2", "20261110.1", "20261111.1"]);
}

/// A first build and the update after it hold: nothing the validator checks is wrong with either.
#[test]
fn a_first_build_is_a_sound_version_named_by_its_last_day() {
    let scratch = Scratch::copy(&fixtures().join("build/base"), "build");
    let made: Vec<String> = steps(&fixtures().join("build"))
        .iter()
        .map(|step| run(&scratch.0, step).unwrap())
        .map(|version| name_of(&scratch.0, version))
        .collect();
    assert_eq!(made, ["20261106.1", "20261109.1"]);
    assert!(wq_store::validate(&scratch.0).ok());
}

/// A row dropped for its date or its code is recorded on a trading day of the version, whatever day it is about: its
/// own, else the last one before it, else the first.
#[test]
fn a_first_build_records_a_dropped_row_on_a_trading_day() {
    let scenario = fixtures().join("build-late"); // rows from 2026-09-23 on, none on the last day yet
    for (name, date, code, recorded) in [
        ("no-date", "2026/11/02", "sh.688010", "2026-10-05"),
        ("unpublished", "2026-10-06", "sh.600000", "2026-10-05"),
        ("between", "2026-09-29", "sh.600000", "2026-09-29"),
        ("before", "2026-09-21", "sh.600000", "2026-09-23"),
    ] {
        let mut step = steps(&scenario).remove(0);
        let histories = &mut step.fed.as_mut().unwrap().histories;
        let rows = &mut histories.get_mut("688010.SH").unwrap().rows;
        rows.retain(|row| row[0] != date); // no stock has a row of its own on that day
        let mut odd = rows[0].clone();
        (odd[0], odd[1]) = (date.into(), code.into());
        rows.push(odd);

        let scratch = Scratch::copy(&scenario.join("base"), &format!("late-{name}"));
        run(&scratch.0, &step).unwrap();
        let issues = Store::open(&scratch.0).unwrap().issues().unwrap();
        let found = issues.iter().filter(|i| i.kind == "row_malformed");
        let found: Vec<_> = found.map(|i| (i.code.as_str(), i.date.as_str())).collect();
        assert_eq!(found, [("688010.SH", recorded)], "{name}");
        assert!(wq_store::validate(&scratch.0).ok(), "{name}");
    }
}

/// The days to build are a set: in another order and given twice they make the same version.
#[test]
fn a_first_build_takes_its_days_in_any_order() {
    let scenario = fixtures().join("build-whole");
    let scratch = Scratch::copy(&scenario.join("base"), "build-days");
    let mut step = steps(&scenario).remove(0);
    step.params.days.reverse();
    step.params.days.extend(step.params.days.clone());
    let version = run(&scratch.0, &step).unwrap();
    assert_eq!(hashes(&scratch.0, version), hashes(&scenario.join("expected"), version));
}

/// A day whose snapshot has no stock of the data scope is a trading day all the same. Python's update fails there.
#[test]
fn an_update_without_a_row_of_its_stocks_adds_the_day() {
    let scenario = fixtures().join("scoped");
    let scratch = Scratch::copy(&scenario.join("base"), "scope-none");
    let mut step = steps(&scenario).remove(0);
    let day = step.params.days[0];
    step.params.days.truncate(1);
    step.raw.members.clear();
    let snapshot = step.daily.get_mut(&day).unwrap();
    snapshot.rows.retain(|row| row[1] == "sh.600050");
    assert_eq!(snapshot.rows.len(), 1);
    let before = read_version(&scratch.0, 1).unwrap();
    let after = read_version(&scratch.0, run(&scratch.0, &step).unwrap()).unwrap();
    assert_eq!(after.calendar.days, before.calendar.days + 1);
    assert_eq!(after.codes, before.codes);
}

#[test]
fn a_refill_takes_the_next_number_of_the_day_the_data_already_had() {
    assert_eq!(names("refill"), ["20261106.2", "20261106.3", "20261106.4"]);
}

#[test]
fn a_rederive_takes_the_next_number_of_the_day_the_data_already_had() {
    let scenario = fixtures().join("overrides");
    let scratch = Scratch::copy(&scenario.join("base"), "names-rederive");
    let root = &scratch.0;
    let rederive = || name_of(root, rederived(root).0);
    assert_eq!(name_of(root, 1), "20261106.2");
    assert_eq!(rederive(), "20261106.3");
    run(root, &steps(&scenario)[0]).unwrap();
    assert_eq!(rederive(), "20261109.2");
}

/// data_status's limit_check_current of root's current version.
fn limit_check_current(root: &Path) -> bool {
    let context = wq_service::Context {
        home: Some(root.to_path_buf()),
        ..Default::default()
    };
    let (answer, _) = wq_service::call_body(&context, "data_status", b"{}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    answer["limit_check_current"]
        .as_bool()
        .unwrap_or_else(|| panic!("no data status: {answer}"))
}

/// The version an update, a refill and a rederive write says its limit check is current, and no longer once the rules or
/// the limit format are others than those it records.
#[test]
fn each_way_to_write_a_version_records_the_rules_and_limit_format_it_was_checked_with() {
    let step = |scenario: &str, root: &Path| run(root, &steps(&fixtures().join(scenario))[0]).unwrap();
    type Write<'a> = Box<dyn Fn(&Path) -> u64 + 'a>;
    let ways: [(&str, Write); 3] = [
        ("chain", Box::new(|root| step("chain", root))),
        ("refill", Box::new(|root| step("refill", root))),
        ("overrides", Box::new(|root| rederived(root).0)),
    ];
    for (scenario, write) in ways {
        let scratch = Scratch::copy(&fixtures().join(scenario).join("base"), "limit-check");
        let root = &scratch.0;
        let version = write(root);
        assert!(limit_check_current(root), "{scenario}");
        let path = root.join(format!("versions/{version}.json"));
        let written = json(&path);
        for (key, other) in [
            ("rules", Value::from("0".repeat(64))),
            ("limits_format", Value::from(0)),
        ] {
            let mut changed = written.clone();
            changed["derived"][key] = other;
            fs::write(&path, changed.to_string()).unwrap();
            assert!(!limit_check_current(root), "{scenario}: {key}");
        }
    }
}

/// What data_status tells the user of a kept version whose record does not read: the update makes the very version it
/// makes otherwise.
#[test]
fn an_update_over_an_old_version_that_does_not_read_gives_the_same_data() {
    let scenario = fixtures().join("chain");
    let steps = steps(&scenario);
    let updated = |name: &str, damage: bool| {
        let scratch = Scratch::copy(&scenario.join("base"), name);
        let root = &scratch.0;
        run(root, &steps[0]).unwrap();
        if damage {
            let old = root.join("versions/1.json");
            let record = fs::read(&old).unwrap();
            fs::write(&old, &record[..record.len() / 2]).unwrap();
        }
        let made = run(root, &steps[1]).unwrap();
        assert_eq!(Store::open(root).unwrap().id(), made);
        let doc = read_version(root, made).unwrap();
        (made, doc.name, doc.files, doc.grid)
    };
    assert_eq!(updated("damaged-version", true), updated("sound-version", false));
}

/// Where a file differs: the first differing line of an issues or securities file, else the sizes.
fn file_difference(root: &Path, expected: &Path, version: u64, role: &str) -> String {
    let bytes = |dir: &Path| {
        let doc = read_version(dir, version).unwrap();
        doc.files
            .get(role)
            .map(|f| fs::read(dir.join(&f.path)).unwrap())
            .unwrap_or_default()
    };
    let (ours, theirs) = (bytes(root), bytes(expected));
    if role == "issues" || role == "meta/securities" {
        let (a, b) = (String::from_utf8_lossy(&ours), String::from_utf8_lossy(&theirs));
        let split = |text: &str| -> Vec<String> { text.replace("},{", "},\n{").lines().map(str::to_string).collect() };
        let (a, b) = (split(&a), split(&b));
        let only_ours: Vec<&String> = a.iter().filter(|l| !b.contains(l)).take(5).collect();
        let only_theirs: Vec<&String> = b.iter().filter(|l| !a.contains(l)).take(5).collect();
        return format!("ours only {only_ours:#?}\n  the reference's only {only_theirs:#?}");
    }
    format!("{} bytes, the reference's {}", ours.len(), theirs.len())
}

/// The first few cells where a grid field differs.
fn cell_difference(root: &Path, expected: &Path, version: u64, field: &str) -> String {
    let open = |dir: &Path| {
        let copy = Scratch::copy(dir, "cells");
        let store = Store::open_version(&copy.0, version).unwrap();
        (copy, store)
    };
    let ((_a, ours), (_b, theirs)) = (open(root), open(expected));
    let spec = wq_store::fields::spec(field).unwrap();
    match spec.dtype {
        wq_store::DType::I8 => cells::<i8>(&ours, &theirs, field),
        wq_store::DType::I16 => cells::<i16>(&ours, &theirs, field),
        wq_store::DType::I32 => cells::<i32>(&ours, &theirs, field),
        wq_store::DType::I64 => cells::<i64>(&ours, &theirs, field),
        _ => cells::<f64>(&ours, &theirs, field),
    }
}

fn cells<T: GridElement + std::fmt::Debug>(ours: &Store, theirs: &Store, field: &str) -> String {
    let (a, b) = (ours.field::<T>(field).unwrap(), theirs.field::<T>(field).unwrap());
    if a.shape() != b.shape() {
        return format!("shape {:?}, the reference's {:?}", a.shape(), b.shape());
    }
    let (rows, cols) = a.shape();
    let mut found = Vec::new();
    for col in 0..cols {
        for row in 0..rows {
            let (x, y) = (a.get(row, col), b.get(row, col));
            let (u, v) = (x.as_f64(), y.as_f64());
            if u == v || (u.is_nan() && v.is_nan()) {
                continue;
            }
            let code = &ours.codes()[col];
            found.push(format!(
                "{code} {}: {x:?} vs {y:?}",
                wq_store::date::iso(ours.calendar()[row])
            ));
        }
    }
    format!("{} cells, {:?}", found.len(), &found[..found.len().min(5)])
}

#[test]
fn the_flag_table_is_the_references() {
    let flags = json(&fixtures().join("flags.json"));
    let kinds: Vec<Vec<String>> = serde_json::from_value(flags["kinds"].clone()).unwrap();
    let ours: Vec<Vec<String>> = KINDS
        .iter()
        .map(|(k, t, a)| vec![k.to_string(), t.to_string(), a.to_string()])
        .collect();
    assert_eq!(ours, kinds);
    let checks: Vec<(String, String, Vec<String>)> = serde_json::from_value(flags["checks"].clone()).unwrap();
    let ours: Vec<(String, String, Vec<String>)> = CHECKS
        .iter()
        .map(|c| {
            (
                c.kind.into(),
                c.name.into(),
                c.fields.iter().map(|f| f.to_string()).collect(),
            )
        })
        .collect();
    assert_eq!(ours, checks);
    let conflicts: Vec<(String, Vec<String>)> = serde_json::from_value(flags["conflicts"].clone()).unwrap();
    let ours: Vec<(String, Vec<String>)> = CONFLICTS
        .iter()
        .map(|(kind, fields)| (kind.to_string(), fields.iter().map(|f| f.to_string()).collect()))
        .collect();
    assert_eq!(ours, conflicts);
}

#[test]
fn a_plan_made_before_another_commit_stops_and_writes_nothing() {
    let scenario = fixtures().join("plain");
    let scratch = Scratch::copy(&scenario.join("base"), "stale");
    let first = &steps(&scenario)[0];
    let plan = |root: &Path| planned(&Store::open(root).unwrap(), first).unwrap();
    let (early, late) = (plan(&scratch.0), plan(&scratch.0));
    let version = merge::commit(&scratch.0, early, Some(STAMP.into())).unwrap();
    match merge::commit(&scratch.0, late, Some(STAMP.into())) {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "stale_plan"),
        other => panic!("the stale plan gave {other:?}"),
    }
    assert_eq!(Store::open(&scratch.0).unwrap().id(), version);
}

/// An overrides file classifying the Beijing stock a merger and 600020.SH forced (the overrides fixture's first step
/// makes 600020.SH a merger and leaves the Beijing stock to the rule).
const OVERRIDDEN: &str = "[\"830010.BJ\"]\nkind = \"merger\"\nevidence = \"公告\"\nsource = \"交易所\"\n\n\
                          [\"600020.SH\"]\nkind = \"forced\"\nevidence = \"公告\"\nsource = \"交易所\"\n";

/// The validator's warnings about the overrides file.
fn overrides_warnings(root: &Path) -> Vec<String> {
    let report = wq_store::validate(root);
    let warnings = report.problems.iter().filter(|p| p.level == wq_store::Level::Warning);
    warnings
        .filter(|p| p.path == delistings::OVERRIDES)
        .map(|p| p.message.clone())
        .collect()
}

/// Rederive root's current version and commit it: (new version, codes whose delisting changed).
fn rederived(root: &Path) -> (u64, usize) {
    let store = Store::open(root).unwrap();
    let plan = merge::rederive(&store).unwrap();
    let changed = plan.delistings_changed(&store).unwrap();
    drop(store);
    (merge::commit(root, plan, Some(STAMP.into())).unwrap(), changed)
}

/// Every file and grid block of a version by role, with its sha256.
fn hashes(root: &Path, version: u64) -> BTreeMap<String, String> {
    let doc = read_version(root, version).unwrap();
    let files = doc.files.iter().map(|(role, f)| (role.clone(), f.sha256.clone()));
    let blocks = doc.grid.iter().flat_map(|(field, g)| {
        g.blocks
            .iter()
            .map(move |b| (format!("grid/{field}/{}", b.year), b.sha256.clone()))
    });
    files.chain(blocks).collect()
}

#[test]
fn a_rederive_follows_a_changed_overrides_file_and_changes_nothing_else() {
    let scenario = fixtures().join("overrides");
    let scratch = Scratch::copy(&scenario.join("base"), "rederive");
    let root = &scratch.0;
    let merged = run(root, &steps(&scenario)[0]).unwrap();
    assert!(overrides_warnings(root).is_empty());
    fs::write(root.join(delistings::OVERRIDES), OVERRIDDEN).unwrap();
    assert_eq!(
        overrides_warnings(root).len(),
        1,
        "validate warns about the changed file"
    );

    let (version, changed) = rederived(root);

    let store = Store::open(root).unwrap();
    let kind = |code: &str| {
        let col = store.codes().iter().position(|c| c == code).unwrap();
        let delisting = store.securities().unwrap()[col]
            .as_ref()
            .unwrap()
            .delisting
            .clone()
            .unwrap();
        (delisting.kind, delisting.by)
    };
    assert_eq!(kind("600020.SH"), ("forced".into(), "override".into()));
    assert_eq!(kind("830010.BJ"), ("merger".into(), "override".into()));
    assert_eq!(changed, 2);
    let doc = read_version(root, version).unwrap();
    assert_eq!(
        delistings::recorded(&doc),
        delistings::digest(Some(OVERRIDDEN.as_bytes()))
    );
    let (before, after) = (hashes(root, merged), hashes(root, version));
    let differ: Vec<&String> = after
        .keys()
        .filter(|role| before.get(*role) != after.get(*role))
        .collect();
    assert_eq!(differ, ["meta/securities"], "only the securities change");
    assert!(overrides_warnings(root).is_empty());
    let scope = scope_of(root, version);
    assert!(!scope.is_null(), "the overrides home has a scope");
    assert_eq!(
        scope,
        json(&scenario.join("scope.json")),
        "the rederive keeps the scope"
    );
}

#[test]
fn after_a_rederive_the_previous_version_is_the_old_current_one_and_a_rollback_returns_to_it() {
    let scratch = Scratch::copy(&fixtures().join("overrides").join("base"), "rederive-rollback");
    let root = &scratch.0;
    let (version, _) = rederived(root);
    let manifest = || wq_store::read_manifest(root).unwrap().unwrap();
    assert_eq!((manifest().current, manifest().previous), (version, Some(1)));

    let back = wq_store::Change {
        action: wq_store::Action::Use,
        version: 1,
        seen: &manifest().state(),
        dry_run: false,
    };
    wq_store::change(root, back, 1_797_000_000).unwrap();

    assert_eq!(manifest().current, 1);
}

#[test]
fn a_malformed_overrides_file_stops_the_rederive_and_writes_nothing() {
    let scratch = Scratch::copy(&fixtures().join("overrides").join("base"), "rederive-malformed");
    let root = &scratch.0;
    fs::write(
        root.join(delistings::OVERRIDES),
        "[\"600020.SH\"]\nkind = \"delisted\"\n",
    )
    .unwrap();

    match merge::rederive(&Store::open(root).unwrap()) {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "overrides"),
        other => panic!("the malformed file gave {:?}", other.map(|plan| plan.base())),
    }
    assert_eq!(Store::open(root).unwrap().id(), 1);
}

/// Taken for no file, it would give every stock the user classified the rule's kind again.
#[cfg(unix)]
#[test]
fn an_overrides_folder_that_may_not_be_opened_stops_the_rederive_and_writes_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::copy(&fixtures().join("overrides").join("base"), "rederive-closed");
    let root = &scratch.0;
    let folder = root.join("overrides");
    fs::create_dir_all(&folder).unwrap();
    fs::write(root.join(delistings::OVERRIDES), OVERRIDDEN).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    let stopped = merge::rederive(&Store::open(root).unwrap()).map(|plan| plan.base());
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

    match stopped {
        Err(MergeError::Stop(stop)) => assert_eq!(stop.kind(), "overrides"),
        other => panic!("the closed folder gave {other:?}"),
    }
    assert_eq!(Store::open(root).unwrap().id(), 1);
}

#[test]
fn a_rederive_with_nothing_changed_keeps_every_file_the_adjustment_rows_included() {
    let scenario = fixtures().join("adjustment");
    let scratch = Scratch::copy(&scenario.join("base"), "rederive-same");
    let root = &scratch.0;
    let merged = run(root, &steps(&scenario)[0]).unwrap();
    let issues = Store::open(root).unwrap().issues().unwrap();
    assert!(
        issues.iter().any(|i| i.kind == "event_missing"),
        "the merge recorded adjustment rows"
    );

    let (version, changed) = rederived(root);

    assert_eq!(changed, 0);
    assert_eq!(hashes(root, version), hashes(root, merged));
}

/// A data directory of an older format stops a writer with a Chinese sentence that says to export it again or to build
/// anew in an empty folder; one of a newer format, to update WeQuant. Opening it for a rederive stops the same way, and
/// nothing is written.
#[test]
fn a_data_directory_of_another_format_stops_a_writer_in_chinese() {
    let cases = [
        (
            VERSION_FORMAT - 1,
            "这个数据目录是旧格式",
            "请重新导出，或者选一个空文件夹重新建库",
        ),
        (
            VERSION_FORMAT + 1,
            "这个数据目录是更新的 WeQuant 写的",
            "请先更新 WeQuant",
        ),
    ];
    for (format, what, how) in cases {
        let scenario = fixtures().join("plain");
        let scratch = Scratch::copy(&scenario.join("base"), "format");
        let first = &steps(&scenario)[0];
        let plan = planned(&Store::open(&scratch.0).unwrap(), first).unwrap();
        let path = scratch.0.join("versions/1.json");
        let mut doc = json(&path);
        doc["format"] = format.into();
        fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let stopped = |error: MergeError| match error {
            MergeError::Stop(stop) if stop.kind() == "other_format" => stop.to_string(),
            other => panic!("format {format}: {other:?}"),
        };
        let texts = [
            stopped(merge::commit(&scratch.0, plan, Some(STAMP.into())).unwrap_err()),
            stopped(MergeError::from(Store::open(&scratch.0).unwrap_err())),
        ];
        for text in texts {
            assert!(text.starts_with(what) && text.contains(how), "{text}");
            assert!(text.ends_with("数据库没有改动"), "{text}");
        }
        assert!(
            !scratch.0.join("versions/2.json").exists(),
            "format {format}: a version was written"
        );
    }
}
