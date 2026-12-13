//! Write what the Rust reader reads from a data directory as .npy files, for tools/app_export/compare.py.
//!
//! cargo run -p wq-store --release --example dump -- <data-dir> <out-dir> <item>...
//! Items: axes (calendar.npy, vectors.json), raw:<field>, yuan:<price field>, shares, limit:up, limit:down, factor,
//! member:<index>, index_close:<code>. Every matrix covers the whole calendar and the whole code axis, in axis order.

use std::path::Path;
use std::process::ExitCode;

use serde_json::json;
use wq_store::{Code, DType, GridElement, Matrix, Store, code_str, fields, npy, views};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: dump <data-dir> <out-dir> <item>...");
        return ExitCode::from(2);
    }
    let (root, out) = (Path::new(&args[0]), Path::new(&args[1]));
    if let Err(e) = std::fs::create_dir_all(out)
        .map_err(|e| e.to_string())
        .and_then(|_| run(root, out, &args[2..]))
    {
        eprintln!("dump: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run(root: &Path, out: &Path, items: &[String]) -> Result<(), String> {
    let store = Store::open(root).map_err(|e| e.to_string())?;
    let all = 0..store.calendar().len();
    for item in items {
        let (kind, name) = item.split_once(':').unwrap_or((item.as_str(), ""));
        let file = |stem: &str| out.join(format!("{stem}.npy"));
        let done = match kind {
            "axes" => axes(&store, out),
            "raw" => raw(&store, name, &file(&format!("raw-{name}"))),
            "yuan" => matrix::<i32>(&store, name)
                .and_then(|m| npy::write_matrix(&file(&format!("yuan-{name}")), &views::yuan(&m)).map_err(s)),
            "shares" => matrix::<i64>(&store, "volume")
                .and_then(|m| npy::write_matrix(&file("shares-volume"), &views::shares(&m)).map_err(s)),
            "limit" => {
                let (field, free) = if name == "up" {
                    ("limit_up", f64::INFINITY)
                } else {
                    ("limit_down", f64::NEG_INFINITY)
                };
                let (price, state) = (matrix::<i32>(&store, field)?, matrix::<i8>(&store, "limit_state")?);
                npy::write_matrix(
                    &file(&format!("limit-{name}")),
                    &views::limit_yuan(&price, &state, free),
                )
                .map_err(s)
            }
            "factor" => views::factor(&store, all.clone())
                .map_err(s)
                .and_then(|m| npy::write_matrix(&file("factor"), &m).map_err(s)),
            "member" => views::member(&store, name, all.clone())
                .map_err(s)
                .and_then(|m| npy::write_matrix(&file(&format!("member-{name}")), &m).map_err(s)),
            "index_close" => views::index_close(&store, name, all.clone())
                .map_err(s)
                .and_then(|v| npy::write(&file(&format!("index_close-{name}")), &[v.len()], false, &v).map_err(s)),
            _ => Err(format!("unknown item {item}")),
        };
        done.map_err(|e| format!("{item}: {e}"))?;
    }
    Ok(())
}

fn s(e: wq_store::Error) -> String {
    e.to_string()
}

fn matrix<T: GridElement>(store: &Store, name: &str) -> Result<Matrix<T>, String> {
    store
        .field::<T>(name)
        .and_then(|f| f.matrix(0..store.calendar().len()))
        .map_err(s)
}

fn raw(store: &Store, name: &str, path: &Path) -> Result<(), String> {
    let spec = fields::spec(name).ok_or(format!("{name} is not a field"))?;
    match spec.dtype {
        DType::I8 => npy::write_matrix(path, &matrix::<i8>(store, name)?),
        DType::I16 => npy::write_matrix(path, &matrix::<i16>(store, name)?),
        DType::I32 => npy::write_matrix(path, &matrix::<i32>(store, name)?),
        DType::I64 => npy::write_matrix(path, &matrix::<i64>(store, name)?),
        DType::F64 => npy::write_matrix(path, &matrix::<f64>(store, name)?),
        other => return Err(format!("{name} is {}", other.name())),
    }
    .map_err(s)
}

/// calendar.npy and vectors.json: the axis and the per-code values the panel derives from securities.
fn axes(store: &Store, out: &Path) -> Result<(), String> {
    let calendar = store.calendar();
    npy::write(&out.join("calendar.npy"), &[calendar.len()], false, calendar).map_err(s)?;
    let securities = store.securities().map_err(s)?;
    let pick = |f: &dyn Fn(&wq_store::Security) -> serde_json::Value| -> Vec<serde_json::Value> {
        securities
            .iter()
            .map(|x| x.as_ref().map_or(serde_json::Value::Null, f))
            .collect()
    };
    let members = store.table(fields::MEMBERS.role).map_err(s)?;
    let mut indexes: Vec<String> = members
        .column::<Code>("index")
        .map_err(s)?
        .iter()
        .map(|c| code_str(c).to_string())
        .collect();
    indexes.dedup();
    let bars = store.table(fields::INDEX_BARS.role).map_err(s)?;
    let mut index_codes: Vec<String> = bars
        .column::<Code>("code")
        .map_err(s)?
        .iter()
        .map(|c| code_str(c).to_string())
        .collect();
    index_codes.dedup();
    let vectors = json!({
        "codes": store.codes(),
        "boards": pick(&|x| json!(x.board)),
        "exchanges": pick(&|x| json!(x.exchange)),
        "named": pick(&|x| json!(x.name.is_some())),
        "list_days_bound": pick(&|x| json!(x.list_days_bound)),
        "delisting_days": pick(&|x| json!(x.delisting_days)),
        "indexes": indexes,
        "index_codes": index_codes,
    });
    std::fs::write(
        out.join("vectors.json"),
        serde_json::to_vec(&vectors).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
