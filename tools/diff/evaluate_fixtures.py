"""The fixture of wq-core's evaluate_all: the panel fixture's data (the demo home with a second version of data issues
and period-telling bars) exported to the App format, and what Python's evaluate_all gives on several of its panels:
every field and family, CODES, every operator with typical and edge arguments, weekly and monthly subtrees, several
roots sharing subtrees, seeds, and three caches' counts over their calls (repeated and seeded roots, evictions).

Each result is the sha256 of its cells column by column (tools.app_export.fixture.digest), so the Rust test compares
every cell bit for bit. An expression with LN also keeps its cells (ln/<n>.npy): Python's np.log and Rust's ln may
round one last bit apart on another machine (wq-kernels' LIBM_ULPS).

Run: uv run python -m tools.fixtures evaluate
"""

from __future__ import annotations

import datetime as dt
import gc
import json
import shutil
import tempfile
from pathlib import Path

import numpy as np
import polars as pl

from tools import demo_home
from tools.app_export.export import export
from tools.app_export.fixture import KEPT, STAMP, STAMPED, digest
from tools.diff.core_fixtures import encode
from tools.diff.panel_fixtures import CODES, PANELS, _second_version
from wequant.data.store import Store
from wequant.expr.cache import Cache
from wequant.expr.evaluate import evaluate_all
from wequant.expr.tree import from_form
from wequant.expr.vocab import field_names
from wequant.panel import load_panel

LOADS = {  # some of the panel fixture's panels, and pairs differing in one thing only (the cache tells them apart)
    **{
        name: PANELS[name]
        for name in (
            "every code, every day",
            "every code, every level excluded",
            "some codes, notices excluded",
            "the last days, the next day given",
            "no code",
            "some codes, Wednesday to Wednesday",
        )
    },
    "the last days": {"start": "2025-12-01", "codes": CODES[:3]},
    "the last two weeks": {"start": "2025-12-18", "codes": CODES[:3]},
    "five codes, Wednesday to Wednesday": {"start": "2024-03-06", "end": "2024-06-26", "codes": CODES[:5]},
    "five other codes, Wednesday to Wednesday": {"start": "2024-03-06", "end": "2024-06-26", "codes": CODES[5:]},
}
LATE = ("000031.SZ", dt.date(2023, 2, 1))  # an official listing day after the code's first bar: list_days 0 on bars
UP = ["GT", "close", "open"]  # a condition
MA5 = ["MA", "close", 5]
OPERATORS = [  # every operator of the vocabulary, with typical arguments and edge ones (shortest windows, None)
    ["REF", "close", 0],
    ["REF", "adj_close", 3],
    ["REF", UP, 2],
    ["MA", "close", 1],
    ["MA", "adj_close", 5],
    ["MA", "volume", 250],
    ["EMA", "close", 1],
    ["EMA", "close", 12],
    ["SMA", "close", 5, 1],
    ["SMA", "close", 5, 5],
    ["SMA", "close", 3, 2],
    ["WMA", "close", 1],
    ["WMA", "close", 10],
    ["SUM", "volume", 0],
    ["SUM", "amount", 5],
    ["HHV", "high", 0],
    ["HHV", "high", 20],
    ["LLV", "low", 0],
    ["LLV", "low", 20],
    ["HHVBARS", "high", 10],
    ["LLVBARS", "low", 0],
    ["STD", "close", 2],
    ["STD", "close", 20],
    ["STDP", "close", 1],
    ["STDP", "close", 20],
    ["AVEDEV", "close", 10],
    ["SLOPE", "close", 2],
    ["SLOPE", "close", 20],
    ["COUNT", UP, 0],
    ["COUNT", UP, 10],
    ["EVERY", UP, 3],
    ["EXIST", "limit_up", 5],
    ["TS_RANK", "close", 10],
    ["CORR", "close", "volume", 10],
    ["CORR", "close", "adj_close", 2],
    ["CROSS", "close", MA5],
    ["CROSS", "close", 10.0],
    ["CROSS", "close", None],
    ["BARSLAST", "limit_up"],
    ["BARSLAST", UP],
    ["BARSCOUNT", "close"],
    ["VALUEWHEN", UP, "close"],
    ["CS_RANK", "amount"],
    ["CS_PCT", "close"],
    ["CS_ZSCORE", ["DIV", "close", "open"]],
    ["CS_DEMEAN", "volume"],
    ["GT", "close", "open"],
    ["GE", "close", 10.0],
    ["LT", 5.5, "close"],
    ["LE", "close", "high"],
    ["EQ", "close", "high"],
    ["EQ", "close", None],
    ["AND", UP, "limit_up"],
    ["OR", "st", UP],
    ["NOT", "st"],
    ["IF", UP, "close", "open"],
    ["IF", UP, 1.0, 0.0],
    ["IF", "st", None, "close"],
    ["BETWEEN", "close", "low", "high"],
    ["BETWEEN", "close", 5.0, 20.0],
    ["MAX", "close", "open"],
    ["MIN", "close", 10.0],
    ["ABS", ["SUB", "close", "open"]],
    ["DIV", "close", "open"],
    ["DIV", "close", 0.0],
    ["DIV", 1.0, "volume"],
    ["LN", "close"],
    ["LN", ["SUB", "close", "open"]],
    ["ADD", "close", 1.5],
    ["SUB", "close", "preclose"],
    ["MUL", "volume", "close"],
]
PERIODS = [  # weekly and monthly subtrees, alone and beside day-level ones
    ["WEEK", "close"],
    ["MONTH", "adj_close"],
    ["WEEK", ["MA", "close", 3]],
    ["MONTH", ["SUM", "amount", 2]],
    ["WEEK", ["REF", "close", 1]],
    ["MONTH", ["HHV", "high", 3]],
    ["WEEK", ["SUB", "close", "preclose"]],
    ["WEEK", ["LN", "close"]],
    ["GT", "close", ["WEEK", ["MA", "close", 2]]],
    ["SUB", ["MONTH", "close"], ["WEEK", "close"]],
]
STRATEGIES = [factor["expr"] for _, form in demo_home.STRATEGIES.values() for factor in form["factors"]]
CODES_LEAVES = [["CODES", "600030.SH", "000041.SZ", "688013.SH"], ["CODES", "999999.SH"]]
ROOTS = [  # evaluate_all of several roots: shared subtrees, a root twice, a period root beside its day-level twin
    {"a": MA5, "b": ["SUB", "close", MA5], "c": MA5, "d": ["GT", MA5, ["MA", "close", 10]]},
    {"w": ["WEEK", ["MA", "close", 2]], "d": ["MA", "close", 2], "x": ["ADD", ["WEEK", ["MA", "close", 2]], 1.0]},
]
SEEDS = [  # a seed in place of a subtree, and of a root: (roots, {seeded form: the form whose grid it gets})
    ({"x": ["SUB", "close", MA5]}, [(MA5, ["MA", "close", 10])]),
    ({"y": MA5, "z": ["ADD", MA5, 1.0]}, [(MA5, ["HHV", "high", 3])]),
]
LLV5, HHV3 = ["LLV", "low", 5], ["HHV", "high", 3]
A, B, C, D, E = MA5, LLV5, HHV3, ["EMA", "close", 3], ["WMA", "close", 3]
CACHES = {  # a cache's calls in turn: its room in grids of the panel, and each call's (roots, seed as in SEEDS)
    "shared": (
        100,
        [
            ({"a": A, "s": ["SUB", "close", A]}, []),
            ({"a": A, "b": B, "again": A}, []),  # a root twice is looked up once
            ({"s": ["SUB", "close", A], "b": B, "close": "close"}, []),
            ({"seeded": A, "c": C}, [(A, ["MA", "close", 10])]),  # a seeded root is neither looked up nor kept
        ],
    ),
    "least recently used": (
        2.5,
        [
            ({"a": A}, []),
            ({"b": B}, []),
            ({"a": A}, []),  # a found: now newer than b
            ({"c": C}, []),  # b leaves, not a
            ({"d": D, "a": A}, []),  # a found, d computed and kept after it: c leaves
            ({"e": E}, []),  # a leaves
            ({"a": A}, []),
        ],
    ),
    "room for two grids": (
        2,
        [
            ({"a": A}, []),
            ({"b": B}, []),
            ({"a": A}, []),  # full is not over
            ({"d": D, "e": E, "d again": D}, []),  # d computed once, kept once: older than e
            ({"c": C}, []),  # d leaves
            ({"d": D}, []),
        ],
    ),
    "less room than a grid": (0.5, [({"a": A}, []), ({"a": A}, [])]),  # the newest grid stays
}


def write(out: Path) -> None:
    """Write the fixture into out: data/ (the App export), expected.json and ln/."""
    with tempfile.TemporaryDirectory(prefix="wq-evaluate-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        home, cache, app = scratch / "home", scratch / "cache", scratch / "app"
        demo_home.build(home)
        store = Store(home, clock=lambda: demo_home.STAMP)
        _second_version(store)
        _listed_late(store)
        export(home, app, cache=cache, created_at=STAMP, code_version_as=STAMPED)
        (out / "ln").mkdir(parents=True)
        panels = [_panel(store, cache, name, load, out / "ln") for name, load in LOADS.items()]
        expected = {"panels": panels, "cache": _cache(store, cache)}
        gc.collect()  # Windows keeps a mapped file: drop the panels' arrays before the folder goes
        (out / "data").mkdir()
        for name in KEPT:
            source = app / name
            if source.is_dir():
                shutil.copytree(source, out / "data" / name)
            elif source.exists():
                shutil.copy2(source, out / "data" / name)
        text = json.dumps(expected, indent=0, ensure_ascii=False) + "\n"
        (out / "expected.json").write_text(text, "utf-8", newline="\n")


def _listed_late(store: Store) -> None:
    """Commit LATE's listing day after its first bar."""
    late = pl.when(pl.col("code") == LATE[0]).then(LATE[1]).otherwise(pl.col("list_date"))
    securities = store.read_table("securities").with_columns(list_date=late)
    store.commit({}, replace={"securities": securities}, reason="demo")


def singles() -> list:
    """Every expression evaluated alone: fields and families, CODES, operators, periods, the demo's factors."""
    return [*field_names(), *CODES_LEAVES, *OPERATORS, *PERIODS, *STRATEGIES]


def _panel(store: Store, cache: Path, name: str, load: dict, ln: Path) -> dict:
    panel = load_panel(store=store, cache_dir=cache, **load)
    found = []
    for form in singles():
        found.append({"form": encode(form), **_result(evaluate_all({"": from_form(form)}, panel)[""], form, ln)})
    roots = []
    for named in ROOTS:
        grids = evaluate_all({name: from_form(form) for name, form in named.items()}, panel)
        roots.append({"roots": _encoded(named), "results": {n: _result(g, named[n], ln) for n, g in grids.items()}})
    for named, seeded in SEEDS:
        grids = evaluate_all({name: from_form(form) for name, form in named.items()}, panel, seed=_seed(panel, seeded))
        roots.append(
            {
                "roots": _encoded(named),
                "seed": [[encode(key), encode(grid)] for key, grid in seeded],
                "results": {n: _result(g, named[n], ln) for n, g in grids.items()},
            }
        )
    return {"name": name, "load": load, "shape": [len(panel.dates), len(panel.codes)], "singles": found, "roots": roots}


def _cache(store: Store, cache: Path) -> list[dict]:
    """Each cache's calls in turn, and its counts after each."""
    panel = load_panel(store=store, cache_dir=cache, codes=CODES)
    grid_bytes = len(panel.dates) * len(panel.codes) * 8
    found = []
    for name, (room, calls) in CACHES.items():
        shared, steps = Cache(int(room * grid_bytes)), []
        for named, seeded in calls:
            exprs = {root: from_form(form) for root, form in named.items()}
            grids = evaluate_all(exprs, panel, shared, seed=_seed(panel, seeded))
            steps.append(
                {
                    "roots": _encoded(named),
                    "seed": [[encode(key), encode(grid)] for key, grid in seeded],
                    "digests": {root: digest(grid, "<f8") for root, grid in grids.items()},
                    "hits": shared.hits,
                    "misses": shared.misses,
                    "nbytes": shared.nbytes,
                }
            )
        found.append({"name": name, "load": {"codes": CODES}, "max_bytes": int(room * grid_bytes), "calls": steps})
    return found


def _seed(panel, seeded: list) -> dict:
    """Seed of evaluate_all: each seeded form's key with the grid of the form given for it."""
    return {from_form(key).key: evaluate_all({"": from_form(grid)}, panel)[""] for key, grid in seeded}


def _encoded(named: dict) -> list:
    """Named forms as [name, tokens] pairs, in their order (the order of a cache's lookups and puts)."""
    return [[name, encode(form)] for name, form in named.items()]


def _result(grid: np.ndarray, form, ln: Path) -> dict:
    """A grid's shape and digest; its cells too when its expression takes a logarithm."""
    found = {"shape": list(grid.shape), "sha256": digest(grid, "<f8")}
    if "LN" in json.dumps(form):
        path = ln / f"{len(list(ln.iterdir()))}.npy"
        np.save(path, np.asfortranarray(grid))
        found["npy"] = path.name
    return found
