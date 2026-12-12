//! Timings of the operators the plan names, on 2500 dates × 5500 stocks: the grids close.npy and volume.npy in
//! $WQ_BENCH_DIR, which `uv run python -m tools.diff.kernel_bench --out DIR` writes after timing numba on them; else a
//! synthetic grid of that size. RAYON_NUM_THREADS=1 times one thread.

use std::hint::black_box;
use std::path::Path;

use criterion::{Criterion, criterion_group, criterion_main};
use wq_kernels::{self as k, Grid};

#[path = "../tests/common/npy.rs"]
mod npy;

const ROWS: usize = 2500;
const COLS: usize = 5500;

/// The grid name of $WQ_BENCH_DIR, else a synthetic one from seed.
fn grid(name: &str, seed: u64) -> Grid {
    match std::env::var_os("WQ_BENCH_DIR") {
        Some(dir) => npy::read_npy(&Path::new(&dir).join(format!("{name}.npy"))),
        None => synthetic(seed),
    }
}

/// A random walk per stock with a day in thirty suspended, from a fixed xorshift generator.
fn synthetic(seed: u64) -> Grid {
    let mut state = seed | 1;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut x = Grid::zeros((ROWS, COLS));
    for mut column in x.columns_mut() {
        let mut level = 10.0;
        for cell in column.iter_mut() {
            level *= 1.0 + (next() - 0.5) * 0.04;
            *cell = if next() < 1.0 / 30.0 {
                f64::NAN
            } else {
                (level * 100.0).round() / 100.0
            };
        }
    }
    x
}

fn operators(c: &mut Criterion) {
    let (x, y) = (grid("close", 1), grid("volume", 2));
    let mut group = c.benchmark_group(format!("{}x{}", x.nrows(), x.ncols()));
    group.sample_size(10);
    group.bench_function("MA(20)", |b| b.iter(|| k::ma(black_box(x.view()), 20)));
    group.bench_function("STD(20)", |b| b.iter(|| k::std(black_box(x.view()), 20)));
    group.bench_function("HHV(20)", |b| b.iter(|| k::hhv(black_box(x.view()), 20)));
    group.bench_function("EMA(12)", |b| b.iter(|| k::ema(black_box(x.view()), 12)));
    group.bench_function("CS_RANK", |b| b.iter(|| k::cs_rank(black_box(x.view()))));
    group.bench_function("TS_RANK(20)", |b| b.iter(|| k::ts_rank(black_box(x.view()), 20)));
    group.bench_function("CORR(20)", |b| {
        b.iter(|| k::corr(black_box(x.view()), black_box(&y), 20))
    });
    group.finish();
}

criterion_group!(benches, operators);
criterion_main!(benches);
