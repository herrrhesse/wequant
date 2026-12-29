//! Timings of the slower operators on made-up grids of 2500 dates × 5500 stocks. RAYON_NUM_THREADS=1 times one thread.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use wq_kernels::{self as k, Grid};

const ROWS: usize = 2500;
const COLS: usize = 5500;

/// A random walk per stock with a day in thirty suspended, from a fixed xorshift generator.
fn grid(seed: u64) -> Grid {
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
    let (x, y) = (grid(1), grid(2));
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
