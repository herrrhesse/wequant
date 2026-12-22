"""The fixture of wq-core's cross-section, choice and weights (section.json), of select on a panel (select.json over
data/) and of numpy's sum (sums.json).

section.json: cross_section, percentiles and choose on grids made here: a named case for each rule that is easily lost
in another language (ties, missing values, the hold buffer's edges, what max_weight leaves), then cases drawn from a
fixed seed. select.json: every example strategy and some for what they leave out, on the demo home with two Beijing
stocks added, exported to the App format.

A float is its bits, so the Rust tests compare every one exactly; None stands for NaN.

Run: uv run python -m tools.fixtures section
"""

from __future__ import annotations

import datetime as dt
import gc
import json
import tempfile
from pathlib import Path

import numpy as np
import polars as pl

from tools import demo_home
from tools.app_export.export import export
from tools.app_export.fixture import STAMP, STAMPED, keep
from tools.diff.core_fixtures import encode
from tools.diff.strategy_fixtures import examples
from wequant.data.store import Store
from wequant.expr.tree import from_form
from wequant.panel import load_panel
from wequant.strategy import SpecError, Strategy, choose, cross_section, percentiles, select
from wequant.strategy.compile import comparison, expressions, pool_items

SEED = 5
SUM_LENGTHS = [*range(41), 64, 127, 128, 129, 136, 255, 256, 257, 300, 1000, 2047, 5500]
NAN = float("nan")
X = {"name": "x", "expr": "close"}  # the grids are given, so an expression only fills its place
Y = {"name": "y", "expr": "open", "prefer": "low", "weight": 0.3}
Z = {"name": "z", "expr": "high", "weight": 0.7}
FORMULA = {"weighting": "formula", "formula": "amount"}

BEIJING = {"830010.BJ": dt.date(2024, 9, 2), "920020.BJ": dt.date(2024, 6, 3)}  # listed; the later one sorts first
SOURCE = "600010.SH"  # whose bars they copy
DAYS = [
    0,
    3,
    200,
    305,
    370,
    415,
    500,
    610,
    782,
]  # decision rows: the first, a suspension, before and after each listing
UP = {"text": "C > O"}
OWN = {  # what the examples leave out
    "no factor, one cap": {"filters": [{"name": "up", "expr": UP}], "max_weight": 0.02},
    "groups": {
        "filters": [
            {"name": "any", "mode": "any", "conditions": [{"name": "a", "expr": UP}, {"name": "b", "expr": ["LT", "close", 15.0]}]},
            {"name": "off", "expr": ["LT", "close", 0.0], "enabled": False},
            {
                "name": "all",
                "conditions": [
                    {"name": "c", "expr": ["GE", ["REF", "close", 5], 5.0]},
                    {"name": "d", "expr": ["LT", "close", 0.0], "enabled": False},
                    {"name": "e", "expr": ["BETWEEN", "close", 500.0, 2.0]},
                ],
            },
        ],
        "factors": [{"name": "amount", "expr": "amount", "prefer": "low"}, {"name": "off2", "expr": "low", "enabled": False}],
        "top_n": 6,
        "backups": 2,
        "hold_rank": 9,
    },
    "ranks within the pool": {
        "pool": {"boards": ["main", "chinext"], "min_list_days": 60, "exclude_st": True, "exclude_delisting": True},
        "filters": [{"name": "busy", "expr": ["GE", ["CS_PCT", "amount"], 0.5]}],
        "factors": [{"name": "value", "expr": ["CS_ZSCORE", ["DIV", 1.0, "close"]]}],
        "top_n": 5,
        "weighting": "formula",
        "formula": ["CS_PCT", "amount"],  # it ranks within the pool too
        "max_weight": 0.3,
    },
    "a pool that lists stocks": {
        "pool": {"stocks": {"codes": ["600030.SH", "000061.SZ", "000031.SZ", "688013.SH"]}},
        "factors": [{"name": "days", "expr": "list_days"}],  # ties
        "top_n": 3,
        "weighting": "score",
    },
    "the index by weekly bars": {
        "pool": {"index": demo_home.INDEX},
        "filters": [{"name": "week", "expr": ["GT", ["WEEK", "close"], ["WEEK", ["MA", "close", 3]]]}],
        "factors": [{"name": "x", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]], "weight": 2.0}, Y | {"expr": ["STD", "close", 10]}],
        "top_n": 4,
        "weighting": "score",
        "max_weight": 0.3,
    },
}  # fmt: skip
EVERY = ["GT", "close", 0.0]  # a universe that admits Beijing
REFUSED = {
    "by the universe": {"universe": EVERY},
    "by the pool": {"universe": EVERY, "pool": {"exclude_st": True}},
}
COMPARISONS = [
    ["GT", "close", 5.0], ["GE", 5.0, "close"], ["LT", 5.0, "close"], ["LE", "close", 5.0], ["GT", 5.0, "close"],
    ["LE", 5.0, "close"], ["LT", "close", 5.0], ["GE", "close", 5.0], ["EQ", "close", 5.0], ["EQ", 5.0, "close"],
    ["GT", "close", "open"], ["GT", "close", None], ["BETWEEN", "close", 9.0, 5.0], ["BETWEEN", "close", 5.0, 9.0],
    ["BETWEEN", "close", "low", 9.0], ["BETWEEN", 5.0, "low", "high"],
    ["AND", ["GT", "close", 5.0], "st"], "st", ["NOT", "st"], ["CROSS", "close", 5.0],
]  # fmt: skip


def write(out: Path) -> None:
    """Write the fixture into out."""
    _dump(out / "sums.json", _sums())
    _dump(out / "section.json", [*_named(), *_drawn()])
    with tempfile.TemporaryDirectory(prefix="wq-section-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        home, cache, app = scratch / "home", scratch / "cache", scratch / "app"
        demo_home.build(home)
        store = Store(home, clock=lambda: demo_home.STAMP)
        _add_beijing(store)
        export(home, app, cache=cache, created_at=STAMP, code_version_as=STAMPED)
        _dump(out / "select.json", _select(store, cache))
        gc.collect()  # Windows keeps a mapped file: drop the panel's arrays before the folder goes
        keep(app, out / "data")


def _dump(path: Path, document: object) -> None:
    path.write_text(json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n", "utf-8", newline="\n")


def _sums() -> list:
    """[values, their np.sum] for each length, alike in size and up to sixteen orders of magnitude apart."""
    rng = np.random.default_rng(SEED)
    sizes = (lambda n: rng.random(n), lambda n: rng.standard_normal(n) * 10.0 ** rng.integers(-8, 9, n))
    sets = [size(n) for n in SUM_LENGTHS for size in sizes] + [np.array([-0.0]), np.array([-0.0, -0.0])]
    return [[_bits(values), _bits(np.array([np.sum(values)]))[0]] for values in sets]


def _named() -> list[dict]:
    """A case for each rule, on one day unless it says otherwise."""
    three = {"factors": [X], "top_n": 3}
    ties = np.array([[k % 4 for k in range(60)]], dtype=float)  # long enough for an unstable sort to show
    shares = [30.0, 15.0, 5.0, 9.0, 9.0, 9.0]
    return [
        _case("equal scores: the lower column first", {"factors": [X], "top_n": 20, "backups": 5}, {"x": ties}),
        _case(
            "equal scores within hold_rank",
            {"factors": [X], "top_n": 10, "hold_rank": 20, "backups": 5},
            {"x": ties},
            held=[range(0, 60, 3), range(59, 0, -7)],
        ),
        _case("a value missing and infinite", three, {"x": [[1, NAN, 3, np.inf, 5, -np.inf]]}),
        _case("one stock", three | {"weighting": "score"}, {"x": [[4]]}, held=[[], [0]]),
        _case("no stock with a value", three | {"weighting": "score", "max_weight": 0.2}, {"x": [[NAN] * 5]}, held=[[], [2]]),
        _case("fewer stocks than top_n", three | {"weighting": "score"}, {"x": [[4, NAN, 2, NAN]]}),
        _case(
            "the hold buffer's edges",  # column k ranks k + 1; ranks 5 and 6; ranks 3, 4 and 5; ranks 1 and 2
            {"factors": [X], "top_n": 2, "hold_rank": 5, "backups": 2},
            {"x": [[8, 7, 6, 5, 4, 3, 2, 1]]},
            held=[[4], [5], [4, 5], [2, 3, 4], [0, 1], [6, 7]],
        ),
        _case("two rounds of max_weight", three | FORMULA | {"max_weight": 0.45}, {"x": [[6, 5, 4, 3, 2, 1]], "formula": [shares]}),
        _case("max_weight cuts every target", {"factors": [X], "top_n": 2, "weighting": "score", "max_weight": 0.3}, {"x": [[3, 2, 1]]}),
        _case("max_weight fits exactly", {"factors": [X], "top_n": 4, "weighting": "score", "max_weight": 0.25}, {"x": [[4, 3, 2, 1]]}),
        _case("max_weight below an equal slot", {"factors": [X], "top_n": 4, "max_weight": 0.2}, {"x": [[4, 3, 2, 1, 0]]}),
        _case("a formula without a use", three | FORMULA, {"x": [[6, 5, 4, 3]], "formula": [[0.0, -1.0, NAN, np.inf]]}),
        _case("no factor", {"weighting": "equal"}, {}, n=7, traded=[[1, 0, 1, 1, 0, 1, 1]]),
        _case(
            "weights that sum with a rest",  # Python's sum of 0.1, 0.3 and 0.7 is compensated
            {"factors": [X | {"weight": 0.1}, Y, Z], "top_n": 4, "weighting": "score"},
            {"x": [[1, 2, 3, 4, 5]], "y": [[2, 1, 5, 4, 3]], "z": [[5, 3, 1, 2, 4]]},
        ),
        _case(
            "a group passes on its members' passes",  # a member without a value is no pass
            {"filters": [{"name": "g", "mode": "any", "conditions": [{"name": "a", "expr": UP}, {"name": "b", "expr": UP}]},
                         {"name": "h", "conditions": [{"name": "c", "expr": UP}, {"name": "d", "expr": UP}]}]},
            {"a": [[1, 0, -1, -1, 1]], "b": [[0, 1, 1, -1, 1]], "c": [[1, 1, 1, 1, -1]], "d": [[1, 1, 1, 1, 1]]},
        ),
        _case("more slots than a float counts", {"factors": [X], "top_n": 2**53 + 1}, {"x": [[2, 1, 3]]}),  # 1/n rounded once
    ]  # fmt: skip


def _drawn() -> list[dict]:
    """Cases from a fixed seed: up to 5,000 stocks, values that tie or do not, and holdings at every rank."""
    rng = np.random.default_rng(SEED)
    found = []
    for k, n in enumerate([2, 5, 9, 30, 61, 130, 300] * 20 + [1100, 5000]):
        ranked = int(rng.integers(1, 4))
        form = {
            "factors": [X, Y, Z][:ranked],
            "top_n": int(rng.choice([1, 2, 5, 10, 40])),
            "backups": int(rng.integers(4)),
        }
        form["factors"] = [f | {"weight": float(rng.choice([0.1, 0.3, 0.7, 1.0, 3.3]))} for f in form["factors"]]
        grids = {f["name"]: _values(rng, (2, n)) for f in form["factors"]}
        weighting = ("equal", "score", "formula")[k % 3]
        if weighting == "formula":
            form |= FORMULA
            grids["formula"] = np.where(
                rng.random((2, n)) < 0.05, NAN, rng.random((2, n)) * 10.0 ** rng.integers(-3, 4, (2, n))
            )
        form["weighting"] = weighting
        if rng.random() < 0.6:
            form["hold_rank"] = form["top_n"] + int(rng.integers(1, 9))
        if rng.random() < 0.6:
            form["max_weight"] = float(rng.choice([0.03, 0.1, 0.15, 0.34, 0.6]))
        if rng.random() < 0.5:
            form["filters"] = [{"name": "f", "expr": UP}]
            grids["f"] = rng.choice([1, 1, 1, 0, -1], (2, n))
        traded = rng.random((2, n)) < 0.95
        held = [np.flatnonzero(rng.random(n) < share).tolist() for share in (0.0, 0.1, 0.5)]
        found.append(_case(f"drawn {k}", form, grids, n=n, traded=traded, held=held))
    return found  # fmt: skip


def _values(rng: np.random.Generator, shape: tuple[int, int]) -> np.ndarray:
    """A factor's values, one in ten missing: any float, or one of five so that most tie."""
    values = rng.standard_normal(shape) if rng.random() < 0.5 else rng.integers(0, 5, shape).astype(float)
    return np.where(rng.random(shape) < 0.1, NAN, values)


def _case(name: str, form: dict, grids: dict, *, n: int | None = None, traded=None, held=((),)) -> dict:
    """The section of grids, every stock in the universe, and the choice of each of its days with each set of columns
    held."""
    strategy = Strategy.from_form(form)
    numbers = {f.name for f in strategy.factors} | {"formula"}
    grids = {key: np.asarray(grid, dtype=float if key in numbers else np.int8) for key, grid in grids.items()}
    shape = next((grid.shape for grid in grids.values()), (1, n))
    grids["universe"] = np.ones(shape, dtype=np.int8)
    traded = np.ones(shape, dtype=bool) if traded is None else np.asarray(traded, dtype=bool)
    section = cross_section(strategy, grids, np.arange(shape[0]), np.ones(shape, dtype=bool), traded)
    return {
        "name": name,
        "strategy": encode(form),
        **_section(strategy, section),
        "choices": _choices(strategy, section, held),
    }


def _section(strategy: Strategy, section) -> dict:
    """Every field of a Section, and its percentiles, row by row."""
    return {
        "rows": section.rows.tolist(),
        "columns": section.scored.shape[1],
        "steps": [[name, _ints(grid)] for name, grid in section.steps.items()],
        "groups": [step.name for step in strategy.steps() if step.expr is None],
        "factors": [[name, _bits(grid)] for name, grid in section.factors.items()],
        "formula": None if section.formula is None else _bits(section.formula),
        "values": [[name, _bits(grid)] for name, grid in section.values.items()],
        **{name: _ints(getattr(section, name)) for name in ("listed", "traded", "eligible", "scored", "rank", "order")},
        "score": _bits(section.score),
        "percentiles": [[name, *map(_bits, pair)] for name, pair in percentiles(strategy, section).items()],
    }


def _choices(strategy: Strategy, section, held) -> list[dict]:
    """choose on every row of section with each set of columns held: masks as columns, a weight for each target."""
    found = []
    for i in range(len(section.rows)):
        for columns in map(list, held):
            mask = np.zeros(section.scored.shape[1], dtype=bool)
            mask[columns] = True
            found.append({"row": i, **_choice(choose(strategy, section, i, mask))})
    return found


def _choice(choice) -> dict:
    """A choice's masks as columns, and a weight for each target."""
    masks = ("held", "target", "capped", "backup", "slots")
    found = {name: np.flatnonzero(getattr(choice, name)).tolist() for name in masks}
    return found | {
        "raw_weight": _bits(choice.raw_weight),
        "weight": _bits(choice.weight),
        "cash": _bits(choice.cash)[0],
    }


def _add_beijing(store: Store) -> None:
    """Commit BEIJING: SOURCE's bars from their listing on."""
    tables = {
        name: store.read_table(name).filter(pl.col("code") == SOURCE) for name in ("bars", "daily_status", "securities")
    }
    for code, day in BEIJING.items():
        rows = {name: frame.with_columns(code=pl.lit(code)) for name, frame in tables.items()}
        listed = {"exchange": pl.lit("BJ"), "board": pl.lit("bse"), "first_date": pl.lit(day), "list_date": pl.lit(day)}
        rows["securities"] = rows["securities"].with_columns(**listed)
        rows |= {name: rows[name].filter(pl.col("date") >= day) for name in ("bars", "daily_status")}
        store.commit({}, upsert=rows, reason="demo")  # fmt: skip


def _select(store: Store, cache: Path) -> dict:
    """select's section and each decision's choice for every strategy, the roots it evaluates, and what it refuses."""
    panel = load_panel(store=store, cache_dir=cache)
    rows, cases = [day for day in DAYS if day < len(panel.dates)], []
    for name, form in [*examples(), *((f"own:{name}", form) for name, form in OWN.items())]:
        strategy = Strategy.from_form(form | {"anchor": None})
        section = select(strategy, panel, rows, values=True)
        held = ((), range(0, len(panel.codes), 4))
        cases.append(
            {
                "name": name,
                "strategy": encode(strategy.form),
                "roots": [[root, expr.key] for root, expr in expressions(strategy).items()],
                **_section(strategy, section),
                "choices": _choices(strategy, section, held),
            }
        )
        assert list(section.steps)[: len(pool_items(strategy)) + 1] == ["universe", *pool_items(strategy)]
    return {
        "codes": panel.codes.tolist(),
        "rows": rows,
        "cases": cases,
        "refused": [_refused(name, form, panel, rows) for name, form in REFUSED.items()],
        "comparisons": [[encode(form), _comparison(form)] for form in COMPARISONS],
    }


def _refused(name: str, form: dict, panel, rows: list[int]) -> dict:
    try:
        select(Strategy.from_form(form), panel, rows)
    except SpecError as error:
        return {
            "name": name,
            "strategy": encode(form),
            "code": error.code,
            "loc": list(error.loc),
            "message": error.message,
        }
    raise AssertionError(f"{name}: Python admits a Beijing stock")


def _comparison(form: object) -> list | None:
    """[side's key, op, threshold, threshold_hi] of a simple comparison."""
    found = comparison(from_form(form))
    if found is None:
        return None
    high = found.threshold_hi
    return [
        found.side.key,
        found.op,
        *_bits(np.array([found.threshold])),
        None if high is None else _bits(np.array([high]))[0],
    ]


def _bits(values: np.ndarray) -> list[int | None]:
    """Each float64's bits, row by row; None for NaN."""
    values = np.asarray(values, dtype="<f8").ravel()
    return [None if missing else bits for bits, missing in zip(values.view("<u8").tolist(), np.isnan(values).tolist())]


def _ints(values: np.ndarray) -> list[int]:
    return np.asarray(values).astype(np.int64).ravel().tolist()
