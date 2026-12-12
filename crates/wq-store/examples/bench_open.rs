//! Time opening a data directory and reading its fields, for tools/app_export/measure.py (which empties the page cache
//! before a cold run). Prints one JSON object of milliseconds.
//!
//! cargo run -p wq-store --release --example bench_open -- <data-dir>

use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Map, Value, json};
use wq_store::{DType, GridElement, Store, fields, views};

fn ms(began: Instant) -> f64 {
    (began.elapsed().as_secs_f64() * 1e5).round() / 100.0
}

fn main() -> ExitCode {
    let Some(root) = std::env::args().nth(1) else {
        eprintln!("usage: bench_open <data-dir>");
        return ExitCode::from(2);
    };
    match run(&root) {
        Ok(found) => {
            println!("{found}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bench_open: {e}");
            ExitCode::from(1)
        }
    }
}

/// Map a field and copy it out over rows for every code; (map ms, matrix ms, a checksum so nothing is skipped).
fn read<T: GridElement>(store: &Store, name: &str, rows: std::ops::Range<usize>) -> wq_store::Result<(f64, f64, f64)> {
    let began = Instant::now();
    let field = store.field::<T>(name)?;
    let mapped = ms(began);
    let began = Instant::now();
    let matrix = field.matrix(rows)?;
    let sum = matrix
        .data()
        .iter()
        .step_by(4099)
        .map(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .sum::<f64>();
    Ok((mapped, ms(began), sum))
}

fn run(root: &str) -> wq_store::Result<Value> {
    let total = Instant::now();
    let began = Instant::now();
    let store = Store::open(root)?;
    let open = ms(began);
    let days = store.calendar().len();
    let began = Instant::now();
    let first_cell = store.field::<i32>("close")?.get(days - 1, 0);
    let first_read = ms(began);
    let mut map = Map::new();
    let mut matrix = Map::new();
    let mut check = f64::from(first_cell);
    for spec in &fields::FIELDS {
        let (m, x, sum) = match spec.dtype {
            DType::I8 => read::<i8>(&store, spec.name, 0..days)?,
            DType::I16 => read::<i16>(&store, spec.name, 0..days)?,
            DType::I32 => read::<i32>(&store, spec.name, 0..days)?,
            DType::I64 => read::<i64>(&store, spec.name, 0..days)?,
            _ => read::<f64>(&store, spec.name, 0..days)?,
        };
        map.insert(spec.name.into(), json!(m));
        matrix.insert(spec.name.into(), json!(x));
        check += sum;
    }
    let began = Instant::now();
    let close = store.field::<i32>("close")?.matrix(days.saturating_sub(250)..days)?;
    let yuan = views::yuan(&close);
    let last_year = ms(began);
    let began = Instant::now();
    let factor = views::factor(&store, 0..days)?;
    let factor_ms = ms(began);
    check += yuan.data()[0].max(0.0) + factor.data()[0];
    Ok(json!({
        "days": days,
        "codes": store.codes().len(),
        "open_ms": open,
        "first_cell_ms": first_read,
        "map_ms": map,
        "matrix_ms": matrix,
        "last_250_days_close_yuan_ms": last_year,
        "factor_ms": factor_ms,
        "total_ms": ms(total),
        "checksum": check,
    }))
}
