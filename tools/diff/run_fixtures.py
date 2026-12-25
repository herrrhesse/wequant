"""Backtests that Python runs and records on synthetic data, for what the App makes of the records an export converts
(tools.app_export.runs): both engines, every sell rule, every reason to sell but a full account, every rule for
delistings, weights cut to their limit, a run without a benchmark, one that buys nothing, one on anomalous data, and
backups.
"""

from __future__ import annotations

import json
from pathlib import Path

import polars as pl

from tools.app_export import runs
from wequant.account.execution import DELISTING
from wequant.backtest import run_form
from wequant.data.store import Store
from wequant.runs import Archive, Run
from wequant.runs.archive import RUNS

MOMENTUM = {"name": "mom20", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]}
GAIN = {"name": "gain", "expr": {"text": "LN(C - REF(C, 3))"}}  # no value for a stock that did not rise
RISING = {"name": "rising", "expr": {"text": "C > MA(C, 5)"}}
EITHER = {"name": "either", "mode": "any", "conditions": [RISING, {"name": "active", "expr": {"text": "V > 0"}}]}
WEEKLY = {"name": "falling week", "expr": {"text": "C < REF(C, 1)", "period": "week"}}
CHOSEN = {"factors": [MOMENTUM], "top_n": 5}
WINDOW = {"start": "2023-06-01", "end": "2024-12-31"}
DEMO = {
    "pool": {"pool": {"exclude_st": True, "boards": ["main"]}, "filters": [EITHER]},
    "gain": {"factors": [GAIN], "top_n": 8, "filters": [RISING], "max_weight": 0.12, "band": 0.05, "backups": 3},
    "buffered": CHOSEN | {"hold_rank": 12, "period": "day", "every": 3},
    "nothing": CHOSEN | {"filters": [{"name": "never", "expr": {"text": "C < 0"}}]},
    "stops": CHOSEN
    | {
        "period": "day",
        "hold_rank": 9,
        "sell": {"stop_loss": 0.04, "take_profit": 0.06, "max_hold_days": 15, "min_hold_days": 10},
    },
    "rules": CHOSEN | {"period": "month", "sell": {"mode": "rules", "trailing_stop": 0.05, "sell_when": WEEKLY}},
}
DEMO = {name: {"strategy": strategy, **WINDOW} for name, strategy in DEMO.items()}
DEMO["buffered"]["benchmark"] = None
DEMO["stops"]["data"] = {"anomalies": "exclude_day"}
EVERY = {"strategy": {"factors": [{"name": "price", "expr": "close"}], "top_n": 14, "period": "day"}}
LEAVERS = {rule: EVERY | {"execution": {"delisting": rule}, "benchmark": None} for rule in DELISTING}

KINDS = {"filled", "partial", "rejected", "cash", "lot", "no_bar", "limit_up", "write_down", "exit", "target", "backup"}
KINDS |= {"buy", "keep", "sell", "wait", "universe", "filter", "no_score", "rank", "signal", "fill", "valuation"}
KINDS |= {"stop_loss", "take_profit", "trailing_stop", "max_hold", "sell_formula", "capped"}


def write(out: Path, homes: dict[str, Path], scratch: Path) -> None:
    """Run DEMO and LEAVERS on the homes demo and leavers, which stay as they are; into out/runs the records as an
    export converts them, <id>.wqrun, and into out what Python has in each, <id>.json."""
    (out / RUNS).mkdir(parents=True)
    seen = set()
    for home, forms in (("demo", DEMO), ("leavers", LEAVERS)):
        store, archive = Store(homes[home]), Archive(scratch / home / RUNS)
        for name, form in forms.items():
            run_id = archive.save(run_form(form, store=store, cache_dir=scratch / home / "cache"))
            run = archive.load(run_id)
            (out / RUNS / f"{run_id}{runs.EXTENSION}").write_bytes(runs.record(run, archive.notes(run_id)))
            metrics = archive.files(run_id)["metrics.json"].decode()
            warnings = [[code, text, params] for code, (text, params) in run.warnings.items()]
            found = {"name": name, "metrics": metrics, "warnings": warnings, "tables": contents(run)}
            (out / f"{run_id}.json").write_text(json.dumps(found, allow_nan=False), "utf-8")
            seen |= _kinds(run)
    if missing := KINDS - seen:
        raise AssertionError(f"no run has {sorted(missing)}")


def contents(run: Run) -> dict:
    """The rows of the run's tables by name, as the App keeps them: of detail the held and the picked stocks."""
    tables = {name: getattr(run.ledger, name) for name in ("daily", "positions", "orders", "delisted")}
    tables |= {name: getattr(run, name) for name in ("picks", "funnel", "detail", "anomalies", "exits")}
    found = {name: _rows(table) for name, table in tables.items() if table is not None}
    picked = {(day, code) for day, code, *_ in found["picks"]}
    held = run.detail.columns.index("held")
    found["detail"] = [row for row in found["detail"] if row[held] or (row[0], row[1]) in picked]
    return found | {"verdicts": run.detail.columns[2 : run.detail.columns.index("scored")]}


def _rows(table: pl.DataFrame) -> list[list]:
    """Its rows: a day as days since 1970-01-01, a float as its bits, NaN as null."""
    columns = [_plain(column) for column in table]
    return [list(row) for row in zip(*columns)]


def _plain(column: pl.Series) -> list:
    if column.dtype == pl.Date:
        return column.cast(pl.Int32).to_list()
    if column.dtype != pl.Float64:
        return column.to_list()
    bits = column.fill_null(float("nan")).to_numpy().view("uint64").tolist()
    return [None if missing else value for value, missing in zip(bits, column.fill_nan(None).is_null())]


def _kinds(run: Run) -> set[str]:
    """What the run's rows are of, of what KINDS names."""
    columns = [run.ledger.orders["status"], run.ledger.orders["reason"], run.ledger.delisted["treatment"]]
    columns += [run.picks["role"], run.detail["action"], run.detail["sell_kind"], run.anomalies["channel"]]
    columns += [] if run.exits is None else [run.exits["rule"]]
    found = {str(value) for column in columns for value in column.unique() if value is not None}
    return found | ({"capped"} if (run.picks["raw_weight"] > run.picks["weight"]).any() else set())
