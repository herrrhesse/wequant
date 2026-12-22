"""The fixture of wq-core's decision tables (frames.json) and decision rows (decisions.json).

frames.json: Python's picks, funnel, detail, stocks and rejects frames for sections and choices made here: a named case
for each rule that is easily lost in another language, then cases drawn from a fixed seed, choices under the sell rules
among them (forced and blocked stocks), which the App does not make yet but its tables must hold. A column is its name
and values: a float its bits or "nan", a null None, a day its text.

decisions.json: decision_rows and upcoming on drawn calendars with holidays.

Run: uv run python -m tools.fixtures frames
"""

from __future__ import annotations

import datetime as dt
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import polars as pl

from tools.diff.core_fixtures import encode
from tools.diff.section_fixtures import _bits, _choice, _dump, _section
from wequant.strategy import (
    Strategy,
    choose,
    cross_section,
    decision_rows,
    detail_frame,
    funnel_frame,
    picks_frame,
    rejects_frame,
    stack,
    stocks_frame,
)
from wequant.strategy.compile import pool_items
from wequant.strategy.schedule import upcoming

SEED = 6
NAN, INF = float("nan"), float("inf")
FIRST = np.datetime64("2024-01-02")
UP, HIGH = {"text": "C > O"}, ["GT", "close", 5.0]  # HIGH is a simple comparison: its value side is shown
X, Y = {"name": "x", "expr": "close"}, {"name": "y", "expr": "open", "prefer": "low"}
FORMULA = {"weighting": "formula", "formula": "amount"}
POOL = {"index": "000300.SH", "exclude_st": True, "min_list_days": 60}
GROUP = {"name": "g", "mode": "any", "conditions": [{"name": "a", "expr": HIGH}, {"name": "b", "expr": UP}]}
OFF = {"name": "d", "expr": UP, "enabled": False}
ALL = {"name": "h", "conditions": [{"name": "c", "expr": UP}, OFF, {"name": "e", "expr": HIGH}]}


def write(out: Path) -> None:
    """Write the fixture into out."""
    _dump(out / "frames.json", [*_named(), *_drawn()])
    _dump(out / "decisions.json", _decisions())


def _frames(strategy: Strategy, section, choices: list, panel) -> dict:
    """Python's frames for a section and its rows' choices; the stocks and rejects of each row."""
    choice, rows = stack(choices), range(len(section.rows))
    return {
        "picks": _columns(picks_frame(section, choice, panel)),
        "funnel": _columns(funnel_frame(strategy, section, choice, panel)),
        "detail": _columns(detail_frame(strategy, section, choice, panel)),
        "stocks": [_columns(stocks_frame(strategy, section, choice, panel, i)) for i in rows],
        "rejects": [_columns(rejects_frame(strategy, section, panel, i)) for i in rows],
    }


def _named() -> list[dict]:
    """A case for each rule, on one day unless it says otherwise."""
    three = {"factors": [X], "top_n": 3, "backups": 2}
    return [
        _case(
            "targets by rank, then backups by rank, day after day",  # neither in column order
            three | {"weighting": "score", "max_weight": 0.45},
            {"x": [[1, 9, 5, 7, 3, 8, 2], [9, 1, 2, 3, 4, 5, 6]]},
        ),
        _case("equal scores: the lower column first", three, {"x": [[2, 1, 2, 1, 2, 2, 1]]}),
        _case("no stock scored", three, {"x": [[NAN, NAN, INF]]}),
        _case("neither pool, filter, factor nor top_n", {}, {}, n=4, traded=[[1, 0, 1, 1]], listed=[[1, 1, 0, 1]]),
        _case(
            "every level turns away one that fails and one without a value",  # and the last two pass
            three | {"pool": POOL, "filters": [GROUP, {"name": "up", "expr": HIGH}], "factors": [X, Y]},
            _staircase(["universe", "index", "exclude_st", "min_list_days", "a", "b", "up"], 14)
            | {"x": [[1] * 14 + [2, 3]], "y": [[3] * 14 + [2, 1]]},
            values={"a": [[4.0] * 16], "up": [[*range(12), NAN, INF, 6.0, 7.0]]},
        ),
        _case(
            "the first level failed is the one named",  # not listed; no bar; fails two pool items; fails a filter too
            three | {"pool": POOL, "filters": [{"name": "up", "expr": UP}]},
            {
                "index": [[1, 1, 0, 1, 1]],
                "exclude_st": [[1, 1, -1, 1, 1]],
                "up": [[0, 0, 0, 0, 1]],
                "x": [[1, 2, 3, NAN, 5]],
            },
            listed=[[0, 1, 1, 1, 1]],
            traded=[[0, 0, 1, 1, 1]],
        ),
        _case(
            "what is missing at scored: the first factor, else the formula",  # whose 0 and -1 are values that fail
            {"factors": [X, Y], "top_n": 1} | FORMULA,
            {
                "x": [[NAN, INF, 1, 1, 1, 1, 1, 2]],
                "y": [[NAN, 1, NAN, 1, 1, 1, 1, 1]],
                "formula": [[1, 1, 0, NAN, 0, -1, INF, 1]],
            },
        ),
        _case(
            "a group's members are counted within the pool and narrow nothing",
            {"filters": [GROUP, ALL], "factors": [X], "top_n": 2},
            {
                "a": [[1, 0, 0, -1, 1]],
                "b": [[0, 1, 0, 1, 1]],
                "c": [[1, 1, 1, 0, 1]],
                "e": [[1, 0, 1, 1, 1]],
                "x": [[1, 2, 3, 4, 5]],
            },
            values={"a": [[6, 1, 2, NAN, 7]], "e": [[8, 3, 9, 9, 9]]},
        ),
        _case(
            "every action and sell reason, in their order",  # as tests/strategy/test_detail.py
            {"pool": {"exclude_st": True}, "filters": [{"name": "ok", "expr": UP}]}
            | {"factors": [X], "top_n": 1, "hold_rank": 2},
            {
                "universe": [[0, 1, 0, 1, 1, 1, 1, 1, -1, 1]],
                "exclude_st": [[1, 0, 0, 1, 1, 1, 1, 1, -1, 1]],
                "ok": [[1, 1, 1, 0, 1, 1, 1, 1, -1, 1]],
                "x": [[9, 9, 9, 9, NAN, 3, 2, 1, NAN, 0.5]],
            },
            traded=[[1, 1, 1, 1, 1, 1, 1, 1, 0, 1]],
            held=[range(9)],
        ),
        _case("a rank beyond top_n without hold_rank", {"factors": [X], "top_n": 1}, {"x": [[1, 3, 2]]}, held=[[0, 1]]),
        _case(
            "a group sold by, its member named nowhere",
            {"filters": [GROUP], "factors": [X], "top_n": 1},
            {"a": [[0, 1]], "b": [[0, -1]], "x": [[2, 1]]},
            held=[[0, 1]],
        ),
        _case(
            "a forced holding without a score",  # a target without a rank, a score or a weight
            three | {"weighting": "score"},
            {"x": [[3, NAN, 1, 2, 5]]},
            held=[[1, 2]],
            forced=[1],
        ),
        _case("a blocked stock is sold by rank", three, {"x": [[3, 5, 1, 2, 4]]}, held=[[0, 1]], blocked=[1]),
    ]


def _staircase(names: list[str], n: int) -> dict:
    """Verdicts of names on n + 2 stocks: level k fails on stock 2k and has no value on 2k + 1, every other passes; but
    a and b, a group's members, fail together."""
    grids = {}
    for k, name in enumerate(names):
        row = [1] * (n + 2)
        row[2 * k : 2 * k + 2] = [0, -1]
        grids[name] = [row]
    grids["a"][0][8:12] = grids["b"][0][8:12] = [0, -1, -1, 0]
    return grids


def _drawn() -> list[dict]:
    """Cases from a fixed seed: up to three days and 40 stocks, every kind of step, and choices with and without
    holdings and sell rules."""
    rng = np.random.default_rng(SEED)
    found = []
    for k in range(240):
        shape = int(rng.integers(1, 4)), int(rng.choice([1, 3, 8, 40]))
        factors = [X, Y][: int(rng.integers(3))]
        top = None if not factors or rng.random() < 0.15 else int(rng.integers(1, 7))
        form = {
            "pool": [{}, {"index": "000300.SH"}, {"boards": ["main", "star"], "exclude_delisting": True}, POOL][k % 4],
            "filters": [f for f in ({"name": "up", "expr": HIGH}, GROUP, ALL) if rng.random() < 0.5],
            "factors": factors,
            "weighting": ("equal", "score" if factors else "equal", "formula")[k % 3],
        }
        form |= {} if top is None else {"top_n": top, "backups": int(rng.integers(4))}
        form |= FORMULA if form["weighting"] == "formula" else {}
        if top is not None and rng.random() < 0.6:
            form["hold_rank"] = top + int(rng.integers(1, 5))
        if rng.random() < 0.5:
            form["max_weight"] = float(rng.choice([0.1, 0.3, 0.6]))
        strategy = Strategy.from_form(form)
        verdicts = ["universe", *pool_items(strategy), *(s.name for s in strategy.steps() if s.expr is not None)]
        grids = {name: rng.choice([1, 0, -1], shape, p=[0.86, 0.09, 0.05]) for name in verdicts}
        numbers = [f["name"] for f in factors] + ["formula"] * (form["weighting"] == "formula")
        grids |= {name: _numbers(rng, shape) for name in numbers}
        masks = {name: rng.random(shape) < 0.93 for name in ("listed", "traded")}
        sides = {name: _numbers(rng, shape) for name in verdicts if name in ("up", "a", "e")}
        held = [np.flatnonzero(rng.random(shape[1]) < share).tolist() for share in (0.0, 0.3)]
        rules = {name: np.flatnonzero(rng.random(shape[1]) < 0.2).tolist() for name in ("forced", "blocked")}
        rules = rules if k % 2 else {}
        found.append(_case(f"drawn {k}", form, grids, n=shape[1], values=sides, held=held, **masks, **rules))
    return found


def _numbers(rng: np.random.Generator, shape: tuple[int, int]) -> np.ndarray:
    """Values of which many tie, some are missing, infinite, 0 or negative."""
    chances = {NAN: 0.06, INF: 0.02, -1.0: 0.02, 0.0: 0.05, 1.0: 0.3, 2.0: 0.3, 3.5: 0.15, 0.1: 0.1}
    return rng.choice(list(chances), shape, p=list(chances.values()))


def _case(
    name: str,
    form: dict,
    grids: dict,
    *,
    n: int | None = None,
    values: dict | None = None,
    listed=None,
    traded=None,
    held=((),),
    forced=(),
    blocked=(),
) -> dict:
    """The section of grids on days of the panel that lie apart, and for each set of columns held (the forced ones of
    them forced, the blocked ones sold) each day's choice and every frame. What no grid says passes."""
    strategy = Strategy.from_form(form)
    conditions = [step.name for step in strategy.steps() if step.expr is not None]
    numbers = {f.name for f in strategy.factors} | {"formula"}
    shape = next((np.shape(grid) for grid in grids.values()), (1, n))
    every = {name: np.ones(shape, dtype=np.int8) for name in ("universe", *pool_items(strategy), *conditions)}
    grids = every | {key: np.asarray(grid, dtype=float if key in numbers else np.int8) for key, grid in grids.items()}
    masks = [np.ones(shape, dtype=bool) if mask is None else np.asarray(mask, dtype=bool) for mask in (listed, traded)]
    rows = 2 + 3 * np.arange(shape[0])
    sides = {key: np.asarray(grid, dtype=float) for key, grid in (values or {}).items()}
    section = cross_section(strategy, grids, rows, *masks, sides)
    codes = np.array([f"{600000 + col}.SH" for col in range(shape[1])])
    panel = SimpleNamespace(dates=FIRST + np.arange(rows[-1] + 1), codes=codes)
    decisions = []
    for columns in map(set, held):
        masks = [_mask(some, shape[1]) for some in (columns, columns & set(forced), set(blocked) - set(forced))]
        masks = masks if forced or blocked else masks[:1]
        with np.errstate(invalid="ignore"):  # a forced holding whose formula is infinite
            choices = [choose(strategy, section, i, *masks) for i in range(shape[0])]
        found = _frames(strategy, section, choices, panel)
        decisions.append({"choices": [_choice(choice) for choice in choices], **found})
    return {
        "name": name,
        "strategy": encode(form),
        "dates": _values(pl.Series(panel.dates)),
        "codes": codes.tolist(),
        **_section(strategy, section),
        "decisions": decisions,
    }


def _mask(columns: set[int], n: int) -> np.ndarray:
    return np.isin(np.arange(n), list(columns))


def _decisions() -> list[dict]:
    """decision_rows and upcoming on weekdays without some holidays, for every period and several intervals."""
    rng = np.random.default_rng(SEED)
    found = []
    for k in range(150):
        first = np.datetime64("2023-06-01") + int(rng.integers(900))
        days = np.arange(first, first + int(rng.choice([1, 3, 30, 200, 500, 700, 900])))
        kept = np.is_busday(days) & (rng.random(len(days)) < rng.choice([1.0, 0.9]))
        dates = days[kept] if kept.any() else days[:1]
        period, every = ("day", "week", "month")[k % 3], int(rng.choice([1, 1, 2, 2, 3, 7, 10**6]))
        base, last = int(rng.integers(len(dates))), int(rng.integers(len(dates) + 1))
        start, count = int(rng.integers(len(dates) + 1)), int(rng.integers(1, 21))
        found.append(
            {
                "dates": (dates - np.datetime64("1970-01-01")).astype(int).tolist(),
                "period": period,
                "every": every,
                "base": base,
                "last": last,
                "rows": decision_rows(dates, base, last, period, every).tolist(),
                "first": start,
                "count": count,
                "upcoming": upcoming(dates, 0, period, every, start, count).tolist(),
            }
        )
    return found


def _columns(frame: pl.DataFrame) -> list[list]:
    """[name, values] of each column, in order."""
    return [[series.name, _values(series)] for series in frame]


def _values(series: pl.Series) -> list:
    """A column's values: a null None, a float its bits or "nan", a day its text."""
    if series.dtype == pl.Float64:
        found = zip(series.is_null().to_list(), _bits(series.fill_null(NAN).to_numpy()))
        return [None if null else "nan" if b is None else b for null, b in found]
    return [v.isoformat() if isinstance(v, dt.date) else v for v in series.to_list()]
