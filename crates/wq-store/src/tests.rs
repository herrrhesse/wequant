//! Behaviour of reading, committing, rolling back, cleaning up and validating, on synthetic data.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::date::{days_from_civil, iso};
use crate::encode::{TableData, sha256_hex};
use crate::fields::{self, FIELDS, NA_I32, NA_I64};
use crate::read::{Matrix, Security, Store, read_manifest, read_version};
use crate::validate::{Level, Options, Report, validate, validate_with};
use crate::views;
use crate::write::{Stop, VersionMeta, Writer, gc, rollback};
use crate::{Code, Error, code_bytes};

/// A fresh empty folder under the system's temporary folder, removed when dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("wq-store-{name}-{}-{nanos}", std::process::id()));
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
        }
    }

    /// Put every file of the sample into writer.
    fn put(&self, writer: &mut Writer) {
        writer.put_calendar(&self.calendar).unwrap();
        writer.put_codes(&self.codes).unwrap();
        let securities: Vec<Option<Security>> = (0..self.codes.len()).map(|c| Some(self.security(c))).collect();
        writer.put_securities(&securities).unwrap();
        for (name, grid) in &self.grids {
            match grid {
                Grid::I8(m) => writer.put_field(name, m),
                Grid::I16(m) => writer.put_field(name, m),
                Grid::I32(m) => writer.put_field(name, m),
                Grid::I64(m) => writer.put_field(name, m),
                Grid::F64(m) => writer.put_field(name, m),
            }
            .unwrap();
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
        writer.put_table(fields::FACTORS.role, &table).unwrap();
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
        writer.put_table(fields::MEMBERS.role, &table).unwrap();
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
        writer.put_table(fields::INDEX_BARS.role, &table).unwrap();
        let issue = r#"{"table":"bars","code":"300750.SZ","date":"2024-01-03","kind":"off_scale","action":"row_dropped","detail":null,"source":"test"}"#;
        writer
            .put_json(fields::ISSUES, format!("{issue}\n").as_bytes())
            .unwrap();
    }

    fn commit(&self, root: &Path, reason: &str) -> u64 {
        let mut writer = Writer::begin(root).unwrap();
        self.put(&mut writer);
        writer.commit(meta(reason)).unwrap()
    }

    fn i32(&mut self, name: &'static str) -> &mut Matrix<i32> {
        match self.grids.get_mut(name) {
            Some(Grid::I32(m)) => m,
            _ => panic!("{name} is not i32"),
        }
    }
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
fn a_second_version_reuses_unchanged_blocks_and_the_axis_grows() {
    let dir = TempDir::new("reuse");
    let first = Sample::new(11);
    first.commit(dir.path(), "first_build");
    let mut second = first.clone();
    let last = second.calendar.len() - 1;
    let previous = second.i32("close").get(last, 0);
    second.i32("close").set(last, 0, previous + 1);
    second.codes.push("920001.BJ".into());
    for (name, grid) in second.grids.iter_mut() {
        let fill = fields::spec(name).unwrap().fill;
        match grid {
            Grid::I8(m) => *m = pad(m, 5, crate::GridElement::from_fill(fill)),
            Grid::I16(m) => *m = pad(m, 5, crate::GridElement::from_fill(fill)),
            Grid::I32(m) => *m = pad(m, 5, crate::GridElement::from_fill(fill)),
            Grid::I64(m) => *m = pad(m, 5, crate::GridElement::from_fill(fill)),
            Grid::F64(m) => *m = pad(m, 5, crate::GridElement::from_fill(fill)),
        }
    }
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

#[test]
fn rollback_swaps_the_current_and_previous_versions() {
    let dir = TempDir::new("rollback");
    let first = Sample::new(13);
    first.commit(dir.path(), "first_build");
    assert!(matches!(rollback(dir.path()), Err(Error::NoVersion { .. })));
    let mut second = first.clone();
    second.i32("high").set(10, 1, 123_456);
    second.commit(dir.path(), "daily_update");
    let swapped = rollback(dir.path()).unwrap();
    assert_eq!((swapped.current, swapped.previous), (1, Some(2)));
    assert_reads(dir.path(), &first);
    clean(&validate(dir.path()));
    rollback(dir.path()).unwrap();
    assert_reads(dir.path(), &second);
    // After a rollback, the next commit keeps the version rolled back to and drops the one rolled back from.
    rollback(dir.path()).unwrap();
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

#[test]
fn one_writer_at_a_time() {
    let dir = TempDir::new("lock");
    Sample::new(19).commit(dir.path(), "first_build");
    let writer = Writer::begin(dir.path()).unwrap();
    assert!(matches!(Writer::begin(dir.path()), Err(Error::Locked { .. })));
    assert!(matches!(rollback(dir.path()), Err(Error::Locked { .. })));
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
    let cases: [(&str, &str, Damage); 5] = [
        ("status", "outside the field's range", |b| b[64] = 7),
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
fn the_validator_finds_broken_axes_tables_and_version_files() {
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
        br#"{"format": 1, "current": 7, "previous": null}"#,
    )
    .unwrap();
    has_error(&validate(dir.path()), "versions/7.json");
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
    let held = crate::write::files_under(&dir.path().join("grid")).unwrap().len();
    let refused = match Writer::begin(dir.path()) {
        Ok(_) => panic!("a writer began on a version of an older format"),
        Err(e) => e.to_string(),
    };
    assert!(refused.contains("version file of format"), "{refused}");
    assert_eq!(crate::write::files_under(&dir.path().join("grid")).unwrap().len(), held);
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
