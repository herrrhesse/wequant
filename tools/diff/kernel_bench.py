"""Timings of the operators wq-kernels' benchmark times, by the Python version (numba), on the same grids: writes
close.npy and volume.npy (2500 dates × 5500 stocks, fixed seed) into --out, then prints each operator's best time.

Run: uv run python -m tools.diff.kernel_bench --out DIR [--repeat 7]; then WQ_BENCH_DIR=DIR cargo bench -p wq-kernels.
NUMBA_NUM_THREADS=1 (and RAYON_NUM_THREADS=1 for Rust) times one thread.
"""

from __future__ import annotations

import argparse
import time
from pathlib import Path

import numba
import numpy as np

from wequant import ops

SEED = 20261212
ROWS, COLS = 2500, 5500
OPERATORS = {
    "MA(20)": lambda x, y: ops.MA(x, 20),
    "STD(20)": lambda x, y: ops.STD(x, 20),
    "HHV(20)": lambda x, y: ops.HHV(x, 20),
    "EMA(12)": lambda x, y: ops.EMA(x, 12),
    "CS_RANK": lambda x, y: ops.CS_RANK(x),
    "TS_RANK(20)": lambda x, y: ops.TS_RANK(x, 20),
    "CORR(20)": lambda x, y: ops.CORR(x, y, 20),
}


def grids(rng: np.random.Generator) -> dict[str, np.ndarray]:
    """Close prices (a random walk per stock, late listings, a day in thirty suspended) and volumes."""
    close = np.round(10 * np.cumprod(1 + rng.normal(0, 0.02, (ROWS, COLS)), axis=0), 2)
    close[rng.random((ROWS, COLS)) < 1 / 30] = np.nan
    listed = rng.integers(0, ROWS, COLS) * (rng.random(COLS) < 0.2)
    close[np.arange(ROWS)[:, None] < listed] = np.nan
    volume = np.where(np.isnan(close), np.nan, np.round(rng.lognormal(12, 1, (ROWS, COLS)), -2))
    return {"close": close, "volume": volume}


def best(run, repeat: int) -> float:
    """The fastest of repeat runs, in seconds, after one to compile and warm up."""
    run()
    times = []
    for _ in range(repeat):
        start = time.perf_counter()
        run()
        times.append(time.perf_counter() - start)
    return min(times)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", type=Path, required=True, help="folder for close.npy and volume.npy")
    parser.add_argument("--repeat", type=int, default=7)
    args = parser.parse_args(argv)
    args.out.mkdir(parents=True, exist_ok=True)
    found = grids(np.random.default_rng(SEED))
    for name, grid in found.items():
        np.save(args.out / f"{name}.npy", grid)
    x, y = found["close"], found["volume"]
    print(f"numba {numba.__version__}, {numba.get_num_threads()} threads, {ROWS}x{COLS}")
    for name, op in OPERATORS.items():
        print(f"{name:12} {best(lambda: op(x, y), args.repeat) * 1000:9.1f} ms")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
