"""Fixtures for wq-kernels: fixed-seed grids, every operator of wequant.ops on them with typical arguments, and the
Python results, saved as .npy beside a cases.json the Rust tests read and compare bit for bit.

The grids hold what the kernels must get right: suspensions, late listings and delistings, a column with fewer bars
than the windows, an empty column, ±inf (no value), ties, constant runs, signed zeros, negatives and large magnitudes.
They are generated, not committed (D20 keeps data files out of the repository): run this before cargo test.
Run: uv run python -m tools.fixtures kernels (tools.fixtures writes every set), or
     uv run python -m tools.diff.kernel_fixtures [--out DIR] [--seed N] [--rows N] [--cols N]
     (default: crates/wq-kernels/tests/fixtures, seed 20261212, 60 rows, 16 columns)
Both write into a new directory and put it in the old one's place only when every file is written.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np

from tools.fixtures import replace
from wequant import ops

SEED = 20261212
ROWS, COLS = 60, 16
MIN_ROWS, MIN_COLS = 51, 14  # the rows and columns _prices and _volume give a role of their own
OUT = Path(__file__).resolve().parents[2] / "crates" / "wq-kernels" / "tests" / "fixtures"
# np.log picks its code by CPU (numpy's own AVX-512 log on X86_V4 machines, else the C library's, which differs
# between Linux and Windows); Rust's ln is the C library's. Their results may differ in the last bit.
LIBM = {"LN"}


def check_shape(rows: int, cols: int) -> None:
    """ValueError when a rows x cols grid has no room for the rows and columns with a role of their own."""
    if rows < MIN_ROWS or cols < MIN_COLS:
        raise ValueError(f"the grids need at least {MIN_ROWS} rows and {MIN_COLS} columns, not {rows} x {cols}")


def inputs(rng: np.random.Generator, rows: int = ROWS, cols: int = COLS) -> dict[str, np.ndarray]:
    """The grids every case reads, by name: rows x cols, but the cross sections' wide grid."""
    check_shape(rows, cols)
    prices = _prices(rng, rows, cols)
    return {
        "prices": prices,
        "volume": _volume(rng, rows, cols),
        "cond": _condition(rng, rows, cols),
        "cond2": _condition(rng, rows, cols),
        "wide": _wide(rng),
        "row": prices[[7]] - 10.0,  # one row (1, cols), broadcast down the dates
        "column": prices[:, [0]] / 10.0,  # one column (rows, 1), broadcast across the stocks
    }


def _prices(rng: np.random.Generator, rows: int, cols: int) -> np.ndarray:
    x = np.round(10 + np.cumsum(rng.normal(0, 0.15, (rows, cols)), axis=0), 2)
    x[10:15, 1] = x[30, 1] = np.nan  # suspended
    x[:40, 2] = np.nan  # listed late
    x[45:, 3] = np.nan  # delisted
    x[:, 4] = np.nan
    x[[3, 20, 50], 4] = [9.5, 9.7, 9.6]  # three bars: fewer than most windows
    x[:, 5] = np.nan  # no bar at all
    x[5:25, 6] = 10.0  # a constant run
    x[:, 7] = rng.integers(8, 12, rows).astype(float)  # small integers: many ties
    x[rng.random(rows) < 0.1, 8] = np.inf
    x[rng.random(rows) < 0.1, 8] = -np.inf
    x[rng.random(rows) < 0.1, 8] = np.nan
    x[:, 9] = rng.choice([0.0, -0.0, -1.5, 2.0, -0.25], rows)  # zeros of both signs and negatives
    x[:, 10] = 0.1  # equal values whose mean is rounded
    x[:, 11] = np.round(1e7 + np.cumsum(rng.normal(0, 0.01, rows)), 3)  # large values, small changes
    gaps = rng.random((rows, cols - 12)) < 0.2  # every column after the 12th
    x[:, 12:][gaps] = np.nan
    return x


def _volume(rng: np.random.Generator, rows: int, cols: int) -> np.ndarray:
    y = rng.integers(1, 6, (rows, cols)) * 100.0 + np.round(rng.random((rows, cols)), 1)
    y[rng.random((rows, cols)) < 0.12] = np.nan
    y[:, 6] = 300.0  # a constant column: CORR is NaN
    y[:, 13] = y[:, 12]  # columns 12 and 13 share their values
    return y


def _condition(rng: np.random.Generator, rows: int, cols: int) -> np.ndarray:
    c = rng.choice([0.0, 0.0, 1.0, 2.5, -1.0], (rows, cols))
    c[rng.random((rows, cols)) < 0.1] = np.nan
    c[rng.random((rows, cols)) < 0.02] = np.inf
    c[:, 5] = np.nan
    return c


def _wide(rng: np.random.Generator) -> np.ndarray:
    """Dates of many stocks for the cross sections: ties, one value, equal values, none, signed zeros."""
    w = np.round(rng.normal(0, 1, (10, 40)), 1)
    w[rng.random((10, 40)) < 0.15] = np.nan
    w[1] = np.nan
    w[1, 17] = 4.0  # one value
    w[2] = 0.1  # all equal
    w[3] = np.nan  # none
    w[4, :6] = [0.0, -0.0, 0.0, -0.0, 1.0, -1.0]
    w[5] = rng.integers(0, 3, 40).astype(float)  # three values, many ties
    return w


def cases() -> list[dict]:
    """Every operator with typical arguments: grids by name, scalars as numbers, then the integer parameters."""
    found = []

    def case(op: str, *args, params: tuple = ()) -> None:
        name = "-".join([op, *(str(a) for a in args), *(str(p) for p in params)])
        found.append({"name": name, "op": op, "args": list(args), "params": list(params)})

    for op in ("ADD", "SUB", "MUL", "DIV", "MAX", "MIN"):
        case(op, "prices", "volume")
        case(op, "prices", 10.5)
        case(op, 0.0, "prices")
        case(op, "prices", "row")
        case(op, "column", "prices")
    case("DIV", "prices", 0.0)
    case("MAX", "prices", 0.0)
    case("MIN", 0.0, "prices")
    for op in ("GT", "GE", "LT", "LE", "EQ"):
        case(op, "prices", "volume")
        case(op, "prices", 10.0)
        case(op, "prices", "row")
    for op in ("AND", "OR"):
        case(op, "cond", "cond2")
        case(op, "cond", 0.0)
    case("NOT", "cond")
    case("ABS", "prices")
    case("LN", "prices")
    case("LN", "volume")
    case("IF", "cond", "prices", "volume")
    case("IF", "cond", "prices", float("nan"))
    case("IF", "cond", 1.0, "row")
    case("BETWEEN", "prices", 9.5, 10.5)
    case("BETWEEN", "prices", 10.5, 9.5)
    case("BETWEEN", "prices", "column", "volume")
    for n in (1, 3, 5, 20, 70):
        case("MA", "prices", params=(n,))
    for n in (0, 1, 3, 20):
        case("SUM", "prices", params=(n,))
    for op, windows in {
        "WMA": (1, 3, 10),
        "STD": (2, 3, 20),
        "STDP": (1, 3, 20),
        "AVEDEV": (1, 5, 20),
        "SLOPE": (2, 5, 20),
        "TS_RANK": (1, 3, 10),
        "REF": (0, 1, 5, 70),
        "EMA": (1, 3, 12),
    }.items():
        for n in windows:
            case(op, "prices", params=(n,))
    for op in ("HHV", "LLV", "HHVBARS", "LLVBARS"):
        for n in (0, 1, 3, 20):
            case(op, "prices", params=(n,))
    for n in (2, 5, 20):
        case("CORR", "prices", "volume", params=(n,))
    case("CORR", "prices", 1.0, params=(3,))
    case("CORR", "prices", "row", params=(5,))
    for n in (0, 3, 20):
        case("COUNT", "cond", params=(n,))
    for op in ("EVERY", "EXIST"):
        for n in (1, 3):
            case(op, "cond", params=(n,))
    for n, m in ((6, 1), (3, 3), (10, 2)):
        case("SMA", "prices", params=(n, m))
    case("CROSS", "prices", "volume")
    case("CROSS", "prices", 10.0)
    case("CROSS", "prices", "row")
    case("BARSLAST", "cond")
    case("BARSCOUNT", "prices")
    case("VALUEWHEN", "cond", "prices")
    case("VALUEWHEN", "cond", 3.0)
    for op in ("CS_RANK", "CS_PCT", "CS_ZSCORE", "CS_DEMEAN"):
        case(op, "prices")
        case(op, "wide")
    for found_case in found:
        found_case["libm"] = found_case["op"] in LIBM
    return found


def write(out: Path, seed: int = SEED, rows: int = ROWS, cols: int = COLS) -> list[dict]:
    """The inputs and each case's Python result as .npy under out (made if missing), with cases.json. Into an empty
    directory: tools.fixtures.replace gives one and swaps it in, so a failure here leaves the old fixtures whole."""
    out.mkdir(parents=True, exist_ok=True)
    grids = inputs(np.random.default_rng(seed), rows, cols)
    for name, grid in grids.items():
        np.save(out / f"input-{name}.npy", np.ascontiguousarray(grid))
    found = cases()
    for c in found:
        args = [grids[a] if isinstance(a, str) else a for a in c["args"]]
        result = getattr(ops, c["op"])(*args, *c["params"])
        np.save(out / f"{c['name']}.npy", np.ascontiguousarray(result, dtype=np.float64))
    document = {"seed": seed, "shape": [rows, cols], "inputs": sorted(grids), "cases": [_strict(c) for c in found]}
    text = json.dumps(document, indent=1, allow_nan=False) + "\n"
    (out / "cases.json").write_text(text, encoding="utf-8", newline="\n")
    return found


def _strict(case: dict) -> dict:
    """The case for strict JSON: a NaN argument as the string "NaN" (no input grid has that name)."""
    args = ["NaN" if isinstance(a, float) and np.isnan(a) else a for a in case["args"]]
    return case | {"args": args}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", type=Path, default=OUT)
    parser.add_argument("--seed", type=int, default=SEED)
    parser.add_argument("--rows", type=int, default=ROWS)
    parser.add_argument("--cols", type=int, default=COLS)
    args = parser.parse_args(argv)
    try:
        check_shape(args.rows, args.cols)
    except ValueError as e:
        parser.error(str(e))
    found = []
    replace(args.out, lambda into: found.extend(write(into, args.seed, args.rows, args.cols)))
    print(f"{len(found)} cases, {len({c['op'] for c in found})} operators -> {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
