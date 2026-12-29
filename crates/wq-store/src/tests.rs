//! Behaviour of reading, committing, rolling back, cleaning up and validating, on synthetic data.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use crate::clean::gc;
use crate::date::{days_from_civil, iso};
use crate::encode::{TableData, sha256_hex};
use crate::fields::{self, FIELDS, NA_I32, NA_I64};
use crate::lock::WRITE_LOCK;
use crate::read::{Matrix, Security, Store, read_manifest, read_version};
use crate::roles::Changed;
use crate::validate::{Level, Options, Report, validate, validate_with};
use crate::views;
use crate::write::{Stop, VersionMeta, Writer, year_ranges};
use crate::{Action, Change, Code, Error, Refusal, change, code_bytes};

mod changes;
mod clean;
mod first_build;
mod rebuild;
pub(crate) mod relocate;
mod usage;

thread_local! {
    /// Makes every sync_dir of the thread fail, as some network drives do.
    pub(crate) static NO_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A path's end whose rename is refused to the thread, after it was done or not at all.
    /// The disk gives no file a second name.
    pub(crate) static NO_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static REFUSED: std::cell::Cell<Option<(&'static str, bool)>> = const { std::cell::Cell::new(None) };
    /// How many more files the thread's clean-ups delete before they stop, as if the power went.
    static LIVES: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Whether a clean-up of this thread has died before its next file.
pub(crate) fn died() -> bool {
    let left = LIVES.get();
    LIVES.set(left.map(|n| n.saturating_sub(1)));
    left == Some(0)
}

/// A fresh empty folder under the system's temporary folder, removed when dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static MADE: AtomicU64 = AtomicU64::new(0);
        let n = MADE.fetch_add(1, Ordering::Relaxed); // two threads may read the same nanosecond
        let path = std::env::temp_dir().join(format!("wq-store-{name}-{}-{nanos}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The user's change of a version they see as it is now.
fn act(root: &Path, action: Action, version: u64, now: i64) -> crate::Result<Changed> {
    let seen = read_manifest(root)
        .ok()
        .flatten()
        .map(|m| m.state())
        .unwrap_or_default();
    let asked = Change {
        action,
        version,
        seen: &seen,
        dry_run: false,
    };
    change(root, asked, now)
}

fn refused<T: std::fmt::Debug>(outcome: crate::Result<T>) -> Refusal {
    match outcome {
        Err(Error::Refused { why, .. }) => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// xorshift64: the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Grid {
    I8(Matrix<i8>),
    I16(Matrix<i16>),
    I32(Matrix<i32>),
    I64(Matrix<i64>),
    F64(Matrix<f64>),
}

/// A synthetic market: weekdays from mid-December 2023 to early January 2025, four codes, the last listed in June
/// 2024, one suspended once a week, one adjustment event, one index.
#[derive(Clone, Debug)]
struct Sample {
    calendar: Vec<i32>,
    codes: Vec<String>,
    grids: BTreeMap<&'static str, Grid>,
    factors: Vec<(u32, i32, f64)>,
    /// data_issues lines, in order.
    issues: Vec<String>,
}

const CODES: [&str; 4] = ["600000.SH", "000001.SZ", "300750.SZ", "688001.SH"];

impl Sample {
    fn new(seed: u64) -> Sample {
        let (first, last) = (days_from_civil(2023, 12, 15), days_from_civil(2025, 1, 8));
        // 1970-01-01 was a Thursday: (d + 3) % 7 < 5 is Monday to Friday.
        let calendar: Vec<i32> = (first..=last).filter(|d| (d + 3).rem_euclid(7) < 5).collect();
        let (t, n) = (calendar.len(), CODES.len());
        let june = calendar.partition_point(|&d| d < days_from_civil(2024, 6, 3));
        let listed_from = |c: usize| if c == 3 { june } else { 0 };
        let mut rng = Rng(seed | 1);
        let mut prices: [Matrix<i32>; 7] = std::array::from_fn(|_| Matrix::filled(t, n, NA_I32));
        let [open, high, low, close, preclose, up, down] = &mut prices;
        let mut volume = Matrix::filled(t, n, NA_I64);
        let mut amount = Matrix::filled(t, n, f64::NAN);
        let mut turn = Matrix::filled(t, n, f64::NAN);
        let mut tradestatus = Matrix::filled(t, n, -1i8);
        let mut st = Matrix::filled(t, n, -1i8);
        let mut status = Matrix::filled(t, n, 0i8);
        let mut list_days = Matrix::filled(t, n, 0i16);
        let mut state = Matrix::filled(t, n, 0i8);
        let mut source = Matrix::filled(t, n, fields::PRECLOSE_NONE);
        for c in 0..n {
            let mut last_close: Option<i32> = None;
            for r in listed_from(c)..t {
                list_days.set(r, c, (r - listed_from(c) + 1) as i16);
                tradestatus.set(r, c, 1);
                st.set(r, c, i8::from(c == 1 && r < 40));
                if r % 7 == 3 && c == 2 {
                    status.set(r, c, 2);
                    tradestatus.set(r, c, 0);
                    continue;
                }
                let pre = last_close.unwrap_or(10_000 + 1000 * c as i32);
                let cl = (pre + rng.below(1001) as i32 - 500).max(100);
                let (hi, lo) = (cl.max(pre) + rng.below(50) as i32, cl.min(pre) - rng.below(50) as i32);
                open.set(r, c, pre);
                high.set(r, c, hi);
                low.set(r, c, lo.max(1));
                close.set(r, c, cl);
                let shares = 100 * (1 + rng.below(100_000) as i64);
                volume.set(r, c, shares);
                amount.set(r, c, shares as f64 * f64::from(cl) / 1000.0);
                if c != 0 {
                    turn.set(r, c, rng.below(1000) as f64 / 100.0);
                }
                status.set(r, c, 1);
                match last_close {
                    Some(p) => {
                        preclose.set(r, c, p);
                        source.set(r, c, fields::PRECLOSE_SOURCED);
                        state.set(r, c, 1);
                        up.set(r, c, p + p / 10);
                        down.set(r, c, p - p / 10);
                    }
                    None => state.set(r, c, 3),
                }
                last_close = Some(cl);
            }
        }
        let mut grids = BTreeMap::new();
        let names = ["open", "high", "low", "close", "preclose", "limit_up", "limit_down"];
        for (name, m) in names.into_iter().zip(prices) {
            grids.insert(name, Grid::I32(m));
        }
        grids.insert("volume", Grid::I64(volume));
        grids.insert("amount", Grid::F64(amount));
        grids.insert("turn", Grid::F64(turn));
        grids.insert("tradestatus", Grid::I8(tradestatus));
        grids.insert("st", Grid::I8(st));
        grids.insert("preclose_source", Grid::I8(source));
        grids.insert("status", Grid::I8(status));
        grids.insert("limit_state", Grid::I8(state));
        grids.insert("list_days", Grid::I16(list_days));
        grids.insert("delisting", Grid::I16(Matrix::filled(t, n, 0)));
        let factors = vec![
            (0, days_from_civil(2023, 1, 1), 1.0),
            (0, days_from_civil(2024, 6, 15), 1.25),
            (2, calendar[0], 1.0),
        ];
        Sample {
            calendar,
            codes: CODES.iter().map(|c| c.to_string()).collect(),
            grids,
            factors,
            issues: vec![issue_line("bars", "300750.SZ", "2024-01-03", "off_scale")],
        }
    }

    fn security(&self, c: usize) -> Security {
        Security {
            code: self.codes[c].clone(),
            exchange: self.codes[c][7..].to_string(),
            board: "main".into(),
            first_date: iso(self.calendar[0]),
            last_date: iso(*self.calendar.last().unwrap()),
            list_date: None,
            delist_date: None,
            name: Some(format!("股票{c}")),
            source: "test".into(),
            delisting_days: 0,
            list_days_bound: true,
            delisting: None,
        }
    }

    /// The sample with one more code, which has no value.
    fn with(&self, code: &str) -> Sample {
        let mut more = self.clone();
        more.codes.push(code.into());
        let n = more.codes.len();
        for (name, grid) in more.grids.iter_mut() {
            let fill = fields::spec(name).unwrap().fill;
            match grid {
                Grid::I8(m) => *m = pad(m, n, crate::GridElement::from_fill(fill)),
                Grid::I16(m) => *m = pad(m, n, crate::GridElement::from_fill(fill)),
                Grid::I32(m) => *m = pad(m, n, crate::GridElement::from_fill(fill)),
                Grid::I64(m) => *m = pad(m, n, crate::GridElement::from_fill(fill)),
                Grid::F64(m) => *m = pad(m, n, crate::GridElement::from_fill(fill)),
            }
        }
        more
    }

    fn put(&self, writer: &mut Writer) {
        self.try_put(writer).unwrap();
    }

    /// Put every file of the sample into writer.
    fn try_put(&self, writer: &mut Writer) -> crate::Result<()> {
        writer.put_calendar(&self.calendar)?;
        writer.put_codes(&self.codes)?;
        let securities: Vec<Option<Security>> = (0..self.codes.len()).map(|c| Some(self.security(c))).collect();
        writer.put_securities(&securities)?;
        for (name, grid) in &self.grids {
            match grid {
                Grid::I8(m) => writer.put_field(name, m),
                Grid::I16(m) => writer.put_field(name, m),
                Grid::I32(m) => writer.put_field(name, m),
                Grid::I64(m) => writer.put_field(name, m),
                Grid::F64(m) => writer.put_field(name, m),
            }?;
        }
        let cols: Vec<u32> = self.factors.iter().map(|f| f.0).collect();
        let days: Vec<i32> = self.factors.iter().map(|f| f.1).collect();
        let values: Vec<f64> = self.factors.iter().map(|f| f.2).collect();
        let table = TableData::new(cols.len()).column("col", &cols).unwrap();
        let table = table
            .column("ex_date", &days)
            .unwrap()
            .column("factor", &values)
            .unwrap();
        writer.put_table(fields::FACTORS.role, &table)?;
        let code = |s: &str| code_bytes(s).unwrap();
        let index = [code("000300.SH"), code("000300.SH")];
        let members = [code("000001.SZ"), code("600000.SH")];
        let starts = [self.calendar[0], days_from_civil(2024, 3, 1)];
        let ends = [days_from_civil(2030, 1, 1), days_from_civil(2024, 9, 30)];
        let table = TableData::new(2)
            .column("index", &index)
            .unwrap()
            .column("code", &members)
            .unwrap();
        let table = table.column("start", &starts).unwrap().column("end", &ends).unwrap();
        writer.put_table(fields::MEMBERS.role, &table)?;
        let t = self.calendar.len();
        let closes: Vec<i32> = (0..t as i32).map(|i| 3_500_000 + i * 10).collect();
        let table = TableData::new(t)
            .column("code", &vec![code("000300.SH"); t])
            .and_then(|x| x.column("date", &self.calendar))
            .and_then(|x| x.column("open", &closes))
            .and_then(|x| x.column("high", &closes))
            .and_then(|x| x.column("low", &closes))
            .and_then(|x| x.column("close", &closes))
            .and_then(|x| x.column("volume", &vec![1_000_000i64; t]))
            .and_then(|x| x.column("amount", &vec![1e9f64; t]))
            .unwrap();
        writer.put_table(fields::INDEX_BARS.role, &table)?;
        let mut issues = self.issues.clone();
        issues.sort();
        writer.put_json(fields::ISSUES, issues.concat().as_bytes())
    }

    fn commit(&self, root: &Path, reason: &str) -> u64 {
        let mut writer = Writer::begin(root).unwrap();
        self.put(&mut writer);
        writer.commit(meta(reason)).unwrap()
    }

    /// The market as it stood after its first rows trading days: the calendar, every grid and the index's bars end
    /// there, and the factors with it.
    fn first(&self, rows: usize) -> Sample {
        self.on(&(0..rows).collect::<Vec<_>>())
    }

    /// The market with only these rows' trading days.
    fn on(&self, rows: &[usize]) -> Sample {
        fn cut<T: Copy>(m: &Matrix<T>, rows: &[usize]) -> Matrix<T> {
            let columns = (0..m.cols()).flat_map(|c| rows.iter().map(move |&row| m.get(row, c)));
            Matrix::new(rows.len(), m.cols(), columns.collect())
        }
        let grids = self.grids.iter().map(|(&name, grid)| {
            let grid = match grid {
                Grid::I8(m) => Grid::I8(cut(m, rows)),
                Grid::I16(m) => Grid::I16(cut(m, rows)),
                Grid::I32(m) => Grid::I32(cut(m, rows)),
                Grid::I64(m) => Grid::I64(cut(m, rows)),
                Grid::F64(m) => Grid::F64(cut(m, rows)),
            };
            (name, grid)
        });
        let last = self.calendar[rows[rows.len() - 1]];
        Sample {
            calendar: rows.iter().map(|&row| self.calendar[row]).collect(),
            codes: self.codes.clone(),
            grids: grids.collect(),
            factors: self.factors.iter().copied().filter(|f| f.1 <= last).collect(),
            issues: self.issues.clone(),
        }
    }

    fn i32(&mut self, name: &'static str) -> &mut Matrix<i32> {
        match self.grids.get_mut(name) {
            Some(Grid::I32(m)) => m,
            _ => panic!("{name} is not i32"),
        }
    }
}

/// A data_issues line (sorted lines sort as the format wants: by table, code, date, kind).
fn issue_line(table: &str, code: &str, date: &str, kind: &str) -> String {
    format!(
        r#"{{"table":"{table}","code":"{code}","date":"{date}","kind":"{kind}","action":"flagged","detail":null,"source":"test"}}"#
    ) + "\n"
}

fn meta(reason: &str) -> VersionMeta {
    VersionMeta {
        created_at: Some("2026-12-12T00:00:00+00:00".into()),
        ..VersionMeta::new(reason)
    }
}

/// Every field read back equals what was written, bit for bit.
fn assert_reads(root: &Path, sample: &Sample) {
    assert_same(&Store::open(root).unwrap(), sample);
}

fn assert_same(store: &Store, sample: &Sample) {
    assert_eq!(store.calendar(), sample.calendar.as_slice());
    assert_eq!(store.codes(), sample.codes.as_slice());
    let all = 0..sample.calendar.len();
    for (name, grid) in &sample.grids {
        match grid {
            Grid::I8(m) => assert_eq!(
                &store.field::<i8>(name).unwrap().matrix(all.clone()).unwrap(),
                m,
                "{name}"
            ),
            Grid::I16(m) => assert_eq!(
                &store.field::<i16>(name).unwrap().matrix(all.clone()).unwrap(),
                m,
                "{name}"
            ),
            Grid::I32(m) => assert_eq!(
                &store.field::<i32>(name).unwrap().matrix(all.clone()).unwrap(),
                m,
                "{name}"
            ),
            Grid::I64(m) => assert_eq!(
                &store.field::<i64>(name).unwrap().matrix(all.clone()).unwrap(),
                m,
                "{name}"
            ),
            Grid::F64(m) => {
                let found = store.field::<f64>(name).unwrap().matrix(all.clone()).unwrap();
                let bits = |m: &Matrix<f64>| m.data().iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                assert_eq!(bits(&found), bits(m), "{name}");
            }
        }
    }
}

/// m with columns of fill up to n.
fn pad<T: Copy>(m: &Matrix<T>, n: usize, fill: T) -> Matrix<T> {
    let mut data = m.data().to_vec();
    data.extend(std::iter::repeat_n(fill, m.rows() * (n - m.cols())));
    Matrix::new(m.rows(), n, data)
}

fn clean(report: &Report) {
    assert!(report.problems.is_empty(), "{report}");
}

fn has_error(report: &Report, words: &str) {
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.level == Level::Error && (p.path.contains(words) || p.message.contains(words))),
        "no error saying {words:?} in:\n{report}"
    );
}

#[test]
fn fields_read_back_bit_for_bit_and_the_directory_validates() {
    let dir = TempDir::new("roundtrip");
    let sample = Sample::new(7);
    assert_eq!(sample.commit(dir.path(), "first_build"), 1);
    assert_reads(dir.path(), &sample);
    clean(&validate(dir.path()));
    let store = Store::open(dir.path()).unwrap();
    // Three years; 688001.SH, last on the axis, has no data in 2023: that block is narrower.
    let close = store.field::<i32>("close").unwrap();
    let widths: Vec<(i32, usize)> = close.blocks().iter().map(|b| (b.year, b.cols)).collect();
    assert_eq!(widths, vec![(2023, 3), (2024, 4), (2025, 4)]);
    // A range across a year boundary, chosen columns in another order, single cells.
    let rows = 5..20;
    let part = close.matrix_cols(rows.clone(), &[3, 0]).unwrap();
    let Grid::I32(full) = &sample.grids["close"] else {
        unreachable!()
    };
    for (k, &c) in [3usize, 0].iter().enumerate() {
        assert_eq!(part.column(k), &full.column(c)[rows.clone()]);
    }
    assert_eq!(close.get(3, 3), NA_I32);
    assert_eq!(close.get(150, 1), full.get(150, 1));
    assert!(close.matrix(0..sample.calendar.len() + 1).is_err());
    assert!(store.field::<i64>("close").is_err());
}

#[test]
fn views_compute_what_the_panel_computes() {
    let dir = TempDir::new("views");
    Sample::new(3).commit(dir.path(), "first_build");
    let store = Store::open(dir.path()).unwrap();
    let all = 0..store.calendar().len();
    let close = store.field::<i32>("close").unwrap().matrix(all.clone()).unwrap();
    let yuan = views::yuan(&close);
    for (&v, &y) in close.data().iter().zip(yuan.data()) {
        let want = if v == NA_I32 { f64::NAN } else { f64::from(v) / 1000.0 };
        assert_eq!(y.to_bits(), want.to_bits());
    }
    let factor = views::factor(&store, all.clone()).unwrap();
    let event = store.calendar().partition_point(|&d| d < days_from_civil(2024, 6, 15));
    assert!(factor.column(0)[..event].iter().all(|&f| f == 1.0));
    assert!(factor.column(0)[event..].iter().all(|&f| f == 1.25));
    assert!(factor.column(1).iter().chain(factor.column(2)).all(|&f| f == 1.0));
    let around = views::factor(&store, event - 2..event + 2).unwrap();
    assert_eq!(around.column(0), &[1.0, 1.0, 1.25, 1.25]);
    let member = views::member(&store, "000300.SH", all.clone()).unwrap();
    let joined = store.calendar().partition_point(|&d| d < days_from_civil(2024, 3, 1));
    let left = store.calendar().partition_point(|&d| d <= days_from_civil(2024, 9, 30));
    assert!(member.column(1).iter().all(|&m| m == 1));
    assert!(member.column(0)[..joined].iter().all(|&m| m == 0));
    assert!(member.column(0)[joined..left].iter().all(|&m| m == 1));
    assert!(member.column(0)[left..].iter().all(|&m| m == 0));
    assert!(member.column(2).iter().all(|&m| m == 0));
    assert!(
        views::member(&store, "000905.SH", all.clone())
            .unwrap()
            .data()
            .iter()
            .all(|&m| m == -1)
    );
    assert_eq!(
        views::index_close(&store, "000300.SH", 2..4).unwrap(),
        vec![3500.02, 3500.03]
    );
    let state = store.field::<i8>("limit_state").unwrap().matrix(all.clone()).unwrap();
    let up = store.field::<i32>("limit_up").unwrap().matrix(all).unwrap();
    let up = views::limit_yuan(&up, &state, f64::INFINITY);
    assert!(
        up.data()
            .iter()
            .zip(state.data())
            .all(|(u, &s)| u.is_finite() == (s == 1))
    );
}

#[test]
fn issues_read_and_written_back_are_the_same_bytes() {
    let mut sample = Sample::new(3);
    let detail = issue_line("bars", "600000.SH", "2024-01-04", "price_missing")
        .replace(r#""detail":null"#, r#""detail":"close: 空值 \"x\"""#);
    sample.issues.push(detail);
    let dir = TempDir::new("issues-back");
    sample.commit(dir.path(), "first_build");
    let store = Store::open(dir.path()).unwrap();
    let issues = store.issues().unwrap();
    assert!(issues.iter().any(|i| i.detail.as_deref() == Some("close: 空值 \"x\"")));
    let bytes = crate::issue_lines(&issues).unwrap();
    assert_eq!(crate::sha256_hex(&bytes), store.doc().files[fields::ISSUES].sha256);
}

/// from_columns hands each column its own cells, zeroed; without rows or columns there is nothing to fill.
#[test]
fn a_matrix_is_filled_column_by_column() {
    let filled = Matrix::from_columns(3, 2, |col, cells| {
        assert_eq!(cells, [0, 0, 0]);
        cells[col] = 7;
    });
    assert_eq!(filled, Matrix::new(3, 2, vec![7, 0, 0, 0, 7, 0]));
    for (rows, cols) in [(0, 2), (3, 0)] {
        let empty = Matrix::from_columns(rows, cols, |_, _: &mut [i32]| panic!("nothing to fill"));
        assert_eq!((empty.rows(), empty.cols()), (rows, cols));
    }
}

/// A commit names its version by its last trading day and one past the highest number of that day among the versions
/// on disk; a name once given stays.
#[test]
fn a_version_is_named_by_its_last_day_and_the_next_number_of_that_day() {
    let dir = TempDir::new("names");
    let root = dir.path();
    let (earlier, later) = (Sample::new(3).first(20), Sample::new(3).first(21));
    let days = [&earlier, &later].map(|sample| iso(*sample.calendar.last().unwrap()).replace('-', ""));
    let name = |id| read_version(root, id).unwrap().name;
    for id in 1..=4 {
        assert_eq!(earlier.commit(root, "daily_update"), id);
        assert_eq!(
            name(id),
            format!("{}.{id}", days[0]),
            "two versions stay, so a count would repeat"
        );
    }
    assert_eq!(later.commit(root, "daily_update"), 5);
    assert_eq!((name(4), name(5)), (format!("{}.4", days[0]), format!("{}.1", days[1])));
    clean(&validate(root));
}

/// A version no role keeps but a reader still holds keeps its name to itself.
#[test]
fn a_version_a_reader_holds_keeps_its_name() {
    let dir = TempDir::new("names-held");
    let root = dir.path();
    let (earlier, later) = (Sample::new(3).first(20), Sample::new(3).first(21));
    earlier.commit(root, "daily_update");
    earlier.commit(root, "daily_update");
    let held = Store::open_version(root, 2).unwrap();
    act(root, Action::Use, 1, NOW).unwrap();
    later.commit(root, "daily_update");
    assert!(!read_manifest(root).unwrap().unwrap().kept().contains(&2));
    let made = earlier.commit(root, "daily_update");
    let number = |id| crate::name::parts(&read_version(root, id).unwrap().name).unwrap().1;
    assert_eq!((number(2), number(made)), (2, 3));
    drop(held);
}

#[test]
fn a_commit_that_finds_no_number_left_for_its_day_is_refused() {
    let dir = fresh("names-full");
    let day = iso(*Sample::new(29).calendar.last().unwrap()).replace('-', "");
    edit_version(dir.path(), |doc| doc["name"] = format!("{day}.{}", u32::MAX).into());
    clean(&validate(dir.path()));
    let mut writer = Writer::begin(dir.path()).unwrap();
    Sample::new(29).put(&mut writer);
    let Err(Error::Invalid(message)) = writer.commit(meta("daily_update")) else {
        panic!("a version was committed without a valid name");
    };
    assert!(message.contains("YYYYMMDD.N"), "{message}");
    assert!(read_version(dir.path(), 2).is_err(), "nothing is written");
}

#[test]
fn the_validator_finds_a_name_that_is_none_and_one_two_versions_share() {
    let dir = fresh("names-shape");
    edit_version(dir.path(), |doc| doc["name"] = "2024-01-19.1".into());
    has_error(&validate(dir.path()), "is not YYYYMMDD.N");
    let dir = fresh("names-missing");
    edit_version(dir.path(), |doc| {
        doc.as_object_mut().unwrap().remove("name");
    });
    has_error(&validate(dir.path()), "missing field `name`");
    let dir = fresh("names-shared");
    Sample::new(29).commit(dir.path(), "daily_update");
    let second = read_version(dir.path(), 2).unwrap().name;
    edit_version(dir.path(), |doc| doc["name"] = second.clone().into());
    has_error(&validate(dir.path()), &format!("its name {second} is version 1's too"));
}

/// A code the version no longer holds stays on the axis with securities null; it is no index member, though the
/// members table still holds its span (Panel.member counts the version's codes only).
#[test]
fn a_code_the_version_does_not_hold_is_no_member() {
    let dir = TempDir::new("member-held");
    Sample::new(3).commit(dir.path(), "first_build");
    let base = Store::open(dir.path()).unwrap();
    let keys: Vec<String> = base.doc().files.keys().chain(base.doc().grid.keys()).cloned().collect();
    let mut securities = base.securities().unwrap().to_vec();
    drop(base);
    securities[1] = None;
    let mut writer = Writer::begin(dir.path()).unwrap();
    for key in keys.iter().filter(|key| *key != fields::SECURITIES) {
        writer.keep(key).unwrap();
    }
    writer.put_securities(&securities).unwrap();
    writer.commit(VersionMeta::new("test")).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let member = views::member(&store, "000300.SH", 0..store.calendar().len()).unwrap();
    assert!(
        member.column(1).iter().all(|&m| m == 0),
        "held, the code is a member throughout"
    );
}

#[test]
fn a_second_version_reuses_unchanged_blocks_and_the_axis_grows() {
    let dir = TempDir::new("reuse");
    let first = Sample::new(11);
    first.commit(dir.path(), "first_build");
    let mut second = first.clone();
    let last = second.calendar.len() - 1;
    let previous = second.i32("close").get(last, 0);
    second.i32("close").set(last, 0, previous + 1);
    let second = second.with("920001.BJ");
    assert_eq!(second.commit(dir.path(), "daily_update"), 2);
    assert_reads(dir.path(), &second);
    clean(&validate(dir.path()));
    let (v1, v2) = (
        read_version(dir.path(), 1).unwrap(),
        read_version(dir.path(), 2).unwrap(),
    );
    let blocks = |v: &crate::version::VersionDoc, name: &str| -> Vec<String> {
        v.grid[name].blocks.iter().map(|b| b.path.clone()).collect()
    };
    assert_eq!(blocks(&v1, "close")[..2], blocks(&v2, "close")[..2]);
    assert_ne!(blocks(&v1, "close")[2], blocks(&v2, "close")[2]);
    assert_eq!(blocks(&v1, "open"), blocks(&v2, "open"));
    // The previous version reads as it was, its axis one code shorter.
    assert_same(&Store::open_version(dir.path(), 1).unwrap(), &first);
    // The axis only grows.
    let mut writer = Writer::begin(dir.path()).unwrap();
    assert!(matches!(writer.put_codes(&first.codes[1..]), Err(Error::Invalid(_))));
}

/// The sample's "open" put with only its last year's cells, the two before as the base has them.
fn carry_open(sample: &mut Sample, writer: &mut Writer) -> crate::Result<()> {
    let (_, last) = year_ranges(&sample.calendar).pop().unwrap();
    let (open, codes) = (sample.i32("open"), 0..CODES.len());
    let cells = codes.flat_map(|c| open.column(c)[last.clone()].to_vec()).collect();
    let cells = Matrix::new(last.len(), CODES.len(), cells);
    writer.put_years("open", &[None, None, Some(&cells)])
}

/// Three versions after the first, each with other cells in its last year alone: the first is cleaned up by then, but
/// not the files of its years before.
#[test]
fn years_carried_over_are_the_blocks_a_whole_field_makes_and_stay_with_the_versions_that_use_them() {
    let dir = TempDir::new("carried");
    let mut sample = Sample::new(17);
    sample.commit(dir.path(), "first_build");
    let last = sample.calendar.len() - 1;
    for id in 2..=4 {
        sample.i32("open").set(last, 0, 9_000 + id);
        let mut writer = Writer::begin(dir.path()).unwrap();
        sample.put(&mut writer);
        carry_open(&mut sample, &mut writer).unwrap();
        writer.commit(meta("daily_update")).unwrap();
        let whole = TempDir::new("carried-whole");
        sample.commit(whole.path(), "first_build");
        let of = |root: &Path, id: u64| read_version(root, id).unwrap().grid["open"].clone();
        assert_eq!(of(dir.path(), id as u64), of(whole.path(), 1));
        assert_reads(dir.path(), &sample);
        clean(&validate(dir.path()));
    }
    assert!(!dir.path().join("versions/1.json").exists());
}

#[test]
fn a_year_whose_file_is_not_what_was_written_is_not_carried_over() {
    let flipped = |path: &Path| {
        let mut bytes = fs::read(path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
    };
    let cut = |path: &Path| fs::write(path, &fs::read(path).unwrap()[..100]).unwrap();
    let gone = |path: &Path| fs::remove_file(path).unwrap();
    for damage in [&flipped as &dyn Fn(&Path), &cut, &gone] {
        let dir = fresh("carried-damaged");
        let path = dir.path().join(block(dir.path(), "open", 2024));
        let mut writer = Writer::begin(dir.path()).unwrap();
        let mut sample = Sample::new(29);
        sample.put(&mut writer);
        damage(&path);
        let refused = carry_open(&mut sample, &mut writer).unwrap_err();
        assert_eq!(refused.path(), Some(&*path), "{refused}");
    }
}

/// The base lacks one trading day of 2024. The others lack the one after it, none, or that one and the year's last.
#[test]
fn a_year_is_carried_over_only_with_the_base_s_days() {
    let dir = TempDir::new("carried-days");
    let whole = Sample::new(23);
    let (_, year) = year_ranges(&whole.calendar)[1].clone();
    let without = |gaps: &[usize]| {
        let rows: Vec<usize> = (0..whole.calendar.len()).filter(|row| !gaps.contains(row)).collect();
        whole.on(&rows)
    };
    let gap = year.start + 5;
    without(&[gap]).commit(dir.path(), "first_build");
    let carried = |sample: Sample| {
        let mut writer = Writer::begin(dir.path()).unwrap();
        writer.put_calendar(&sample.calendar).unwrap();
        writer.put_codes(&sample.codes).unwrap();
        writer.put_years::<i32>("open", &[None, None, None])
    };
    carried(without(&[gap])).unwrap();
    for gaps in [&[gap + 1][..], &[], &[gap, year.end - 1]] {
        assert!(matches!(carried(without(gaps)), Err(Error::Invalid(_))), "{gaps:?}");
    }
}

/// A day or a stock too many, in the whole field and in one year; and a year too few.
#[test]
fn a_field_of_other_days_or_codes_is_not_put() {
    let dir = TempDir::new("other-shape");
    let sample = Sample::new(23);
    let (days, codes) = (sample.calendar.len(), sample.codes.len());
    let mut writer = Writer::begin(dir.path()).unwrap();
    writer.put_calendar(&sample.calendar).unwrap();
    writer.put_codes(&sample.codes).unwrap();
    let ranges = year_ranges(&sample.calendar).into_iter();
    let years: Vec<Matrix<i32>> = ranges.map(|(_, days)| Matrix::filled(days.len(), codes, 1)).collect();
    let parts: Vec<_> = years.iter().map(Some).collect();
    writer.put_years("open", &parts).unwrap();
    let refused = |done| assert!(matches!(done, Err(Error::Invalid(_))), "{done:?}");
    refused(writer.put_years("open", &parts[..parts.len() - 1]));
    for (more_days, more_codes) in [(1, 0), (0, 1)] {
        refused(writer.put_field("open", &Matrix::filled(days + more_days, codes + more_codes, 1)));
        let other = Matrix::filled(years[0].rows() + more_days, codes + more_codes, 1);
        refused(writer.put_years("open", &[&[Some(&other)], &parts[1..]].concat()));
    }
}

#[test]
fn only_the_current_and_previous_versions_stay() {
    let dir = TempDir::new("keep2");
    let mut sample = Sample::new(5);
    let mut paths = Vec::new();
    for id in 1..=3u64 {
        sample.i32("open").set(0, 0, 9_000 + id as i32);
        assert_eq!(sample.commit(dir.path(), "daily_update"), id);
        paths.push(
            read_version(dir.path(), id).unwrap().grid["open"].blocks[0]
                .path
                .clone(),
        );
    }
    let manifest = read_manifest(dir.path()).unwrap().unwrap();
    assert_eq!((manifest.current, manifest.previous), (3, Some(2)));
    assert!(!dir.path().join("versions/1.json").exists());
    assert!(!dir.path().join(&paths[0]).exists());
    assert!(dir.path().join(&paths[1]).exists() && dir.path().join(&paths[2]).exists());
    assert!(Store::open_version(dir.path(), 1).is_err());
    clean(&validate(dir.path()));
}

#[test]
fn a_reader_keeps_its_version_until_it_lets_go() {
    let dir = TempDir::new("reader");
    let mut sample = Sample::new(9);
    sample.commit(dir.path(), "first_build");
    let reader = Store::open(dir.path()).unwrap();
    let held = read_version(dir.path(), 1).unwrap().grid["open"].blocks[0].path.clone();
    for id in 2..=3 {
        sample.i32("open").set(0, 0, 9_000 + id);
        sample.commit(dir.path(), "daily_update");
    }
    assert!(dir.path().join("versions/1.json").exists() && dir.path().join(&held).exists());
    assert_same(&reader, &Sample::new(9));
    let report = validate(dir.path());
    assert!(report.ok(), "{report}");
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.path == "versions/1.json" && p.level == Level::Warning)
    );
    drop(reader);
    let collected = gc(dir.path()).unwrap();
    assert_eq!(collected.versions, vec![1]);
    assert!(collected.files.contains(&held));
    clean(&validate(dir.path()));
}

/// The user's own files beside the data (docs/app-format.md 目录布局): saved strategies and stock pools, named as
/// Python's library and pool book name them, one of them like a data file, and lock files.
const USER_FILES: [(&str, &[u8]); 7] = [
    ("strategies/momentum/meta.json", b"{\"format\": 1}\n"),
    ("strategies/momentum/1.json", b"{\"top_n\": 5}\n"),
    ("strategies/momentum/.lock", b""),
    ("strategies/momentum/grid/close.2024.json", b"not data"),
    ("strategies/broken/meta.json", b"\xff not json"),
    ("pools/p-0001.json", b"{\"codes\": [\"600000.SH\"]}\n"),
    ("pools/.tmp-p-0002.json", b"half written"),
];

#[test]
fn cleanup_and_validate_leave_the_user_s_strategies_and_pools_alone() {
    let dir = TempDir::new("user-files");
    let mut sample = Sample::new(21);
    sample.commit(dir.path(), "first_build");
    for (path, bytes) in USER_FILES {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    for id in 2..=3 {
        sample.i32("open").set(0, 0, 9_000 + id);
        sample.commit(dir.path(), "daily_update"); // each commit cleans up too
    }
    let collected = gc(dir.path()).unwrap();
    assert!(
        collected
            .files
            .iter()
            .all(|f| !f.starts_with("strategies") && !f.starts_with("pools"))
    );
    let report = validate(dir.path());
    clean(&report);
    for (path, bytes) in USER_FILES {
        assert_eq!(fs::read(dir.path().join(path)).unwrap(), bytes, "{path}");
    }
}

#[test]
fn rollback_swaps_the_current_and_previous_versions() {
    let dir = TempDir::new("rollback");
    let first = Sample::new(13);
    first.commit(dir.path(), "first_build");
    assert_eq!(refused(act(dir.path(), Action::Use, 1, NOW)), Refusal::InUse);
    let mut second = first.clone();
    second.i32("high").set(10, 1, 123_456);
    second.commit(dir.path(), "daily_update");
    let swapped = act(dir.path(), Action::Use, 1, NOW).unwrap();
    assert_eq!((swapped.manifest.current, swapped.manifest.previous), (1, Some(2)));
    assert_reads(dir.path(), &first);
    clean(&validate(dir.path()));
    act(dir.path(), Action::Use, 2, NOW).unwrap();
    assert_reads(dir.path(), &second);
    // After a rollback, the next commit keeps the version rolled back to and drops the one rolled back from.
    act(dir.path(), Action::Use, 1, NOW).unwrap();
    let mut third = first.clone();
    third.i32("low").set(10, 1, 1);
    assert_eq!(third.commit(dir.path(), "daily_update"), 3);
    assert_eq!(read_manifest(dir.path()).unwrap().unwrap().previous, Some(1));
    assert!(!dir.path().join("versions/2.json").exists());
    clean(&validate(dir.path()));
}

#[test]
fn an_interrupted_commit_leaves_the_old_version_and_the_next_writer_cleans_up() {
    for stop in [Stop::AfterFiles, Stop::AfterVersion] {
        let dir = TempDir::new("interrupted");
        let first = Sample::new(17);
        first.commit(dir.path(), "first_build");
        let mut second = first.clone();
        second.i32("close").set(0, 0, 77_777);
        second.i32("open").set(0, 0, 77_777);
        let mut writer = Writer::begin(dir.path()).unwrap();
        second.put(&mut writer);
        assert!(writer.commit_until(meta("daily_update"), stop).is_err());
        fs::write(dir.path().join("tmp/123-0-0.tmp"), b"half a file").unwrap();
        assert_reads(dir.path(), &first);
        let report = validate(dir.path());
        assert!(report.ok(), "{report}");
        let leftover = match stop {
            Stop::AfterFiles => "no version references it",
            _ => "a version no longer kept",
        };
        assert!(report.problems.iter().any(|p| p.message.contains(leftover)), "{report}");
        assert!(report.problems.iter().any(|p| p.path.starts_with("tmp/")));
        assert_eq!(stop == Stop::AfterVersion, dir.path().join("versions/2.json").exists());
        drop(Writer::begin(dir.path()).unwrap());
        clean(&validate(dir.path()));
        assert_reads(dir.path(), &first);
        assert_eq!(second.commit(dir.path(), "daily_update"), 2);
        assert_reads(dir.path(), &second);
    }
}

/// Every file under root but the locks, by its path: Windows lets nobody read one that is held.
fn files_of(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let (mut files, mut folders) = (BTreeMap::new(), vec![root.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.extend((!path.ends_with("readers")).then_some(path));
            } else if !path.ends_with(WRITE_LOCK) {
                files.insert(path.strip_prefix(root).unwrap().to_path_buf(), fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// Two samples of the same days, the second with other prices.
fn two_samples(seed: u64) -> (Sample, Sample) {
    let first = Sample::new(seed);
    let mut second = first.clone();
    second.i32("close").set(0, 0, 77_777);
    second.i32("open").set(0, 0, 77_777);
    (first, second)
}

#[test]
fn a_write_told_to_stop_takes_back_the_files_it_made() {
    let dir = TempDir::new("told-to-stop");
    let (first, second) = two_samples(17);
    first.commit(dir.path(), "first_build");
    let before = files_of(dir.path());
    let files = Arc::new(AtomicU64::new(0));
    let asked = Arc::clone(&files);
    let mut writer = Writer::begin(dir.path()).unwrap();
    writer = writer.until(move || asked.fetch_add(1, Ordering::Relaxed) == 30);
    assert!(matches!(second.try_put(&mut writer), Err(Error::Stopped)));
    assert!(
        files_of(dir.path()).len() > before.len(),
        "no file was new before the stop"
    );
    drop(writer);
    assert_eq!(files_of(dir.path()), before);
}

/// A file of that name already there is not the writer's, even one cut short that it writes again: it may be of a
/// version whose records are lost.
#[test]
fn a_write_that_stops_leaves_the_files_that_were_there_before_it() {
    let (dir, other) = (TempDir::new("not-its-own"), TempDir::new("not-its-own-other"));
    let (first, second) = two_samples(17);
    first.commit(dir.path(), "first_build");
    second.commit(other.path(), "first_build");
    let mut writer = Writer::begin(dir.path()).unwrap();
    let before = files_of(dir.path());
    let mut theirs = files_of(other.path());
    theirs.retain(|path, _| path.starts_with("grid") && !before.contains_key(path));
    assert!(theirs.len() > 1);
    for (path, bytes) in &theirs {
        let cut = if path.starts_with("grid/close") { 1 } else { 0 };
        fs::write(dir.path().join(path), &bytes[cut..]).unwrap();
    }
    second.put(&mut writer);
    drop(writer);
    let mut expected = before;
    expected.extend(theirs);
    assert_eq!(files_of(dir.path()), expected);
}

#[test]
fn a_commit_whose_last_rename_is_refused_takes_everything_back() {
    let dir = TempDir::new("refused");
    let (first, second) = two_samples(17);
    first.commit(dir.path(), "first_build");
    let before = files_of(dir.path());
    let mut writer = Writer::begin(dir.path()).unwrap();
    second.put(&mut writer);
    REFUSED.set(Some(("manifest.json", false)));
    let refused = writer.commit(meta("daily_update"));
    REFUSED.set(None);
    assert!(matches!(refused, Err(Error::Io { .. })), "{refused:?}");
    assert_eq!(files_of(dir.path()), before);
}

/// As a network drive may do.
#[test]
fn a_commit_whose_last_rename_is_refused_though_it_was_done_is_a_commit() {
    let dir = TempDir::new("refused-done");
    let (first, second) = two_samples(17);
    first.commit(dir.path(), "first_build");
    let mut writer = Writer::begin(dir.path()).unwrap();
    second.put(&mut writer);
    REFUSED.set(Some(("manifest.json", true)));
    let committed = writer.commit(meta("daily_update"));
    REFUSED.set(None);
    assert_eq!(committed.unwrap(), 2);
    assert_reads(dir.path(), &second);
    clean(&validate(dir.path()));
}

#[test]
fn a_commit_that_may_have_been_done_leaves_its_files() {
    let dir = TempDir::new("refused-unknown");
    let (first, second) = two_samples(17);
    first.commit(dir.path(), "first_build");
    let mut writer = Writer::begin(dir.path()).unwrap();
    second.put(&mut writer);
    let (manifest, aside) = (dir.path().join("manifest.json"), dir.path().join("aside.json"));
    fs::rename(&manifest, &aside).unwrap();
    fs::create_dir_all(manifest.join("in the way")).unwrap(); // neither replaced nor read
    assert!(writer.commit(meta("daily_update")).is_err());
    fs::remove_dir_all(&manifest).unwrap();
    fs::rename(&aside, &manifest).unwrap();
    assert!(dir.path().join("versions/2.json").is_file());
    let doc = read_version(dir.path(), 2).unwrap();
    assert!(doc.all_files().iter().all(|file| dir.path().join(file.0).is_file()));
}

#[test]
fn one_writer_at_a_time() {
    let dir = TempDir::new("lock");
    Sample::new(19).commit(dir.path(), "first_build");
    let writer = Writer::begin(dir.path()).unwrap();
    assert!(matches!(Writer::begin(dir.path()), Err(Error::Locked { .. })));
    assert!(matches!(
        act(dir.path(), Action::Use, 1, NOW),
        Err(Error::Locked { .. })
    ));
    assert!(matches!(gc(dir.path()), Err(Error::Locked { .. })));
    Store::open(dir.path()).unwrap();
    drop(writer);
    drop(Writer::begin(dir.path()).unwrap());
}

#[test]
fn a_version_must_hold_every_file_and_field() {
    let dir = TempDir::new("complete");
    let sample = Sample::new(23);
    let mut writer = Writer::begin(dir.path()).unwrap();
    writer.put_calendar(&sample.calendar).unwrap();
    writer.put_codes(&sample.codes).unwrap();
    let Err(Error::Invalid(message)) = writer.commit(meta("first_build")) else {
        panic!("committed")
    };
    assert!(
        message.contains("meta/securities") && message.contains("close"),
        "{message}"
    );
    assert!(read_manifest(dir.path()).unwrap().is_none());
}

/// The day before the first one, and another digit in the last code: axes as good as those written.
#[test]
fn a_version_whose_days_or_codes_are_not_what_was_written_does_not_open() {
    let dir = fresh("axes-changed");
    let store = Store::open(dir.path()).unwrap();
    let (day, code) = (store.calendar()[0], store.codes().last().unwrap().clone());
    drop(store);
    let mut other = code.clone().into_bytes();
    other[5] ^= 1;
    for (axis, was, is) in [
        (
            "axis/calendar",
            day.to_le_bytes().to_vec(),
            (day - 1).to_le_bytes().to_vec(),
        ),
        ("axis/codes", code.into_bytes(), other),
    ] {
        let path = dir.path().join(role(dir.path(), axis));
        let written = fs::read(&path).unwrap();
        let mut bytes = written.clone();
        let at = bytes.windows(was.len()).position(|part| part == was).unwrap();
        bytes[at..at + was.len()].copy_from_slice(&is);
        fs::write(&path, bytes).unwrap();
        let refused = Store::open(dir.path()).unwrap_err();
        assert_eq!(refused.path(), Some(&*path), "{refused}");
        fs::write(&path, written).unwrap();
    }
}

// ------------------------------------------------------------ the validator against damage

/// A committed sample in a fresh folder.
fn fresh(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    Sample::new(29).commit(dir.path(), "first_build");
    dir
}

/// Change a file's bytes and give it the name, sha256 and size of its new content in the version file, so only the
/// checks below the hash can catch the damage.
fn rewrite(root: &Path, rel: &str, change: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = fs::read(root.join(rel)).unwrap();
    change(&mut bytes);
    let sha = sha256_hex(&bytes);
    let old_sha = rel.rsplit('.').nth(1).unwrap().rsplit('/').next().unwrap().to_string();
    let new_rel = rel.replace(&old_sha, &sha);
    fs::remove_file(root.join(rel)).unwrap();
    fs::write(root.join(&new_rel), &bytes).unwrap();
    edit_version(root, |doc| {
        let mut updated: Value = serde_json::from_str(&doc.to_string().replace(&old_sha, &sha)).unwrap();
        fix_bytes(&mut updated, &new_rel, bytes.len());
        *doc = updated;
    });
}

fn fix_bytes(value: &mut Value, path: &str, bytes: usize) {
    match value {
        Value::Object(map) => {
            if map.get("path").and_then(Value::as_str) == Some(path) {
                map.insert("bytes".into(), bytes.into());
            }
            map.values_mut().for_each(|v| fix_bytes(v, path, bytes));
        }
        Value::Array(items) => items.iter_mut().for_each(|v| fix_bytes(v, path, bytes)),
        _ => {}
    }
}

fn edit_version(root: &Path, change: impl FnOnce(&mut Value)) {
    let path = root.join("versions/1.json");
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut doc);
    fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
}

fn block(root: &Path, name: &str, year: i32) -> String {
    let doc = read_version(root, 1).unwrap();
    doc.grid[name]
        .blocks
        .iter()
        .find(|b| b.year == year)
        .unwrap()
        .path
        .clone()
}

fn role(root: &Path, role: &str) -> String {
    read_version(root, 1).unwrap().files[role].path.clone()
}

#[test]
fn the_validator_finds_a_changed_byte_a_cut_file_and_a_missing_one() {
    let dir = fresh("damage");
    let rel = block(dir.path(), "close", 2024);
    let mut bytes = fs::read(dir.path().join(&rel)).unwrap();
    bytes[200] ^= 1;
    fs::write(dir.path().join(&rel), &bytes).unwrap();
    has_error(&validate(dir.path()), "sha256");
    // Without hashing, a changed byte of data is invisible to the format; a cut file is not.
    assert!(
        validate_with(
            dir.path(),
            Options {
                hashes: false,
                values: true
            }
        )
        .ok()
    );
    bytes.truncate(bytes.len() - 4);
    fs::write(dir.path().join(&rel), &bytes).unwrap();
    has_error(&validate(dir.path()), "bytes, the version says");
    fs::remove_file(dir.path().join(&rel)).unwrap();
    has_error(&validate(dir.path()), "cannot be read");
    fs::remove_file(dir.path().join("versions/1.json")).unwrap();
    has_error(&validate(dir.path()), "versions/1.json");
    fs::remove_file(dir.path().join("manifest.json")).unwrap();
    has_error(&validate(dir.path()), "nothing committed");
}

/// A change to a file's bytes.
type Damage = fn(&mut Vec<u8>);

#[test]
fn the_validator_finds_bad_headers() {
    let cases: [(&str, Damage); 4] = [
        ("magic", |b| b[0] = b'X'),
        ("does not match the version's entry", |b| b[11] = 4),
        ("format version", |b| b[8] = 2),
        ("reserved", |b| b[50] = 1),
    ];
    for (words, damage) in cases {
        let dir = fresh("header");
        let rel = block(dir.path(), "open", 2024);
        rewrite(dir.path(), &rel, damage);
        has_error(&validate(dir.path()), words);
    }
}

#[test]
fn the_validator_finds_values_out_of_range_and_fields_that_disagree() {
    let cases: [(&str, &str, Damage); 6] = [
        ("status", "outside the field's range", |b| b[64] = 7),
        ("st", "outside the field's range", |b| b[64] = 2),
        ("open", "outside the field's range", |b| {
            b[64..68].copy_from_slice(&(-5i32).to_le_bytes())
        }),
        ("close", "status says traded", |b| {
            b[64..68].copy_from_slice(&NA_I32.to_le_bytes())
        }),
        ("limit_up", "limit prices where limit_state", |b| {
            b[64..68].copy_from_slice(&NA_I32.to_le_bytes())
        }),
        ("volume", "some bar field is there without the others", |b| {
            b[64..72].copy_from_slice(&NA_I64.to_le_bytes())
        }),
    ];
    for (field, words, damage) in cases {
        let dir = fresh("values");
        let rel = block(dir.path(), field, 2024);
        rewrite(dir.path(), &rel, damage);
        has_error(&validate(dir.path()), words);
    }
}

#[test]
fn the_validator_finds_a_preclose_source_that_does_not_fit_its_preclose() {
    let calendar = Sample::new(29).calendar;
    let rows = calendar
        .iter()
        .filter(|&&d| (days_from_civil(2024, 1, 1)..days_from_civil(2025, 1, 1)).contains(&d))
        .count();
    let cell = |col: usize| 64 + col * rows; // the first day of 2024 in a column of an i8 block
    let words = "preclose_source does not fit";
    // No code where 600000.SH has a preclose.
    let dir = fresh("source-missing");
    rewrite(dir.path(), &block(dir.path(), "preclose_source", 2024), |b| {
        b[cell(0)] = 0xff
    });
    has_error(&validate(dir.path()), words);
    // A source value where 688001.SH, not listed until June, has no bar.
    let dir = fresh("source-without-preclose");
    rewrite(dir.path(), &block(dir.path(), "preclose_source", 2024), |b| {
        b[cell(3)] = 0
    });
    has_error(&validate(dir.path()), words);
    // A derived preclose not in whole fen.
    let dir = fresh("source-odd");
    rewrite(dir.path(), &block(dir.path(), "preclose_source", 2024), |b| {
        b[cell(0)] = 1
    });
    rewrite(dir.path(), &block(dir.path(), "preclose", 2024), |b| {
        b[64..68].copy_from_slice(&10_005i32.to_le_bytes())
    });
    has_error(&validate(dir.path()), words);
    // The same preclose as a source value is fine: BaoStock's preclose may be in 厘.
    let dir = fresh("source-li");
    rewrite(dir.path(), &block(dir.path(), "preclose", 2024), |b| {
        b[64..68].copy_from_slice(&10_005i32.to_le_bytes())
    });
    assert!(validate(dir.path()).problems.iter().all(|p| p.level != Level::Error));
}

#[test]
fn the_validator_finds_broken_axes_tables_and_version_files() {
    use crate::version::MANIFEST_FORMAT;
    let directory = |columns: usize| 64 + 32 * columns;
    // The calendar out of order.
    let dir = fresh("calendar");
    rewrite(dir.path(), &role(dir.path(), "axis/calendar"), |b| {
        let at = directory(1);
        let (x, y) = (b[at..at + 4].to_vec(), b[at + 4..at + 8].to_vec());
        b[at..at + 4].copy_from_slice(&y);
        b[at + 4..at + 8].copy_from_slice(&x);
    });
    has_error(&validate(dir.path()), "not strictly ascending");
    // A code twice on the axis.
    let dir = fresh("codes");
    rewrite(dir.path(), &role(dir.path(), "axis/codes"), |b| {
        let at = directory(1);
        let first: Code = b[at..at + 16].try_into().unwrap();
        b[at + 16..at + 32].copy_from_slice(&first);
    });
    has_error(&validate(dir.path()), "twice on the axis");
    // Factor events out of order: the first event moved to column 3.
    let dir = fresh("factors");
    rewrite(dir.path(), &role(dir.path(), "meta/factors"), |b| {
        let at = directory(3);
        b[at..at + 4].copy_from_slice(&3u32.to_le_bytes());
    });
    has_error(&validate(dir.path()), "strictly ascending (col, ex_date)");
    // An index bar on a Saturday.
    let dir = fresh("index");
    let days = Sample::new(29).calendar.len();
    rewrite(dir.path(), &role(dir.path(), "meta/index_bars"), |b| {
        let dates = directory(8) + 16 * days;
        b[dates..dates + 4].copy_from_slice(&days_from_civil(2023, 12, 16).to_le_bytes());
    });
    has_error(&validate(dir.path()), "not trading days");
    // A malformed data_issues line.
    let dir = fresh("issues");
    rewrite(dir.path(), &role(dir.path(), "issues"), |b| {
        b.extend_from_slice(b"{\"table\": 1}\n")
    });
    has_error(&validate(dir.path()), "not data_issues rows");
    // Data for a code the version does not hold.
    let dir = fresh("absent");
    rewrite(dir.path(), &role(dir.path(), "meta/securities"), |b| {
        let mut doc: Value = serde_json::from_slice(b).unwrap();
        doc["securities"][0] = Value::Null;
        *b = serde_json::to_vec(&doc).unwrap();
    });
    has_error(&validate(dir.path()), "codes the version does not hold");
    // A grid missing, blocks that do not cover their years, a manifest naming a lost version.
    let dir = fresh("version");
    edit_version(dir.path(), |doc| {
        doc["grid"].as_object_mut().unwrap().remove("turn");
    });
    has_error(&validate(dir.path()), "has no grid turn");
    let dir = fresh("blocks");
    edit_version(dir.path(), |doc| doc["grid"]["open"]["blocks"][1]["rows"] = 3.into());
    has_error(&validate(dir.path()), "are not the calendar's years");
    let dir = fresh("manifest");
    fs::write(
        dir.path().join("manifest.json"),
        format!(r#"{{"format": {MANIFEST_FORMAT}, "current": 7, "previous": null, "marks": {{}}, "ruled_out": [], "last_id": 7}}"#),
    )
    .unwrap();
    has_error(&validate(dir.path()), "versions/7.json");
    // A mark naming a lost version.
    let dir = fresh("mark");
    act(dir.path(), Action::MarkReliable, 1, NOW).unwrap();
    let mut manifest: Value = serde_json::from_slice(&fs::read(dir.path().join("manifest.json")).unwrap()).unwrap();
    manifest["marks"]["reliable"]["version"] = 9.into();
    manifest["last_id"] = 9.into();
    fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    has_error(&validate(dir.path()), "versions/9.json");
    // A clean directory: every file of the version was checked, every field present.
    let dir = fresh("count");
    let report = validate(dir.path());
    clean(&report);
    let doc = read_version(dir.path(), 1).unwrap();
    assert_eq!(
        report.files as usize,
        doc.files.len() + doc.grid.values().map(|g| g.blocks.len()).sum::<usize>()
    );
    assert_eq!(doc.grid.len(), FIELDS.len());
}

/// What an exporter of an older format left behind is refused by its format number, with the reason, not by the
/// first field the older format lacks; and the validator does not then report every file of it as left over.
#[test]
fn a_version_of_another_format_is_refused_by_its_number() {
    use crate::version::{MANIFEST_FORMAT, VERSION_FORMAT};
    let older = VERSION_FORMAT - 1;
    let named = |report: &Report, what: &str, found: u32, reads: u32| {
        has_error(
            report,
            &format!("{what} of format {found}, this reader reads format {reads}"),
        );
        assert!(
            !report.problems.iter().any(|p| p.message.contains("missing field")),
            "{report}"
        );
    };
    // meta/securities as format 1 wrote it: no list_days_bound.
    let dir = fresh("old-securities");
    rewrite(dir.path(), &role(dir.path(), fields::SECURITIES), |b| {
        let mut doc: Value = serde_json::from_slice(b).unwrap();
        doc["format"] = older.into();
        for entry in doc["securities"].as_array_mut().unwrap() {
            entry.as_object_mut().unwrap().remove("list_days_bound");
        }
        *b = serde_json::to_vec(&doc).unwrap();
    });
    named(&validate(dir.path()), "securities file", older, VERSION_FORMAT);
    let store = Store::open(dir.path()).unwrap();
    let message = store.securities().unwrap_err().to_string();
    assert!(message.contains("written before the format changed"), "{message}");
    // A whole version of the older format: one error, not a warning for each of its files.
    let dir = fresh("old-version");
    edit_version(dir.path(), |doc| doc["format"] = older.into());
    let report = validate(dir.path());
    named(&report, "version file", older, VERSION_FORMAT);
    assert_eq!(report.problems.len(), 1, "{report}");
    assert!(Store::open(dir.path()).is_err());
    // A writer does not build on it, and its cleanup deletes nothing it cannot account for.
    let held = crate::clean::files_under(&dir.path().join("grid")).unwrap().len();
    let refused = match Writer::begin(dir.path()) {
        Ok(_) => panic!("a writer began on a version of an older format"),
        Err(e) => e.to_string(),
    };
    assert!(refused.contains("version file of format"), "{refused}");
    assert_eq!(crate::clean::files_under(&dir.path().join("grid")).unwrap().len(), held);
    // A newer one, and a manifest of another format.
    let dir = fresh("new-version");
    edit_version(dir.path(), |doc| doc["format"] = (VERSION_FORMAT + 1).into());
    has_error(&validate(dir.path()), "written by a newer WeQuant");
    let dir = fresh("manifest-format");
    let manifest = format!(
        r#"{{"format": {}, "current": 1, "previous": null}}"#,
        MANIFEST_FORMAT + 1
    );
    fs::write(dir.path().join("manifest.json"), manifest).unwrap();
    named(&validate(dir.path()), "manifest", MANIFEST_FORMAT + 1, MANIFEST_FORMAT);
}

/// 2026-12-12T00:00:00Z, the time the other tests' commits carry.
const NOW: i64 = 1_797_033_600;
const DAY: i64 = 86_400;

/// Daily updates under an injected clock, as the built-in update is to run them: on day d a version is committed at
/// 09:00 (its created_at), fully checked and the roles moved on a minute later; the App is opened again at 21:00.
/// Each update adds the market's next trading day. After every step at most four versions are on disk and the
/// directory validates.
struct Sim {
    dir: TempDir,
    /// The whole synthetic market, of which day d's version holds the first (all but SIM_DAYS) + d trading days.
    market: Sample,
    /// The data_issues lines recorded so far.
    issues: Vec<String>,
    day: i64,
    reason: &'static str,
}

/// The most days a simulation runs.
const SIM_DAYS: usize = 80;

/// 2026-11-02T00:00:00Z, the first simulated day.
const DAY0: i64 = 1_793_577_600;

impl Sim {
    fn new(name: &str) -> Sim {
        let market = Sample::new(31);
        Sim {
            dir: TempDir::new(name),
            issues: market.issues.clone(),
            market,
            day: 0,
            reason: "daily_update",
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn at(&self, day: i64, hour: i64) -> i64 {
        DAY0 + day * DAY + hour * 3600
    }

    /// How many trading days day d's version holds.
    fn rows(&self, day: i64) -> usize {
        assert!((day as usize) < SIM_DAYS, "a simulation runs at most {SIM_DAYS} days");
        self.market.calendar.len() - SIM_DAYS + day as usize
    }

    /// The last trading day the next update's version will hold.
    fn next_last_day(&self) -> String {
        iso(self.market.calendar[self.rows(self.day) - 1])
    }

    /// The last trading day version id holds.
    fn last_day(&self, id: u64) -> String {
        read_version(self.root(), id).unwrap().calendar.last.unwrap()
    }

    /// The commit of one day's update, its version not checked yet.
    fn commit(&mut self, issues: &[String]) -> u64 {
        let day = self.day;
        self.issues.extend(issues.iter().cloned());
        let mut sample = self.market.first(self.rows(day));
        sample.issues = self.issues.clone();
        let mut writer = Writer::begin(self.root()).unwrap();
        sample.put(&mut writer);
        let reason = if day == 0 && self.reason == "daily_update" {
            "first_build"
        } else {
            self.reason
        };
        let made = writer
            .commit(VersionMeta {
                created_at: Some(crate::date::timestamp(self.at(day, 9))),
                ..VersionMeta::new(reason)
            })
            .unwrap();
        self.day += 1;
        made
    }

    /// One day's update, recording issues (lines) besides those of earlier days; the version it made.
    fn update(&mut self, issues: &[String]) -> u64 {
        let day = self.day;
        let made = self.commit(issues);
        self.settled();
        crate::check::record_check(self.root(), made, Options::default()).unwrap();
        crate::roles::advance(self.root(), self.at(day, 9) + 60).unwrap();
        self.settled();
        crate::roles::advance(self.root(), self.at(day, 21)).unwrap();
        self.settled();
        made
    }

    fn settled(&self) {
        let on_disk = on_disk(self.root());
        assert!(on_disk.len() <= 4, "day {}: {on_disk:?}", self.day);
        let report = validate_with(
            self.root(),
            Options {
                hashes: false,
                values: false,
            },
        );
        clean(&report);
    }

    fn manifest(&self) -> crate::version::Manifest {
        read_manifest(self.root()).unwrap().unwrap()
    }

    /// The reliable version's age in days at time t.
    fn reliable_age(&self, t: i64) -> Option<f64> {
        let id = self.manifest().reliable()?;
        let born = crate::date::parse_timestamp(&read_version(self.root(), id).unwrap().created_at).unwrap();
        Some((t - born) as f64 / DAY as f64)
    }

    /// The reliable version's ages at the two times of the day just run (after the morning move, in the evening).
    fn ages_today(&self) -> Vec<f64> {
        let day = self.day - 1;
        [self.at(day, 9) + 60, self.at(day, 21)]
            .into_iter()
            .filter_map(|t| self.reliable_age(t))
            .collect()
    }

    fn days(&mut self, n: i64) {
        for _ in 0..n {
            self.update(&[]);
        }
    }
}

fn on_disk(root: &Path) -> Vec<u64> {
    crate::clean::version_ids(root).unwrap()
}

/// An error-level issue on a day of the sample's calendar.
fn error_issue(date: &str) -> String {
    issue_line("bars", "600000.SH", date, "price_mismatch")
}

#[test]
fn with_daily_updates_the_reliable_version_is_7_to_14_days_old() {
    let mut sim = Sim::new("daily");
    let first = sim.update(&[]);
    assert_eq!(
        sim.manifest().candidate(),
        Some(first),
        "the first version is the first candidate"
    );
    let mut first_promotion = None;
    for day in 1..70 {
        sim.update(&[]);
        let ages = sim.ages_today();
        if !ages.is_empty() {
            first_promotion.get_or_insert(day);
            for age in ages {
                assert!(
                    (7.0..=14.0).contains(&age),
                    "day {day}: the reliable version is {age} days old"
                );
            }
        }
        let m = sim.manifest();
        assert!(m.candidate().is_some(), "day {day}: there is always a candidate");
    }
    assert_eq!(first_promotion, Some(7));
}

/// The candidate of day 7 damaged on day 8, an old version then: the next update drops it, and all goes on.
#[test]
fn a_damaged_candidate_loses_its_place_at_the_next_commit_and_the_rules_choose_again() {
    let issues = |root: &Path| root.join(&read_version(root, 8).unwrap().files["issues"].path);
    let record = |root: &Path| root.join("versions/8.json");
    type Damage<'a> = &'a dyn Fn(&Path);
    let damages: [(&str, Damage); 5] = [
        ("record cut", &|root| fs::write(record(root), b"{").unwrap()),
        ("record gone", &|root| fs::remove_file(record(root)).unwrap()),
        ("no time", &|root| {
            let text = fs::read_to_string(record(root)).unwrap();
            let made = read_version(root, 8).unwrap().created_at;
            fs::write(record(root), text.replace(&made, "yesterday")).unwrap();
        }),
        ("issues gone", &|root| fs::remove_file(issues(root)).unwrap()),
        ("issues changed", &|root| {
            let lines = fs::read_to_string(issues(root)).unwrap();
            assert!(lines.contains("2024-01-03"));
            fs::write(issues(root), lines.replace("2024-01-03", "2024-01-04")).unwrap();
        }),
    ];
    for (name, damage) in damages {
        let mut sim = Sim::new("damaged-candidate");
        // An issue of its own on day 7 and on day 8: versions of the same issues share the file.
        sim.days(7);
        for date in ["2024-01-04", "2024-01-05"] {
            sim.update(&[issue_line("bars", "600000.SH", date, "off_scale")]);
        }
        assert_eq!(sim.manifest().candidate(), Some(8));
        damage(sim.root());

        let made = sim.commit(&[]);

        let m = sim.manifest();
        assert_eq!((m.candidate(), m.ruled_out(8)), (None, None), "{name}");
        assert!(!on_disk(sim.root()).contains(&8), "{name}");
        sim.settled();
        let next = sim.update(&[]);
        assert_eq!((next, sim.manifest().candidate()), (made + 1, Some(next)), "{name}");
        sim.days(7);
        assert_eq!(sim.manifest().reliable(), Some(next), "{name}");
    }
}

#[test]
fn a_move_of_the_roles_says_which_candidate_was_damaged() {
    let mut sim = Sim::new("damaged-told");
    candidate_of_day_7(&mut sim);
    sim.update(&[]);
    fs::write(sim.root().join("versions/8.json"), b"{").unwrap();
    let changed = crate::roles::advance(sim.root(), sim.at(8, 22)).unwrap();
    assert_eq!((changed.advanced.damaged, changed.advanced.chosen), (Some(8), Some(9)));
    assert_eq!(changed.manifest.candidate(), Some(9));
    let sound = crate::roles::advance(sim.root(), sim.at(8, 23)).unwrap();
    assert_eq!(sound.advanced.damaged, None);
}

/// Keeps a file from being read while it lives, as rights taken away do or, on Windows, another program that has it
/// open.
struct NotNow {
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(windows)]
    _file: fs::File,
}

impl NotNow {
    #[cfg(unix)]
    fn hold(path: PathBuf) -> NotNow {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        NotNow { path }
    }

    #[cfg(windows)]
    fn hold(path: PathBuf) -> NotNow {
        use std::os::windows::fs::OpenOptionsExt;
        let _file = fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
        NotNow { _file }
    }
}

#[cfg(unix)]
impl Drop for NotNow {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

/// The version is sound: a virus scanner that has a file open for a moment must not cost it its place.
#[test]
fn a_candidate_that_only_does_not_read_now_keeps_its_place_and_its_files() {
    for file in ["record", "issues"] {
        let mut sim = Sim::new("candidate-not-now");
        candidate_of_day_7(&mut sim);
        sim.update(&[]);
        let doc = read_version(sim.root(), 8).unwrap();
        let path = match file {
            "record" => "versions/8.json",
            _ => &doc.files["issues"].path,
        };
        let marks = sim.manifest().marks;
        let held = NotNow::hold(sim.root().join(path));
        for _ in 9..12 {
            sim.commit(&[]);
            assert_eq!(sim.manifest().marks, marks, "{file}");
        }
        drop(held);
        assert_eq!(read_version(sim.root(), 8).unwrap(), doc, "{file}");
        for (rel, ..) in doc.all_files() {
            assert!(sim.root().join(rel).exists(), "{file}: {rel}");
        }
        sim.days(3); // days 12 to 14: the candidate is 7 days old
        assert_eq!(sim.manifest().reliable(), Some(8), "{file}");
    }
}

/// Windows refuses to replace such a file; elsewhere a new one would read.
#[test]
fn a_data_file_that_does_not_read_now_is_not_written_again() {
    let mut sim = Sim::new("data-file-not-now");
    sim.commit(&[]);
    let root = sim.root().to_path_buf();
    let issues = |id| read_version(&root, id).unwrap().files["issues"].path.clone();
    let path = root.join(issues(1));
    let held = NotNow::hold(path.clone());
    sim.commit(&[]);
    assert_eq!(issues(2), issues(1));
    assert!(fs::read(&path).is_err());
    drop(held);
}

/// Written by a newer WeQuant, which reads it: not damaged.
#[test]
fn a_candidate_of_another_format_keeps_its_place() {
    let mut sim = Sim::new("candidate-newer");
    candidate_of_day_7(&mut sim);
    sim.update(&[]);
    let record = sim.root().join("versions/8.json");
    let mut newer: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    newer["format"] = Value::from(crate::version::VERSION_FORMAT + 1);
    fs::write(&record, newer.to_string()).unwrap();
    let marks = sim.manifest().marks;
    sim.commit(&[]);
    sim.commit(&[]);
    assert_eq!(sim.manifest().marks, marks);
    assert_eq!(fs::read_to_string(&record).unwrap(), newer.to_string());
}

/// Until then nothing is cleaned up, as nothing tells which files it needs.
#[test]
fn a_reliable_version_that_does_not_read_goes_when_the_candidate_takes_its_place() {
    let mut sim = Sim::new("damaged-reliable");
    candidate_of_day_7(&mut sim);
    fs::write(sim.root().join("versions/1.json"), b"{").unwrap();
    for day in 8..14 {
        let made = sim.commit(&[]);
        assert_eq!(
            on_disk(sim.root()),
            [vec![1], (7..=made).collect()].concat(),
            "day {day}"
        );
    }
    sim.update(&[]); // day 14: the candidate is 7 days old
    assert_eq!(sim.manifest().reliable(), Some(8));
    assert!(on_disk(sim.root()).len() <= 4);
}

#[test]
fn a_candidate_with_an_error_issue_on_its_third_day_is_ruled_out_and_replaced() {
    let mut sim = Sim::new("void");
    sim.days(10); // days 0-9: v1 reliable since day 7, v8 (day 7) the candidate
    let m = sim.manifest();
    assert_eq!((m.reliable(), m.candidate()), (Some(1), Some(8)));
    // Day 10, the candidate's third day: the update records an error-level issue on one of its days.
    let v11 = sim.update(&[error_issue("2024-06-03")]);
    let m = sim.manifest();
    assert_eq!(m.candidate(), None);
    assert!(!on_disk(sim.root()).contains(&8), "the ruled-out candidate goes");
    let voided = m.ruled_out.iter().find(|r| r.version == 8).expect("why 8 went");
    assert_eq!(voided.why, crate::version::Why::ErrorIssue);
    assert!(
        voided.detail.contains("version 11") && voided.detail.contains("price_mismatch"),
        "{voided:?}"
    );
    // The version that recorded the issue is no candidate itself: it is new there.
    let verdict = crate::roles::candidacy(sim.root(), &m, v11).unwrap();
    let failed: Vec<_> = verdict.reasons.iter().filter(|r| !r.passed).map(|r| r.rule).collect();
    assert_eq!(failed, [crate::roles::Rule::NoNewErrorIssue]);
    // Day 11: the issue is no longer new, and the new current version is the new candidate.
    let v12 = sim.update(&[]);
    assert_eq!(sim.manifest().candidate(), Some(v12));
    // It is promoted on day 18. Until then v1 (day 0) stays reliable: 7 days to its promotion, 3 to the void, 1 to
    // the next candidate and 7 more, so it reaches 17.5 days (day 17, 21:00) rather than 14.
    let mut oldest: f64 = 0.0;
    for day in 12..30 {
        sim.update(&[]);
        let ages = sim.ages_today();
        oldest = ages.iter().copied().fold(oldest, f64::max);
        if day >= 18 {
            assert!(ages.iter().all(|a| (7.0..=14.0).contains(a)), "day {day}: {ages:?}");
        }
        if day == 18 {
            assert_eq!(sim.manifest().reliable(), Some(v12));
        }
    }
    assert_eq!(oldest, 17.5);
}

/// Days 0-7: v1 the first candidate and, on day 7, the reliable version; v8, day 7's version, the candidate. Its id.
fn candidate_of_day_7(sim: &mut Sim) -> u64 {
    sim.days(7);
    let t = sim.update(&[]);
    let m = sim.manifest();
    assert_eq!((t, m.reliable(), m.candidate()), (8, Some(1), Some(8)));
    t
}

/// The user's case: day t's version becomes the candidate, and day t+1's update records an issue of kind (error-level)
/// on the candidate's last trading day. The candidate is ruled out for it, goes as soon as no role keeps it, and the
/// rules choose again.
fn next_day_issue_on_the_candidates_last_day(name: &str, kind: &str) {
    use crate::roles::{Rule, candidacy};
    use crate::version::Why;
    let mut sim = Sim::new(name);
    let t = candidate_of_day_7(&mut sim);
    let last = sim.last_day(t);
    let next = sim.update(&[issue_line("bars", "600000.SH", &last, kind)]); // day t+1
    assert!(sim.last_day(next) > last, "day t+1's version holds a day more");
    let m = sim.manifest();
    assert_eq!(m.candidate(), None, "the candidate is ruled out");
    let voided = m.ruled_out(t).expect("why the candidate went");
    assert_eq!(voided.why, Why::ErrorIssue);
    assert_eq!(
        voided.detail,
        format!("version {next} recorded error-level data issues on its days: {kind} 600000.SH {last}")
    );
    // Chosen again at once: day t+1's version is weighed and fails only for the error issue new in it.
    let verdict = candidacy(sim.root(), &m, next).unwrap();
    let failed: Vec<_> = verdict.reasons.iter().filter(|r| !r.passed).map(|r| r.rule).collect();
    assert_eq!(failed, [Rule::NoNewErrorIssue]);
    // Day t's version is still the previous one, so it stays until the next update leaves it without a role.
    assert_eq!(m.previous, Some(t));
    let after = sim.update(&[]); // day t+2
    let m = sim.manifest();
    assert!(!on_disk(sim.root()).contains(&t), "the ruled-out candidate goes");
    assert_eq!(m.candidate(), Some(after), "the next clean update is the new candidate");
    assert_eq!(
        m.ruled_out(t).map(|r| r.why),
        Some(Why::ErrorIssue),
        "the manifest still says why"
    );
    assert_eq!(m.reliable(), Some(1));
}

#[test]
fn an_error_issue_found_the_next_day_on_the_candidates_last_day_rules_it_out() {
    next_day_issue_on_the_candidates_last_day("next-day", "price_mismatch");
}

#[test]
fn a_preclose_odd_found_the_next_day_on_the_candidates_last_day_rules_it_out() {
    next_day_issue_on_the_candidates_last_day("next-day-odd", "preclose_odd");
}

/// Day t+1's issue of kind on the candidate's last day: the candidate stays, kind not being error-level.
fn next_day_issue_on_the_candidates_last_day_leaves_it(name: &str, kind: &str) {
    let mut sim = Sim::new(name);
    let t = candidate_of_day_7(&mut sim);
    let last = sim.last_day(t);
    sim.update(&[issue_line("bars", "600000.SH", &last, kind)]); // day t+1
    let m = sim.manifest();
    assert_eq!((m.candidate(), m.ruled_out(t)), (Some(t), None));
}

/// close_preclose_off is suspicious, as wequant has it: one stock's cell, marked, not ruling the candidate out.
#[test]
fn a_close_preclose_off_found_the_next_day_on_the_candidates_last_day_leaves_it() {
    next_day_issue_on_the_candidates_last_day_leaves_it("next-day-cpo", "close_preclose_off");
}

/// A kind only the App records counts at its own level (price_differs: suspicious), not as a kind of unknown level.
#[test]
fn an_app_kind_found_the_next_day_on_the_candidates_last_day_counts_at_its_level() {
    next_day_issue_on_the_candidates_last_day_leaves_it("next-day-app", "price_differs");
}

/// The boundary: day t+1's error issue is on a day after the candidate's last trading day, in new data only.
#[test]
fn an_error_issue_found_the_next_day_only_on_new_days_leaves_the_candidate() {
    let mut sim = Sim::new("new-days");
    let t = candidate_of_day_7(&mut sim);
    let new_day = sim.next_last_day();
    assert!(new_day > sim.last_day(t));
    sim.update(&[error_issue(&new_day)]); // day t+1
    let m = sim.manifest();
    assert_eq!((m.candidate(), m.ruled_out(t)), (Some(t), None));
    sim.days(6); // to day 14, when the candidate is 7 days old
    assert_eq!(sim.manifest().reliable(), Some(t));
}

/// "Not later than the last trading day", not "within the candidate's days": a day before its first counts too.
#[test]
fn an_error_issue_before_the_candidates_first_day_rules_it_out_too() {
    let mut sim = Sim::new("early-issue");
    let t = candidate_of_day_7(&mut sim);
    let first = read_version(sim.root(), t).unwrap().calendar.first.unwrap();
    assert!("2023-12-01" < first.as_str());
    sim.update(&[error_issue("2023-12-01")]);
    let m = sim.manifest();
    assert_eq!(m.candidate(), None);
    assert_eq!(m.ruled_out(t).map(|r| r.why), Some(crate::version::Why::ErrorIssue));
}

/// The reliable version marked bad: from then until the next promotion there is no reliable version, the manifest
/// has no reliable mark and nothing stands in for one; the same after the user's own mark is marked bad.
#[test]
fn after_the_reliable_version_is_marked_bad_there_is_none_until_the_candidate_is_promoted() {
    use crate::version::RELIABLE;
    let none_reliable = |sim: &Sim, when: &str| {
        let m = sim.manifest();
        assert_eq!(m.reliable(), None, "{when}");
        assert!(!m.marks.contains_key(RELIABLE), "{when}");
        let text = fs::read_to_string(sim.root().join("manifest.json")).unwrap();
        assert!(!text.contains("\"reliable\""), "{when}: {text}");
    };
    let mut sim = Sim::new("no-reliable");
    sim.days(11); // v1 reliable (auto) since day 7, v8 (day 7) the candidate, v11 current
    let bad = act(sim.root(), Action::MarkBad, 1, sim.at(10, 22)).unwrap();
    assert_eq!((bad.advanced.promoted, bad.manifest.candidate()), (None, Some(8)));
    assert!(!on_disk(sim.root()).contains(&1));
    none_reliable(&sim, "day 10, marked bad");
    for day in 11..14 {
        sim.update(&[]);
        none_reliable(&sim, &format!("day {day}"));
    }
    sim.update(&[]); // day 14: v8 is 7 days old
    assert_eq!(sim.manifest().reliable(), Some(8));
    assert_eq!(sim.manifest().candidate(), Some(15));
    sim.days(2); // to day 16
    // The user's mark holds promotion back; marked bad, it goes and automatic promotion resumes.
    act(sim.root(), Action::MarkReliable, 16, sim.at(16, 22)).unwrap();
    let bad = act(sim.root(), Action::MarkBad, 16, sim.at(16, 23)).unwrap();
    assert_eq!((bad.manifest.previous, bad.manifest.candidate()), (Some(16), Some(15)));
    none_reliable(&sim, "day 16, the user's mark marked bad");
    for day in 17..21 {
        sim.update(&[]);
        none_reliable(&sim, &format!("day {day}"));
    }
    sim.update(&[]); // day 21: v15 (day 14) is 7 days old
    assert_eq!(sim.manifest().reliable(), Some(15));
}

#[test]
fn the_users_reliable_mark_holds_promotion_back_until_cleared() {
    let mut sim = Sim::new("manual");
    sim.days(11); // v1 reliable (auto), v8 candidate, v11 current
    let marked = act(sim.root(), Action::MarkReliable, 11, sim.at(10, 22)).unwrap();
    assert_eq!(
        (marked.manifest.reliable(), marked.manifest.candidate()),
        (Some(11), Some(8))
    );
    assert!(
        !on_disk(sim.root()).contains(&1),
        "the automatic reliable version lost its role and went"
    );
    for day in 11..21 {
        sim.update(&[]);
        let m = sim.manifest();
        assert_eq!(
            (m.reliable(), m.candidate()),
            (Some(11), Some(8)),
            "day {day}: no promotion while marked"
        );
        // Current, previous, candidate and reliable: four from day 12, when v11 is neither current nor previous.
        assert_eq!(on_disk(sim.root()).len(), if day >= 12 { 4 } else { 3 }, "day {day}");
    }
    // Cleared: v8, 13 days old, is promoted at once, v11 goes, and the current version is the next candidate.
    let cleared = act(sim.root(), Action::ClearReliable, 11, sim.at(20, 22)).unwrap();
    assert_eq!(cleared.advanced.promoted, Some(8));
    assert_eq!(cleared.advanced.chosen, Some(21));
    assert_eq!(on_disk(sim.root()), vec![8, 20, 21]);
    clean(&validate(sim.root()));
}

#[test]
fn rolling_back_to_an_older_version_rules_the_candidate_out() {
    let mut sim = Sim::new("rollback-roles");
    sim.days(10); // v1 reliable, v8 candidate, v9 previous, v10 current
    // Back to the reliable version: the candidate, newer, is ruled out and goes; so does v9, left without a role.
    let back = act(sim.root(), Action::Use, 1, sim.at(9, 22)).unwrap();
    let m = &back.manifest;
    assert_eq!(
        (m.current, m.previous, m.candidate(), m.reliable()),
        (1, Some(10), None, Some(1))
    );
    assert_eq!(m.ruled_out(8).unwrap().why, crate::version::Why::RolledBack);
    assert_eq!(on_disk(sim.root()), vec![1, 10]);
    assert_eq!(
        back.advanced.not_chosen.unwrap().reasons[2].rule,
        crate::roles::Rule::NewerThanReliable,
        "the reliable version is current: no candidate"
    );
    // And back again: v10, never a candidate and newer than the reliable version, is weighed and chosen.
    let again = act(sim.root(), Action::Use, 10, sim.at(9, 23)).unwrap();
    assert_eq!((again.manifest.current, again.manifest.previous), (10, Some(1)));
    assert_eq!(again.advanced.chosen, Some(10));
    // The next update builds on it.
    sim.update(&[]);
    let m = sim.manifest();
    assert_eq!(
        (m.current, m.previous, m.candidate(), m.reliable()),
        (11, Some(10), Some(10), Some(1))
    );
}

#[test]
fn rolling_back_to_the_candidate_or_a_newer_version_keeps_it() {
    let mut sim = Sim::new("rollback-keep");
    sim.days(10); // v1 reliable, v8 candidate, v9 previous, v10 current
    let to_previous = act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();
    assert_eq!(to_previous.manifest.candidate(), Some(8));
    let to_candidate = act(sim.root(), Action::Use, 8, sim.at(9, 23)).unwrap();
    let m = &to_candidate.manifest;
    assert_eq!(
        (m.current, m.previous, m.candidate(), m.reliable()),
        (8, Some(9), Some(8), Some(1))
    );
    assert_eq!(on_disk(sim.root()), vec![1, 8, 9], "v10, left without a role, went");
}

#[test]
fn expert_pipeline_versions_are_never_chosen_automatically() {
    let mut sim = Sim::new("pipeline");
    sim.reason = "pipeline_export";
    for day in 0..12 {
        sim.update(&[]);
        let m = sim.manifest();
        assert_eq!((m.candidate(), m.reliable()), (None, None), "day {day}");
    }
    let verdict = crate::roles::advance(sim.root(), sim.at(11, 22))
        .unwrap()
        .advanced
        .not_chosen
        .unwrap();
    assert_eq!(verdict.reasons[0].rule, crate::roles::Rule::BuiltIn);
    assert!(
        !verdict.reasons[0].passed && verdict.reasons[1..].iter().all(|r| r.passed),
        "{verdict:?}"
    );
    // The user can mark one reliable.
    let marked = act(sim.root(), Action::MarkReliable, 12, sim.at(11, 22)).unwrap();
    assert_eq!(marked.manifest.reliable(), Some(12));
}

/// A rename has given each file its name before its folder is synced: the version is in use, so nothing says it is not.
#[test]
fn a_folder_that_cannot_be_synced_fails_no_commit_and_no_change_of_role() {
    let mut sim = Sim::new("no-sync");
    NO_SYNC.set(true);
    sim.days(4); // v1 candidate, v4 current
    let bad = act(sim.root(), Action::MarkBad, 1, sim.at(3, 22));
    let back = act(sim.root(), Action::Use, 3, sim.at(3, 23));
    NO_SYNC.set(false);
    assert_eq!(bad.unwrap().advanced.chosen, Some(4));
    assert_eq!(
        back.unwrap().manifest,
        sim.manifest(),
        "what is answered is what is on the disk"
    );
    assert_eq!((sim.manifest().current, on_disk(sim.root())), (3, vec![3, 4]));
    assert_eq!(
        fs::read_dir(sim.root().join("tmp")).unwrap().count(),
        0,
        "no temporary file is left"
    );
}

#[test]
fn a_version_marked_bad_is_never_chosen() {
    let mut sim = Sim::new("bad");
    sim.days(4); // v1 candidate, v4 current
    let bad = act(sim.root(), Action::MarkBad, 1, sim.at(3, 22)).unwrap();
    assert_eq!(
        bad.advanced.chosen,
        Some(4),
        "the current version replaces the candidate ruled out"
    );
    assert_eq!(on_disk(sim.root()), vec![3, 4]);
    // The one gone back from marked bad: never the candidate again, though it is current again.
    act(sim.root(), Action::Use, 3, sim.at(3, 23)).unwrap();
    act(sim.root(), Action::MarkBad, 4, sim.at(3, 23)).unwrap();
    let back = act(sim.root(), Action::Use, 4, sim.at(3, 23)).unwrap();
    assert_eq!((back.manifest.current, back.manifest.candidate()), (4, Some(3)));
    sim.update(&[]);
    assert_eq!(sim.manifest().candidate(), Some(3));
    // The reliable version marked bad loses the role; automatic choice goes on.
    sim.days(7);
    let m = sim.manifest();
    assert_eq!(m.reliable(), Some(3));
    let bad = act(sim.root(), Action::MarkBad, 3, sim.at(11, 22)).unwrap();
    assert_eq!(bad.manifest.reliable(), None);
    clean(&validate(sim.root()));
}

#[test]
fn a_dropped_versions_id_is_never_given_again() {
    let mut sim = Sim::new("ids");
    sim.days(10); // v1 reliable, v8 candidate, v9 previous, v10 current
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap(); // current 9, previous 10
    act(sim.root(), Action::Use, 1, sim.at(9, 22)).unwrap(); // current 1, previous 9; 10, the newest, goes
    assert_eq!(on_disk(sim.root()), vec![1, 9]);
    assert_eq!(
        sim.update(&[]),
        11,
        "not 10 again: a run that names version 10 never finds other data under it"
    );
    assert_eq!(sim.manifest().last_id, 11);
}

#[test]
fn a_role_this_writer_does_not_know_still_keeps_its_version() {
    let mut sim = Sim::new("unknown-role");
    sim.reason = "pipeline_export";
    sim.update(&[]);
    let mut manifest: Value = serde_json::from_slice(&fs::read(sim.root().join("manifest.json")).unwrap()).unwrap();
    manifest["marks"]["pinned"] = serde_json::json!({"version": 1, "by": "user", "at": "2026-12-12T00:00:00+00:00"});
    fs::write(sim.root().join("manifest.json"), manifest.to_string()).unwrap();
    let report = validate(sim.root());
    assert!(report.ok(), "{report}");
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.message.contains("role pinned is unknown")),
        "{report}"
    );
    let mut sample = Sample::new(31);
    for id in 2..=4 {
        sample.i32("open").set(0, 0, id);
        sample.commit(sim.root(), "pipeline_export");
    }
    let m = read_manifest(sim.root()).unwrap().unwrap();
    assert_eq!(m.marks["pinned"].version, 1);
    assert_eq!(on_disk(sim.root()), vec![1, 3, 4]);
    assert!(Store::open_version(sim.root(), 1).is_ok());
}

#[test]
fn a_check_told_to_stop_records_nothing() {
    use crate::check::{read_check, record_check_until};
    let dir = fresh("check-stop");
    let asked = std::cell::Cell::new(0);
    let check = |stop_at: usize| {
        asked.set(0);
        record_check_until(dir.path(), 1, Options::default(), || {
            asked.replace(asked.get() + 1) >= stop_at
        })
    };
    let files = read_version(dir.path(), 1).unwrap().all_files().len();
    for stop_at in (0..).take_while(|&n| n <= files + FIELDS.len()) {
        assert!(matches!(check(stop_at), Err(Error::Stopped)), "{stop_at}");
        assert_eq!(asked.get(), stop_at + 1, "it asked again after it was told to stop");
        assert!(read_check(dir.path(), 1).unwrap().is_none());
    }
    assert!(check(usize::MAX).unwrap().passed());
    assert!(asked.get() > files + FIELDS.len());
}

#[test]
fn a_check_record_says_what_validate_found_and_goes_with_its_version() {
    use crate::check::{read_check, record_check};
    let dir = TempDir::new("check");
    let mut sample = Sample::new(19);
    sample.commit(dir.path(), "first_build");
    sample.i32("open").set(0, 0, 2);
    sample.commit(dir.path(), "daily_update");
    let record = record_check(dir.path(), 2, Options::default()).unwrap();
    assert!(record.passed(), "{record:?}");
    assert_eq!(read_check(dir.path(), 2).unwrap(), Some(record));
    let quick = Options {
        hashes: false,
        values: true,
    };
    assert!(!record_check(dir.path(), 1, quick).unwrap().passed());
    assert!(matches!(
        record_check(dir.path(), 7, Options::default()),
        Err(Error::NoVersion { .. })
    ));
    clean(&validate(dir.path()));
    // A damaged version: the record holds the error.
    let rel = read_version(dir.path(), 2).unwrap().grid["close"].blocks[0]
        .path
        .clone();
    let mut bytes = fs::read(dir.path().join(&rel)).unwrap();
    bytes[100] ^= 1;
    fs::write(dir.path().join(&rel), &bytes).unwrap();
    let damaged = record_check(dir.path(), 2, Options::default()).unwrap();
    assert!(!damaged.passed() && damaged.errors > 0, "{damaged:?}");
    assert!(damaged.first_errors[0].contains(&rel), "{damaged:?}");
    bytes[100] ^= 1;
    fs::write(dir.path().join(&rel), &bytes).unwrap();
    // A record the validator cannot read, and one of a version gone, are reported; the next writer removes the latter.
    fs::write(dir.path().join("checks/1.json"), b"{}").unwrap();
    fs::write(dir.path().join("checks/9.json"), b"{}").unwrap();
    let report = validate(dir.path());
    assert!(report.ok(), "{report}");
    assert!(report.problems.iter().any(|p| p.path == "checks/1.json"), "{report}");
    assert!(report.problems.iter().any(|p| p.path == "checks/9.json"), "{report}");
    assert!(read_check(dir.path(), 1).is_err());
    sample.i32("open").set(0, 0, 3);
    sample.commit(dir.path(), "daily_update");
    assert!(!dir.path().join("checks/1.json").exists() && !dir.path().join("checks/9.json").exists());
    assert!(dir.path().join("checks/2.json").exists());
    clean(&validate(dir.path()));
}

#[test]
fn a_versions_issues_read_back() {
    let dir = fresh("issues");
    let store = Store::open(dir.path()).unwrap();
    let issues = store.issues().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        crate::issue_kinds::issue_level(&issues[0].kind),
        Some(crate::issue_kinds::IssueLevel::Suspicious)
    );
    assert!(!issues[0].counts_as_error());
    let unknown = crate::roles::Issue {
        kind: "a_new_kind".into(),
        ..issues[0].clone()
    };
    assert!(unknown.counts_as_error(), "a kind of unknown level counts as an error");
}

/// The data page's summary counts each preclose source's bars, stocks and days, Beijing apart.
#[test]
fn the_preclose_summary_counts_each_source_with_beijing_apart() {
    use crate::preclose::{Count, summary};
    let mut sample = Sample::new(29);
    sample.codes[3] = "830010.BJ".into(); // listed from June, every preclose derived
    let calendar = sample.calendar.clone();
    let june = calendar.partition_point(|&d| d < days_from_civil(2024, 6, 3));
    let Grid::I8(source) = sample.grids.get_mut("preclose_source").unwrap() else {
        unreachable!()
    };
    source.set(5, 0, fields::PRECLOSE_FROM_FACTOR);
    source.set(10, 1, fields::PRECLOSE_FACTOR_MISSING);
    source.set(11, 1, fields::PRECLOSE_FACTOR_MISSING);
    source.set(20, 2, fields::PRECLOSE_FROM_CLOSE);
    for row in june + 1..calendar.len() {
        source.set(row, 3, fields::PRECLOSE_FROM_CLOSE);
    }
    let dir = TempDir::new("preclose-summary");
    sample.commit(dir.path(), "first_build");
    let found = summary(&Store::open(dir.path()).unwrap()).unwrap();
    let count = |bars, stocks, first: usize, last: usize| Count {
        bars,
        stocks,
        first: Some(calendar[first]),
        last: Some(calendar[last]),
    };
    let (t, end) = (calendar.len() as u64, calendar.len() - 1);
    let suspended = (0..calendar.len()).filter(|r| r % 7 == 3).count() as u64; // 300750.SZ's days without a bar
    assert_eq!(found.shsz.from_factor, count(1, 1, 5, 5));
    assert_eq!(found.shsz.factor_missing, count(2, 1, 10, 11));
    assert_eq!(found.shsz.from_close, count(1, 1, 20, 20));
    assert_eq!(found.shsz.derived, count(4, 3, 5, 20));
    assert_eq!(found.shsz.none, count(3, 3, 0, 0)); // each first bar
    assert_eq!(found.shsz.sourced.bars, 3 * t - suspended - 3 - 4);
    assert_eq!(found.beijing.from_close, count(t - june as u64 - 1, 1, june + 1, end));
    assert_eq!(found.beijing.none, count(1, 1, june, june));
    assert_eq!(found.beijing.sourced, Count::default());
}

/// The level table of docs/app-format.md ("data_issues 的级别"): every kind in backticks of a row, with its level.
/// The App kinds' level and class as docs/app-format.md's table gives them (none: "无").
fn documented_levels() -> BTreeMap<String, (String, String)> {
    let docs = include_str!("../../../docs/app-format.md");
    let table = docs
        .split("| 种类 | 级别 | 类别 | 理由 |")
        .nth(1)
        .expect("the docs have the level table");
    let rows = table.lines().skip(2).take_while(|line| line.starts_with('|'));
    let mut levels = BTreeMap::new();
    for row in rows {
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        for kind in cells[1].split('`').skip(1).step_by(2) {
            assert!(
                levels
                    .insert(kind.to_string(), (cells[2].to_string(), cells[3].to_string()))
                    .is_none(),
                "{kind} twice"
            );
        }
    }
    levels
}

#[test]
fn every_app_kind_has_the_level_and_class_the_docs_give_it() {
    let levels = crate::issue_kinds::APP_ISSUE_KINDS.iter().map(|k| {
        let level = k.level.name().unwrap_or("none").to_string();
        (
            k.kind.to_string(),
            (level, k.anomaly.map_or("无", |a| a.name()).to_string()),
        )
    });
    assert_eq!(levels.collect::<BTreeMap<_, _>>(), documented_levels());
}

/// A scope key of layers (all, indexes, stocks, since), widest first.
fn scope_of(layers: &[(bool, &[&str], &[&str], &str)]) -> crate::scope::DataScope {
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
    let layers = layers
        .iter()
        .map(|&(all, indexes, stocks, since)| crate::scope::ScopeLayer {
            all,
            indexes: strings(indexes),
            stocks: strings(stocks),
            since: since.into(),
        });
    crate::scope::DataScope {
        layers: layers.collect(),
    }
}

/// The sample committed again over root with scope (None: the commit names none).
fn commit_scoped(root: &Path, scope: Option<crate::scope::DataScope>) -> crate::Result<u64> {
    let mut writer = Writer::begin(root).unwrap();
    Sample::new(29).put(&mut writer);
    writer.commit(VersionMeta {
        scope,
        ..meta("daily_update")
    })
}

/// A version names the scope its commit gives (a first build's); a commit that gives none keeps the base version's, as
/// every update does; a first version without one has no scope key.
#[test]
fn a_commit_writes_the_scope_it_names_and_otherwise_keeps_the_base_s() {
    let dir = fresh("scope-carried");
    let scope = |id| read_version(dir.path(), id).unwrap().scope;
    assert_eq!(scope(1), None);
    let text = fs::read_to_string(dir.path().join("versions/1.json")).unwrap();
    assert!(!text.contains("\"scope\""), "a version without a scope writes no key");
    let layered = scope_of(&[
        (true, &[], &[], "2024-06-03"),
        (false, &["000300.SH"], &["600000.SH"], "2023-12-15"),
    ]);
    let named = commit_scoped(dir.path(), Some(layered.clone())).unwrap();
    assert_eq!(scope(named), Some(layered.clone()));
    let carried = commit_scoped(dir.path(), None).unwrap();
    assert_eq!(scope(carried), Some(layered));
    let index = scope_of(&[(false, &["000905.SH"], &[], "2023-12-15")]);
    let replaced = commit_scoped(dir.path(), Some(index.clone())).unwrap();
    assert_eq!(scope(replaced), Some(index));
}

/// A scope the App cannot read is refused at commit, which writes no version; in a version file the validator names
/// what is wrong with it.
#[test]
fn a_scope_that_cannot_be_read_is_refused_at_commit_and_named_by_the_validator() {
    let dir = fresh("scope-refused");
    let both = scope_of(&[(true, &["000300.SH"], &[], "2023-12-15")]);
    match commit_scoped(dir.path(), Some(both)) {
        Err(Error::Invalid(message)) => assert!(message.contains("names no index and no stock"), "{message}"),
        other => panic!("a scope of every stock and an index was committed: {other:?}"),
    }
    assert_eq!(read_manifest(dir.path()).unwrap().unwrap().current, 1);
    let cases: [(Value, &str); 8] = [
        (serde_json::json!({"layers": []}), "the scope has no layer"),
        (
            serde_json::json!({"layers": [{"indexes": ["000906.SH"], "since": "2023-12-15"}]}),
            "not an offered index: 000906.SH",
        ),
        (
            serde_json::json!({"layers": [{"stocks": ["600000"], "since": "2023-12-15"}]}),
            "not a stock code: 600000",
        ),
        (
            serde_json::json!({"layers": [{"all": true, "since": "2023-12-32"}]}),
            "since \"2023-12-32\" is not a date",
        ),
        (
            serde_json::json!({"layers": [
                {"all": true, "since": "2023-12-15"},
                {"indexes": ["000300.SH"], "since": "2024-06-03"}
            ]}),
            "scope layer 0 starts no later than layer 1",
        ),
        (
            serde_json::json!({"layers": [
                {"all": true, "since": "2024-06-03"},
                {"indexes": ["000300.SH"], "since": "2024-06-03"}
            ]}),
            "scope layer 0 starts no later than layer 1",
        ),
        (
            serde_json::json!({"layers": [
                {"indexes": ["000300.SH"], "since": "2024-06-03"},
                {"indexes": ["000905.SH"], "since": "2023-12-15"}
            ]}),
            "scope layer 1 holds stocks layer 0 does not",
        ),
        (
            serde_json::json!({"layers": [
                {"indexes": ["000300.SH"], "stocks": ["600000.SH"], "since": "2024-06-03"},
                {"indexes": ["000300.SH"], "stocks": ["000001.SZ"], "since": "2023-12-15"}
            ]}),
            "scope layer 1 holds stocks layer 0 does not",
        ),
    ];
    for (scope, words) in cases {
        let dir = fresh("scope-validated");
        edit_version(dir.path(), |doc| doc["scope"] = scope);
        has_error(&validate(dir.path()), words);
    }
}
