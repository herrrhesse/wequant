"""Backtests that Python runs and records on synthetic data, for what the App makes of the records an export converts
(tools.app_export.runs): both engines, every sell rule, every reason to sell but a full account, every rule for
delistings, weights cut to their limit, a run without a benchmark, one that buys nothing, one on anomalous data,
backups, holdings a sell rule keeps though they have no score, and settings the App would refuse to run with; for the
lists a saved strategy's, a pinned one, some of the same time, one whose data version is gone, two from before version
names were noted (one of them on that version), and one with a warning of the service's.
"""

from __future__ import annotations

import datetime as dt
import json
import math
from collections.abc import Callable
from pathlib import Path
from unittest import mock

import polars as pl

from wequant import service
from wequant.account.execution import DELISTING
from wequant.backtest.anomalies import CHANNELS
from wequant.data.store import Store
from wequant.runs import Archive, Run
from wequant.runs.archive import RUNS
from wequant.runs.causes import CAUSES, with_causes
from wequant.runs.record import PROVENANCE
from wequant.service import runs as service_runs
from wequant.storage import settings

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
KEPT = {"factors": [GAIN], "top_n": 5, "period": "day", "sell": {"min_hold_days": 10}}  # without a score too
DEMO = {name: {"strategy": strategy, **WINDOW} for name, strategy in DEMO.items()}
DEMO["buffered"]["benchmark"] = None
DEMO["stops"]["data"] = {"anomalies": "exclude_day"}
SHORT = {"start": "2024-09-02", "end": "2024-12-31"}
SAVED = {"saved": {"id": "demo-momentum"}, **SHORT}  # demo's library has its content three times
DEMO |= {"pinned": SAVED, "unnamed": SAVED | {"cash": 5e5}, "old data": SAVED | {"data_version": 1}}
DEMO["same time"] = SAVED | {"cash": 2.5e5, "data": {"anomalies": "exclude_day", "exclude_suspicious": True}}
DEMO["unnamed old data"] = DEMO["unnamed"] | {"data_version": 1}
DEMO |= {"kept": {"strategy": KEPT, **SHORT}, "kept by score": {"strategy": KEPT | {"weighting": "score"}, **SHORT}}
EVERY = {"strategy": {"factors": [{"name": "price", "expr": "close"}], "top_n": 14, "period": "day"}}
LEAVERS = {rule: EVERY | {"execution": {"delisting": rule}, "benchmark": None} for rule in DELISTING}
MARKET = {"market": {"strategy": CHOSEN, **SHORT}}  # on data without most of it: a warning of the service's own
ONLY_PYTHON = {  # one for each of the App's limits (wq_core::account::execution), and an int beyond 64 bits
    "rate": {"execution": {"commission_rate": 0.00030018952546174174}},
    "slippage": {"execution": {"slippage_bps": 0.12345678901234568}},
    "minimum": {"execution": {"min_commission": 2e12}},
    "cash": {"cash": 2e12},
    "integer": {"strategy": CHOSEN | {"top_n": 2**63}},
}
MARKET |= {name: MARKET["market"] | changes for name, changes in ONLY_PYTHON.items()}
FORMS = {"demo": DEMO, "leavers": LEAVERS, "csi300": MARKET}
TIMES = [f"2025-12-{day:02d}T0{day % 7}:30:00+00:00" for day in (3, 1, 9, 5, 7, 2, 8, 4, 6, 6, 6, 1, 2)]  # some at once
UNSEEN = {"exit_slots", "unrecorded"}  # tested by hand in wq-core (backtest::causes)
UNKNOWN = ["0123456789abcdef", "../strategies"]

LIMITS = {"csi300": 1e-9}  # GB: the runs of that home are beyond it

KINDS = {"filled", "partial", "rejected", "cash", "lot", "no_bar", "limit_up", "write_down", "exit", "target", "backup"}
KINDS |= {"buy", "keep", "sell", "wait", "universe", "filter", "no_score", "rank", "signal", "fill", "valuation"}
KINDS |= {"stop_loss", "take_profit", "trailing_stop", "max_hold", "sell_formula", "capped", "unscored", "unweighted"}


def save(homes: dict[str, Path], context: Callable[[Path], service.Context]) -> None:
    """Archive the runs of FORMS in homes, one of demo's pinned, with fixed times and code versions, let demo's first
    version go, which one of its runs read, and set LIMITS."""
    seen = set()
    for home, forms in FORMS.items():
        archive = Archive(homes[home] / RUNS)
        for n, (name, form) in enumerate(forms.items()):
            request = service.BacktestRequest.model_validate(form)
            run_id = service.backtest(request, context(homes[home])).run_id
            path = archive.path(run_id) / PROVENANCE
            made = json.loads(path.read_text("utf-8")) | {"created_at": TIMES[n], "code_version": f"{n:07x}"}
            if name in ("unnamed", "unnamed old data"):
                del made["store_version_name"]
            if name == "pinned":
                settings.change(homes[home], lambda now, id=run_id: {"pinned_runs": (id,)})
            path.write_text(json.dumps(made), "utf-8")
            seen |= _kinds(archive.load(run_id))
    if missing := KINDS - seen:
        raise AssertionError(f"no run has {sorted(missing)}")
    Store(homes["demo"]).cleanup(keep=1, dry_run=False)
    limit(homes)


def limit(homes: dict[str, Path]) -> None:
    """Set LIMITS in homes, Python's or the App's."""
    for home, gigabytes in LIMITS.items():
        settings.change(homes[home], lambda now, gigabytes=gigabytes: {"runs_limit_gb": gigabytes})


def write(out: Path, homes: dict[str, Path]) -> None:
    """Into out what Python has in each run of the homes, <id>.json."""
    out.mkdir(parents=True)
    for home, forms in FORMS.items():
        archive = Archive(homes[home] / RUNS)
        for run_id in _ids(archive):
            run = archive.load(run_id)
            metrics = archive.files(run_id)["metrics.json"].decode()
            warnings = [[code, text, params] for code, (text, params) in run.warnings.items()]
            found = {"home": home, "metrics": metrics, "warnings": warnings, "tables": contents(run)}
            (out / f"{run_id}.json").write_text(json.dumps(found, allow_nan=False), "utf-8")


def asked(home: Path) -> list[tuple[str, dict]]:
    """Requests about home's runs: lists in pages and of one strategy, each run by itself, and pairs of them."""
    ids = _ids(Archive(home / RUNS))
    first = service.runs_list(service.RunsListRequest(), service.Context(home)).rows[0]
    pages = [{}, {"limit": 2}, {"limit": 3, "offset": 2}, {"offset": 100}]
    pages += [{"strategy_hash": first.strategy_hash, "limit": 1}, {"strategy_hash": "0" * 16}]
    found = [("runs_list", page) for page in pages]
    found += [(operation, {"id": id}) for operation in ("runs_show", "runs_report") for id in [*ids, *UNKNOWN]]
    found += [*_parts(home, ids), ("storage_usage", {})]
    pairs = [*zip(ids, [*ids[1:], ids[0]]), *((ids[0], id) for id in (ids[0], *UNKNOWN)), tuple(UNKNOWN)]
    return found + [("runs_diff", {"a": a, "b": b}) for a, b in pairs]


def _parts(home: Path, ids: list[str]) -> list[tuple[str, dict]]:
    """Requests for each run's orders, all of them; its first and last day and one of every kind; its uses of anomalous
    data; and for filters, of the run with the most orders."""
    archive, found, causes = Archive(home / RUNS), [], set()
    orders = {id: with_causes(archive.load(id)) for id in ids}
    for id, placed in orders.items():
        run = archive.load(id)
        found += [("runs_orders", {"id": id, "limit": 500, "offset": n}) for n in range(0, placed.height + 1, 500)]
        found += [("runs_day", {"id": id, "date": day.isoformat()}) for day in _days(run, placed)]
        found.append(("runs_anomalies", {"id": id}))
        causes |= set(placed["cause"])
    if home.name == "demo" and (missing := set(CAUSES) - UNSEEN - causes):
        raise AssertionError(f"no order was placed for {sorted(missing)}")
    most = max(ids, key=lambda id: orders[id].height)
    code, days = orders[most]["code"][0], orders[most]["date"].unique().sort()
    span = {"start": days[1].isoformat(), "end": days[len(days) // 2].isoformat()}
    asked = [{"code": code}, {"code": ""}, {"status": "rejected"}, {"side": "sell", "limit": 7, "offset": 7}, span]
    asked += [span | {"code": code, "side": "buy", "status": "filled"}, {"code": "600000.XX"}, {"offset": 10**6}]
    found += [("runs_orders", {"id": most} | one) for one in asked]
    found += [("runs_day", {"id": most, "date": day}) for day in ("2023-06-03", "1999-01-04", "2100-01-04")]
    used = max(ids, key=lambda id: archive.load(id).anomalies.height)
    uses = archive.load(used).anomalies
    asked = [{"channel": channel} for channel in CHANNELS] + [{"limit": 1, "offset": 1}, {"code": ""}, {"code": code}]
    asked += [{"code": uses["code"][0], "channel": uses["channel"][0]}] if uses.height else []
    found += [("runs_anomalies", {"id": used} | one) for one in asked]
    found += [("runs_day", {"id": id, "date": "2024-09-02"}) for id in UNKNOWN]
    return found + [(operation, {"id": id}) for operation in ("runs_orders", "runs_anomalies") for id in UNKNOWN]


def _days(run: Run, placed: pl.DataFrame) -> list[dt.date]:
    """The run's base day and last day, the first day of an order of each cause and the first of each kind of decision
    about a stock, and the first a sell rule keeps one without a score."""
    kinds = run.detail.filter(pl.col("held") | (pl.col("action") != "none")).unique(
        ["action", "sell_kind"], keep="first"
    )
    firsts = [placed.unique("cause", keep="first")["date"], kinds["date"], run.picks["date"].head(1)]
    firsts.append(_unscored(run)["date"].head(1))
    ends = [run.ledger.daily["date"][0], run.ledger.daily["date"][-1]]
    return sorted({*ends, *(day for column in firsts for day in column)})


def _unscored(run: Run) -> pl.DataFrame:
    """The targets a sell rule keeps though they have no score that day."""
    return run.picks.filter(pl.col("score").is_nan())


def mended() -> mock._patch:
    """Python with its runs_day mended, which fails (INTERNAL) on a day with such a target: no score is null."""
    row = service_runs.DecisionRow

    def without_nan(score: float | None, **others: object) -> service_runs.DecisionRow:
        return row(score=None if score is None or math.isnan(score) else score, **others)

    return mock.patch.object(service_runs, "DecisionRow", without_nan)


def changes(home: Path) -> list[tuple[str, dict]]:
    """Requests that change home's runs, each made in the home the ones before it leave ({home} is its path): pins,
    copies in files, deletions, and a clean-up once the limit is lower than what they take."""
    pinned = settings.load(home)[0].pinned_runs[0]
    rows = service.runs_list(service.RunsListRequest(), service.Context(home)).rows
    newest, second, third, *_, oldest = (row.id for row in rows if row.id != pinned)
    found = [(f"runs_{change}", {"id": id}) for change in ("pin", "delete", "export") for id in UNKNOWN]
    pins = [(second, True), (oldest, True), (second, True), (pinned, False), (newest, False)]
    found += [("runs_pin", {"id": id, "pinned": now}) for id, now in pins]
    found += [("runs_list", {}), ("runs_export", {"id": oldest})]
    found += [("runs_export", {"id": third, "path": "{home}/mine/a copy.wqrun"})]
    found += [("runs_import", {"path": "{home}/mine/none.wqrun"})]
    found += [("runs_delete", {"id": id}) for id in (second, second, newest)]
    found += [
        ("settings_show", {}),
        ("settings_update", {"runs_limit_gb": 1e-9}),
        ("runs_list", {}),
        ("storage_usage", {}),
    ]
    found += [("storage_cleanup", {"dry_run": True}), ("storage_cleanup", {}), ("storage_usage", {})]
    return found + [("runs_list", {}), ("runs_show", {"id": third})]


def of_the_app(operation: str, answer: dict, home: Path) -> None:
    """Make Python's answer about runs of home the one the App must give: converted, they cannot be run again, those by
    sell rules are of an engine the App has corrected since (outdated), and a report names the data version as the run
    noted it, also once it is gone."""
    if operation == "runs_list" and "rows" in answer:
        for row in answer["rows"]:
            _convert(row)
    if operation == "runs_show" and "rerunnable" in answer:
        _convert(answer)
    if operation == "runs_report" and "report" in answer:
        archive = Archive(home / RUNS)
        version, name = archive.load(answer["id"]).store_version, archive.notes(answer["id"]).get("store_version_name")
        if name is not None:
            answer["report"] = answer["report"].replace(f"- Store v{version} (", f"- Store {name} (")


def beyond_64_bits(operation: str, answer: dict) -> bool:
    """Whether the answer would hold an int the App's cannot: it has the strategy in it."""
    return operation == "runs_show" and (answer.get("strategy", {}).get("top_n") or 0) >= 2**63


def _convert(run: dict) -> None:
    fields = list(run.items())
    after, engine = list(run).index("pinned") + 1, run["engine"]
    run.clear()
    marks = [("from_python", True)] + [("outdated", True)] * (engine == "holding")
    run.update([*fields[:after], *marks, *fields[after:]])
    run["rerunnable"] = False


def _ids(archive: Archive) -> list[str]:
    return sorted(path.name for path in archive.root.iterdir())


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
    found |= {"capped"} if (run.picks["raw_weight"] > run.picks["weight"]).any() else set()
    unscored = _unscored(run)
    found |= {"unweighted"} if unscored["weight"].null_count() else set()
    return found | ({"unscored"} if unscored.height else set())
