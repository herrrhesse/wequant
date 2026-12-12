"""Fixtures for wq-kernels: fixed-seed grids, every operator of wequant.ops on them with typical arguments, and the
Python results, saved as .npy beside a cases.json the Rust tests read and compare bit for bit.

The grids hold what the kernels must get right: suspensions, late listings and delistings, a column with fewer bars
than the windows, an empty column, ±inf (no value), ties, constant runs, signed zeros, negatives and large magnitudes.
They are generated, not committed (D20 keeps data files out of the repository): run this before cargo test.
Run: uv run python -m tools.fixtures kernels (tools.fixtures writes every set), or
     uv run python -m tools.diff.kernel_fixtures [--out DIR]   (default: crates/wq-kernels/tests/fixtures)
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
OUT = Path(__file__).resolve().parents[2] / "crates" / "wq-kernels" / "tests" / "fixtures"
# np.log picks its code by CPU (numpy's own AVX-512 log on X86_V4 machines, else the C library's, which differs
# between Linux and Windows); Rust's ln is the C library's. Their results may differ in the last bit.
LIBM = {"LN"}


def inputs(rng: np.random.Generator) -> dict[str, np.ndarray]:
    """The grids every case reads, by name."""
    prices = _prices(rng)
    return {
        "prices": prices,
        "volume": _volume(rng),
        "cond": _condition(rng),
        "cond2": _condition(rng),
        "wide": _wide(rng),
        "row": prices[[7]] - 10.0,  # one row (1, COLS), broadcast down the dates
        "column": prices[:, [0]] / 10.0,  # one column (ROWS, 1), broadcast across the stocks
    }


def _prices(rng: np.random.Generator) -> np.ndarray:
    x = np.round(10 + np.cumsum(rng.normal(0, 0.15, (ROWS, COLS)), axis=0), 2)
    x[10:15, 1] = x[30, 1] = np.nan  # suspended
    x[:40, 2] = np.nan  # listed late
    x[45:, 3] = np.nan  # delisted
    x[:, 4] = np.nan
    x[[3, 20, 50], 4] = [9.5, 9.7, 9.6]  # three bars: fewer than most windows
    x[:, 5] = np.nan  # no bar at all
    x[5:25, 6] = 10.0  # a constant run
    x[:, 7] = rng.integers(8, 12, ROWS).astype(float)  # small integers: many ties
    x[rng.random(ROWS) < 0.1, 8] = np.inf
    x[rng.random(ROWS) < 0.1, 8] = -np.inf
    x[rng.random(ROWS) < 0.1, 8] = np.nan
    x[:, 9] = rng.choice([0.0, -0.0, -1.5, 2.0, -0.25], ROWS)  # zeros of both signs and negatives
    x[:, 10] = 0.1  # equal values whose mean is rounded
    x[:, 11] = np.round(1e7 + np.cumsum(rng.normal(0, 0.01, ROWS)), 3)  # large values, small changes
    gaps = rng.random((ROWS, 4)) < 0.2
    x[:, 12:][gaps] = np.nan
    return x


def _volume(rng: np.random.Generator) -> np.ndarray:
    y = rng.integers(1, 6, (ROWS, COLS)) * 100.0 + np.round(rng.random((ROWS, COLS)), 1)
    y[rng.random((ROWS, COLS)) < 0.12] = np.nan
    y[:, 6] = 300.0  # a constant column: CORR is NaN
    y[:, 13] = y[:, 12]  # columns 12 and 13 share their values
    return y


def _condition(rng: np.random.Generator) -> np.ndarray:
    c = rng.choice([0.0, 0.0, 1.0, 2.5, -1.0], (ROWS, COLS))
    c[rng.random((ROWS, COLS)) < 0.1] = np.nan
    c[rng.random((ROWS, COLS)) < 0.02] = np.inf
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


def write(out: Path) -> list[dict]:
    """The inputs and each case's Python result as .npy under out (made if missing), with cases.json. Into an empty
    directory: tools.fixtures.replace gives one and swaps it in, so a failure here leaves the old fixtures whole."""
    out.mkdir(parents=True, exist_ok=True)
    grids = inputs(np.random.default_rng(SEED))
    for name, grid in grids.items():
        np.save(out / f"input-{name}.npy", np.ascontiguousarray(grid))
    found = cases()
    for c in found:
        args = [grids[a] if isinstance(a, str) else a for a in c["args"]]
        result = getattr(ops, c["op"])(*args, *c["params"])
        np.save(out / f"{c['name']}.npy", np.ascontiguousarray(result, dtype=np.float64))
    document = {"seed": SEED, "inputs": sorted(grids), "cases": [_strict(c) for c in found]}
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
    args = parser.parse_args(argv)
    found = []
    replace(args.out, lambda into: found.extend(write(into)))
    print(f"{len(found)} cases, {len({c['op'] for c in found})} operators -> {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
