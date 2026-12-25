"""Fixtures for wq-core's accounts: the same markets, orders and targets given to Python's account, and what it answers
after every open, call and close, every float as its bits.

Run: uv run python -m tools.fixtures account

runs.json: random runs on small markets drawn from a fixed seed, no store behind them: stocks that do not trade for a
while, stand at a limit, go ex-date or leave the market, odd lots, cash that runs out, orders in several calls and
batches toward target weights. A few hold hundreds of stocks, so numpy's summation order shows.
metrics.json: the metrics.json text and the day, year and month views Python gives longer random accounts, and accounts
whose metrics have no value (EDGES), against a benchmark that may lack days or be absent.
golden/: the store of tests/account/golden.py in the App format, for the hand-computed run the Rust test repeats.
delistings/: a store with every way a stock leaves the market (LEAVERS) in the App format; delistings.json holds the
day, approximation and kind Python gives each on several panels, and a run on each panel under every delisting rule.

Synthetic data only; generated, not committed (D20). A market or an order Python's trade_target fails on although a
holding only had to stay as it is (_kept_without_price) is run again with that holding left alone, which is what the App
answers (app_only::DIFFERENT_ANSWERS), and marked python_fails.
"""

from __future__ import annotations

import datetime as dt
import gc
import json
import math
import os
import tempfile
from pathlib import Path

import numpy as np
import polars as pl

from tests.account import golden
from tests.account.fake import FakePanel
from tests.frames import table_frame
from tools.app_export.export import export
from tools.app_export.fixture import STAMP, STAMPED, keep
from wequant.account import Account, Execution, Target, trade_target
from wequant.account.ledger import rebalance_orders
from wequant.analytics import MetricSpec, compute_metrics, daily_view, metrics_json, period_view
from wequant.data.delistings import DELISTINGS, OVERRIDES
from wequant.data.store import Store
from wequant.panel import load_panel

SEED = 20261222
RUNS, WIDE = 1500, 4  # random runs of a few stocks, and of hundreds
STARTS = [  # days whose fee rules change within the days that follow; the STAR board has a lot rule after the first two
    dt.date(2014, 6, 2),
    dt.date(2015, 7, 29),  # the transfer fee, 2015-08-01
    dt.date(2022, 4, 26),  # the transfer fee, 2022-04-29
    dt.date(2023, 8, 23),  # the stamp tax, 2023-08-28
    dt.date(2024, 1, 2),
]
BOARDS = {"main": ("600{:03d}.SH", "001{:03d}.SZ"), "chinext": ("300{:03d}.SZ",), "star": ("688{:03d}.SH",)}
STEPS = (1, 1, 1, 1, 1.25, 2, 0.5, 1.0625, 1.1, 1.0329)  # factor changes; the last two are not exact in binary
KINDS = ("forced", "merger", "suspension", "unknown")
RULES = ("auto", "write_down", "sell_at_last_close", "hold")
LEDGER = ("daily", "positions", "orders", "delisted")
MEASURED = 120  # random accounts whose metrics are compared


def write(out: Path) -> None:
    """Write the fixture set into out."""
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(SEED)
    runs = [_run(rng, int(rng.integers(1, 6))) for _ in range(RUNS)]
    runs += [_run(rng, int(rng.integers(140, 320))) for _ in range(WIDE)]
    _save(out / "runs.json", {"columns": _columns(), "runs": runs})
    _save(out / "metrics.json", {"runs": _measured_runs(np.random.default_rng(SEED + 1))})
    with tempfile.TemporaryDirectory(prefix="wq-account-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        golden.build_store(scratch / "golden")
        _export(scratch / "golden", scratch, out / "golden")
        store = leavers_store(scratch / "delistings")
        _save(out / "delistings.json", {"panels": [_panel_case(store, scratch, load) for load in PANELS]})
        _export(scratch / "delistings", scratch, out / "delistings")
        gc.collect()  # Windows keeps a mapped file: drop the panels' arrays before the folder goes


def _save(path: Path, document: dict) -> None:
    path.write_text(json.dumps(document, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")


def _export(home: Path, scratch: Path, into: Path) -> None:
    app = scratch / f"{home.name}-app"
    export(home, app, cache=scratch / "cache" / home.name, created_at=STAMP, code_version_as=STAMPED)
    keep(app, into)


def _bits(values) -> list[int]:
    """Each float64 as its bits, an int JSON holds exactly; row by row for a grid."""
    return np.asarray(values, dtype="<f8").ravel().view("<u8").tolist()


def _columns() -> dict[str, list[str]]:
    """The names of each ledger frame's columns, in order."""
    panel = FakePanel(["2024-01-02"], ["600000.SH"], ["main"], [10.0], [10.0])
    ledger = Account(panel, 1000, panel.dates[0]).ledger()
    return {name: getattr(ledger, name).columns for name in LEDGER}


# ---------------------------------------------------------------- random runs


def _run(rng: np.random.Generator, stocks: int) -> dict:
    """A random market and what an account does on it."""
    panel = _market(rng, stocks)
    start = 0 if rng.random() < 0.8 else 1
    cash = round(float(10 ** rng.uniform(1.5, 7 if stocks < 10 else 9)), 2)
    cash = 1e12 if rng.random() < 0.02 else cash
    case = _replay(panel, cash, start, _execution(rng), lambda account: _step(rng, account))
    return {"market": _grids(panel), **case}


def _execution(rng: np.random.Generator) -> Execution:
    rule = str(rng.choice(RULES, p=[0.55, 0.15, 0.15, 0.15]))
    recovering = rule in ("auto", "write_down")
    return Execution(
        price="close" if rng.random() < 0.25 else "open",
        commission_rate=float(rng.choice([0.0003, 0.00025, 0.0, 0.000086, 0.0123456789])),
        min_commission=float(rng.choice([5.0, 0.0, 0.01, 1.0, 12.34])),
        slippage_bps=float(rng.choice([10.0, 0.0, 1.5, 33.33, 100.0])),
        delisting=rule,
        failure_recovery=float(rng.choice([0.0, 0.25, 0.333, 1.0])) if recovering else 0.0,
    )


def _market(rng: np.random.Generator, stocks: int, days: int | None = None) -> FakePanel:
    """Prices in whole 厘, spells without trading, limits at the price, beyond it, absent or unknown, factor changes on
    any day, and stocks that leave the market after their last bar. Of 4 to 14 weekdays, or of days trading days with
    holidays between them and fewer factor changes."""
    start = STARTS[rng.integers(0, len(STARTS))]
    dates = _weekdays(start, int(rng.integers(4, 15))) if days is None else _trading_days(rng, start, days)
    shape = (len(dates), stocks)
    names = [str(rng.choice(list(BOARDS)[: 3 if start.year > 2019 else 2])) for _ in range(stocks)]
    codes = [str(rng.choice(BOARDS[board])).format(j) for j, board in enumerate(names)]
    traded = _traded(rng, shape)
    delistings = _delistings(rng, dates, codes, traded)
    level = 10 ** rng.uniform(1.6, 5.5, stocks)  # 0.04 to 300 yuan
    drift = np.exp(np.cumsum(rng.normal(0, 0.03, shape), axis=0))
    tick = 1 if rng.random() < 0.3 else 10  # 厘: a fund's tick, a stock's
    prices = [np.maximum(np.rint(level * drift * rng.uniform(0.97, 1.03, shape) / tick), 1) * tick for _ in range(2)]
    open_, close = (np.where(traded, price / 1000, np.nan) for price in prices)
    steps = np.where(rng.random(shape) < (0.25 if days is None else 0.004), rng.choice(STEPS, shape), 1.0)
    steps[0] = rng.choice([1.0, 1.7], stocks)
    amount = np.where(traded & (rng.random(shape) < 0.95), rng.integers(1, 10**11, shape) / 100, np.nan)
    factor, (up, down) = np.cumprod(steps, axis=0), _limits(rng, open_, close)
    return FakePanel(dates, codes, names, open_, close, factor, up, down, amount, delistings)


def _weekdays(start: dt.date, count: int) -> list[str]:
    days = (start + dt.timedelta(n) for n in range(2 * count + 4))
    return [day.isoformat() for day in days if day.weekday() < 5][:count]


def _trading_days(rng: np.random.Generator, start: dt.date, count: int) -> list[str]:
    """count weekdays from start or up to 200 days after it, without single days and stretches of up to 40 days."""
    days = _weekdays(start + dt.timedelta(int(rng.integers(0, 200))), 2 * count + 60)
    kept = rng.random(len(days)) >= 0.03
    for first in rng.integers(0, len(days), count // 100 + 1).tolist():
        kept[first : first + int(rng.integers(3, 30))] = False
    return [day for day, keep_it in zip(days, kept) if keep_it][:count]


def _traded(rng: np.random.Generator, shape: tuple[int, int]) -> np.ndarray:
    """Most days trade; now and then a stock stops for some days."""
    traded = rng.random(shape) < 0.93
    for j in range(shape[1]):
        if rng.random() < 0.3:
            first = int(rng.integers(1, shape[0]))
            traded[first : first + int(rng.integers(2, 6)), j] = False
    return traded


def _delistings(rng: np.random.Generator, dates: list[str], codes: list[str], traded: np.ndarray) -> pl.DataFrame:
    """DELISTINGS of about a quarter of the stocks, whose bars end (in traded) before the day; the day may still be
    ahead of the market, or unknown."""
    rows = []
    for j, code in enumerate(codes):
        if rng.random() >= 0.25:
            continue
        day = int(rng.integers(2, len(dates) + 2))
        traded[max(2, day - int(rng.integers(0, 4))) :, j] = False
        known = dt.date.fromisoformat(dates[day]) if day < len(dates) else None
        after = dt.date.fromisoformat(dates[-1]) + dt.timedelta(30)
        rows.append(
            {
                "code": code,
                "day": known or (after if rng.random() < 0.5 else None),
                "approximate": bool(rng.random() < 0.25),
                "kind": str(rng.choice(KINDS)),
            }
        )
    frame = pl.DataFrame(rows, schema={name: DELISTINGS[name] for name in ("code", "day", "approximate", "kind")})
    return frame.select(pl.col(c) if c in frame.columns else pl.lit(None).alias(c) for c in DELISTINGS).cast(DELISTINGS)


def _limits(rng: np.random.Generator, open_: np.ndarray, close: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Per traded cell: bounds at the open, at the close or beyond both; none; or unknown."""
    state = rng.choice(3, open_.shape, p=[0.6, 0.35, 0.05])
    bounds = []
    for side, outer in ((1, np.fmax), (-1, np.fmin)):
        beyond = outer(open_, close) + side * rng.integers(1, 200, open_.shape) / 100
        at = np.choose(rng.choice(3, open_.shape, p=[0.1, 0.1, 0.8]), [open_, close, beyond])
        bound = np.select([state == 0, state == 1], [at, side * np.inf], np.nan)
        bounds.append(np.where(np.isnan(open_), np.nan, bound))
    return bounds[0], bounds[1]


def _step(rng: np.random.Generator, account: Account) -> dict:
    """What to send on the open day: nothing, a target, or orders in one to three calls."""
    draw = rng.random()
    if draw < 0.2:
        return {}
    if draw < 0.6:
        return {"target": _target(rng, account), "band": [None, 0.0, 0.05, 0.3][rng.integers(0, 4)]}
    calls = []
    for _ in range(rng.integers(1, 4)):
        count = int(rng.integers(1, 5))
        calls.append([(int(rng.integers(0, len(account.shares))), _quantity(rng, account)) for _ in range(count)])
    return {"calls": calls}


def _quantity(rng: np.random.Generator, account: Account) -> float:
    draw = rng.random()
    if draw < 0.05:
        return float(rng.choice([1e12, 1e19, 1e300]))  # more than any cash buys
    if draw < 0.25:
        return -math.inf
    size = float(rng.integers(1, 3001))
    if draw < 0.35:  # near a position, for the odd remainder
        size = max(1.0, float(rng.choice(account.shares)) - float(rng.integers(0, 3)))
    return size if rng.random() < 0.55 else -size


def _target(rng: np.random.Generator, account: Account) -> Target:
    """Weights that leave alone, sell or aim at a share, equal or not, sometimes of more than the equity; now and then a
    stock to buy without a price, which is refused."""
    n = len(account.shares)
    wanted = np.where(rng.random(n) < 0.5, 1.0 if rng.random() < 0.5 else rng.uniform(0.2, 1.0, n), np.nan)
    wanted[rng.random(n) < 0.25] = 0.0
    total = np.nansum(wanted)
    weights = wanted / total * rng.uniform(0.3, 1.1) if total > 0 else wanted
    priority = np.where(rng.random(n) < 0.1, np.nan, rng.choice([0.1, 0.5, 0.9, -1.0], n))
    backups = rng.permutation(n)[: int(rng.integers(0, n + 1))]
    if rng.random() < 0.97:
        blank = ~(_sizing_prices(account) > 0)
        weights[blank & (weights > 0) & (account.shares == 0)] = np.nan
        backups = backups[~blank[backups]]
    return Target(weights, priority, backups.astype(np.int64))


def _grids(panel: FakePanel) -> dict:
    """A market as the Rust test builds it; the grids day by day."""
    index = {code: j for j, code in enumerate(panel.codes.tolist())}
    return {
        "dates": _days(panel.dates),
        "boards": panel.boards.tolist(),
        "exchanges": panel.exchanges.tolist(),
        "traded": panel.traded.ravel().tolist(),
        **{name: _bits(panel.raw(name)) for name in ("open", "close", "amount")},
        "factor": _bits(panel.factor),
        "limit_up": _bits(panel.limit_up_price),
        "limit_down": _bits(panel.limit_down_price),
        "delistings": _left(panel.delistings, index),
    }


def _days(dates: np.ndarray) -> list[int]:
    return np.asarray(dates, dtype="datetime64[D]").astype(np.int64).tolist()


def _left(delistings: pl.DataFrame, index: dict[str, int]) -> list[list]:
    """[column, day, approximate, kind] of each delisted stock."""
    rows = delistings.select("code", "day", "approximate", "kind").rows()
    return [[index[code], day and (day - dt.date(1970, 1, 1)).days, about, kind] for code, day, about, kind in rows]


# ---------------------------------------------------------------- one run


def _replay(panel, cash: float, start: int, execution: Execution, step) -> dict:
    """The run of cash from row start, step(account) saying what to send each day, until the last day or an error."""
    account = Account(panel, cash, panel.dates[start], execution)
    days, error = [], None
    for t in range(start + 1, len(panel.dates)):
        account.begin(t)
        day = {"opened": _state(account)}
        days.append(day)
        sent = step(account)
        if "target" in sent:
            error = _send_target(account, day, sent["target"], sent["band"])
        elif "calls" in sent:
            day["calls"] = [_send(account, call) for call in sent["calls"]]
        if error:
            break
        account.end()
        day["closed"] = _state(account)
    form = {k: v if isinstance(v, str) else _bits([v])[0] for k, v in execution.to_dict().items()}
    case = {"cash": _bits([cash])[0], "start": start, "execution": form, "days": days}
    return case | ({"error": error} if error else {"ledger": _ledger(account)})


def _state(account: Account) -> dict:
    """What the account holds now."""
    return {
        "cash": _bits([account.cash])[0],
        "equity": _bits([account.equity])[0],
        **{name: _bits(getattr(account, name)) for name in ("shares", "sellable", "values")},
    }


def _send(account: Account, call: list[tuple[int, float]]) -> dict:
    cols, qty = [j for j, _ in call], [q for _, q in call]
    account.trade(cols, qty)
    return {"cols": cols, "qty": _bits(qty), "after": _state(account)}


def _send_target(account: Account, day: dict, target: Target, band: float | None) -> str | None:
    """Trade toward target and record it in day; the error's name when neither Python nor the App can."""
    day["target"] = {
        "weights": _bits(target.weights),
        "priority": _bits(target.priority),
        "backups": target.backups.tolist(),
        "band": None if band is None else _bits([band])[0],
    }
    kept = _kept_without_price(account, target, band)
    try:
        batches = trade_target(account, target, band)
    except ValueError:
        if not kept.any():
            return "no_price"
        day["python_fails"] = True
        try:
            batches = trade_target(account, target._replace(weights=np.where(kept, np.nan, target.weights)), band)
        except ValueError:
            return "no_price"
    day["batches"] = [{"cols": b.cols.tolist(), "qty": _bits(b.qty)} for b in batches]
    day["traded"] = _state(account)
    return None


def _kept_without_price(account: Account, target: Target, band: float | None) -> np.ndarray:
    """The holdings to keep that have no price to be resized at: the App leaves them alone, Python fails when one is
    outside the band."""
    if band is None:
        return np.zeros(len(account.shares), dtype=bool)
    return (account.shares > 0) & (target.weights > 0) & ~(_sizing_prices(account) > 0)


def _sizing_prices(account: Account) -> np.ndarray:
    """Today's fill price, else the close of the day before in today's adjustment."""
    panel, t = account.panel, account.t
    before = panel.raw("close")[t - 1] * (panel.factor[t - 1] / panel.factor[t])
    return np.where(np.isfinite(panel.raw(account.execution.price)[t]), panel.raw(account.execution.price)[t], before)


def _ledger(account: Account) -> dict:
    """The ledger's frames row by row: a date as its row, a code as its column, a float as its bits."""
    ledger, panel = account.ledger(), account.panel
    rows = {day: k for k, day in enumerate(panel.dates.tolist())}
    cols = {code: k for k, code in enumerate(panel.codes.tolist())}
    found = {}
    for name in LEDGER:
        frame = getattr(ledger, name)
        columns = []
        for column in frame.columns:
            values = frame[column].to_list()
            if column in ("date", "code"):
                values = [(rows if column == "date" else cols)[v] for v in values]
            elif frame[column].dtype == pl.Float64:
                values = [None if v is None else _bits([v])[0] for v in values]
            columns.append(values)
        found[name] = [list(row) for row in zip(*columns)]
    return found


# ---------------------------------------------------------------- the metrics of a run

EDGES = {  # name: the closes of the one stock, bought with all the cash on the first run day; None: never bought
    "one run day": [10.0, 10.0],
    "flat": None,
    "falling to the end": [10.0 - 0.05 * t for t in range(150)],
    "rising to the end": [10.0 + 0.05 * t for t in range(150)],
    "two equal falls": [10.0, 10.0, 11.0, 9.0, 11.0, 9.0, 12.0],
}
BENCHMARKS = ("none", "whole", "no first day", "no last day", "gaps", "two days", "the account's own")


def _measured_runs(rng: np.random.Generator) -> list[dict]:
    """EDGES and random accounts, each against no benchmark, a whole one, or one without some of its days."""
    runs = []
    for name, closes in EDGES.items():
        for benchmark in BENCHMARKS:
            runs.append({"name": f"{name}, benchmark {benchmark}", **_measured(rng, _held(closes), benchmark)})
    while len(runs) < MEASURED + len(BENCHMARKS) * len(EDGES):
        days = int(rng.integers(30, 700) if rng.random() < 0.7 else rng.integers(2, 30))
        account = _traded_account(rng, _market(rng, int(rng.integers(1, 6)), days))
        if account.ledger().daily["equity"].min() <= 0:  # Python fails: the Rust tests say what the App answers
            continue
        benchmark = str(rng.choice(BENCHMARKS))
        runs.append({"name": f"account {len(runs)}", **_measured(rng, account, benchmark)})
    return runs


def _held(closes: list[float] | None) -> Account:
    """An account that buys one stock on its first run day and keeps it."""
    prices = [[close] for close in closes or [10.0] * 60]
    panel = FakePanel(_weekdays(dt.date(2023, 12, 1), len(prices)), ["600000.SH"], ["main"], prices, prices)
    account = Account(panel, 100_000.0, panel.dates[0])
    for t in range(1, len(prices)):
        account.begin(t)
        if closes and t == 1:
            account.trade([0], [1e12])
        account.end()
    return account


def _traded_account(rng: np.random.Generator, panel: FakePanel) -> Account:
    """An account that sends random orders on all, some or few of its days."""
    base = int(rng.integers(0, len(panel.dates) - 1)) if rng.random() < 0.2 else 0
    account = Account(panel, round(float(10 ** rng.uniform(3, 8)), 2), panel.dates[base], _execution(rng))
    often = rng.choice([1.0, 0.2, 0.02])
    for t in range(base + 1, len(panel.dates)):
        account.begin(t)
        if rng.random() < often:
            cols = rng.integers(0, len(panel.codes), int(rng.integers(1, 5))).tolist()
            account.trade(cols, [_quantity(rng, account) for _ in cols])
        account.end()
    return account


def _measured(rng: np.random.Generator, account: Account, benchmark: str) -> dict:
    """The account's ledger, its benchmark's closes, and the metrics and views Python makes of them."""
    ledger, dates = account.ledger(), pl.Series("date", account.panel.dates)
    daily, closes = ledger.daily, None
    if benchmark != "none":
        closes = _closes(rng, benchmark, daily["equity"].to_numpy())
        daily = daily.with_columns(pl.Series("benchmark", closes).fill_nan(None))
    spec = MetricSpec(
        periods_per_year=int(rng.choice([242, 242, 252, 12, 1])),
        risk_free_rate=float(rng.choice([0.0, 0.02, 0.0175, -0.005])),
        tail_fraction=float(rng.choice([0.05, 0.05, 0.29, 0.0, 0.7, 0.999])),
    )
    metrics = compute_metrics(daily, dates, spec, ledger.positions, rebalance_orders(ledger.orders))
    return {
        "dates": _days(account.panel.dates),
        "ledger": _ledger(account),
        "benchmark": None if closes is None else _bits(closes),
        "spec": [spec.periods_per_year, *_bits([spec.risk_free_rate, spec.tail_fraction])],
        "metrics": metrics_json(metrics, spec).decode(),
        "days": _rows(_day_view(daily, ledger.positions)),
        "years": _rows(period_view(daily, "year")),
        "months": _rows(period_view(daily, "month")),
    }


def _closes(rng: np.random.Generator, benchmark: str, equity: np.ndarray) -> np.ndarray:
    """An index's closes on the days of equity, NaN where it has none; the account's own is equity at another scale, so
    that only rounding tells their returns apart."""
    if benchmark == "the account's own":
        return equity / 7
    days = len(equity)
    closes = np.round(3000 * np.cumprod(1 + rng.normal(0, 0.012, days)), 3)
    first, last = int(rng.integers(1, days)), int(rng.integers(1, days))
    missing = {
        "whole": np.zeros(days, dtype=bool),
        "no first day": np.arange(days) < first,
        "no last day": np.arange(days) >= last,
        "gaps": rng.random(days) < rng.choice([0.05, 0.5, 0.95]),
        "two days": ~np.isin(np.arange(days), [0, days - 1]),
    }[benchmark]
    return np.where(missing, np.nan, closes)


def _day_view(daily: pl.DataFrame, positions: pl.DataFrame) -> pl.DataFrame:
    """daily_view with the holdings of each day added row by row: polars adds a larger table in blocks, whose number
    depends on the machine, and so does the last bit of Python's sum."""
    os.environ["POLARS_NO_PARTITION"] = "1"
    try:
        return daily_view(daily, positions)
    finally:
        del os.environ["POLARS_NO_PARTITION"]


def _rows(frame: pl.DataFrame) -> list[list]:
    """A view row by row: a date as its days since 1970, a float as its bits."""
    columns = []
    for column in frame:
        if column.dtype == pl.Float64:
            columns.append([None if v is None else _bits([v])[0] for v in column.to_list()])
        else:
            columns.append((column.cast(pl.Int32) if column.dtype == pl.Date else column).to_list())
    return [list(row) for row in zip(*columns)]


# ---------------------------------------------------------------- a store of stocks that left the market

DAYS = _weekdays(dt.date(2024, 1, 2), 16)  # Tuesday 2024-01-02 to Tuesday 2024-01-23
LEAVERS = {  # code: the row of its last bar (None: it never traded), last_date, list_date, delist_date, name, price
    "600001.SH": (15, DAYS[15], "2001-01-02", None, "still listed", 10.0),
    "600002.SH": (6, DAYS[6], "2001-01-02", DAYS[9], "退市甲", 3.2),  # days without a bar, then the official day
    "600003.SH": (4, DAYS[4], "2001-01-02", "2024-01-13", "a merger", 8.0),  # an official date on a Saturday
    "600004.SH": (7, DAYS[7], "2001-01-02", DAYS[7], "a merger", 9.0),  # a bar on the official day: the next day
    "600005.SH": (8, DAYS[8], "2001-01-02", DAYS[5], None, 7.0),  # bars after the official day; no name: unknown
    "600006.SH": (5, DAYS[5], "2001-01-02", None, "suspended", 6.0),  # still listed: a long suspension
    "600007.SH": (5, DAYS[5], None, None, "丙股份", 5.0),  # no official dates at all: approximate
    "600008.SH": (5, DAYS[5], None, None, "a penny stock", 0.62),  # approximate, below its face value
    "600009.SH": (4, DAYS[10], None, None, "丁股份", 5.5),  # approximate: its data ends after its last bar
    "600010.SH": (14, DAYS[14], None, None, "戊股份", 4.0),  # approximate, handled on the last day
    "600011.SH": (12, DAYS[12], "2001-01-02", "2024-02-20", "a merger", 11.0),  # beyond the calendar: no day yet
    "600012.SH": (6, DAYS[6], "2001-01-02", DAYS[8], "退市乙", 2.5),  # an override makes it a merger
    "600013.SH": (5, DAYS[5], None, None, "己股份", 6.5),  # an override makes it a merger, its day still approximate
    "688014.SH": (6, DAYS[6], "2019-08-01", DAYS[8], "a merger", 40.0),  # with an ex-date after its last bar
    "600015.SH": (None, DAYS[3], "2001-01-02", DAYS[6], "never traded", 5.0),
}
OVERRIDE = '["{code}"]\nkind = "merger"\nevidence = "absorbed by 600999.SH"\nsource = "an announcement"\n'
FACTORS = [("688014.SH", DAYS[7], 1.0329), ("600001.SH", DAYS[3], 1.1), ("600002.SH", DAYS[3], 1.25)]
PANELS = [  # load_panel's arguments; the days of some stocks fall outside the last two
    {},
    {"codes": ["688014.SH", "600013.SH", "600009.SH", "600007.SH", "600003.SH", "600001.SH", "600002.SH"]},
    {"start": DAYS[3], "end": DAYS[8]},
    {"start": DAYS[9], "end": DAYS[13]},
]


def leavers_store(home: Path, leavers: dict[str, tuple] = LEAVERS) -> Store:
    """Version 1 of a store at home holding leavers over DAYS."""
    securities, bars = [], []
    for code, (last, last_date, listed, left, name, price) in leavers.items():
        board = "star" if code.startswith("688") else "main"
        found = {"code": code, "exchange": code[-2:], "board": board, "first_date": DAYS[0], "last_date": last_date}
        securities.append(found | {"list_date": listed, "delist_date": left, "name": name})
        for row in range(-1 if last is None else last + 1):
            li = round(price * 1000) + 10 * (row % 3)
            bars.append({"code": code, "date": DAYS[row], **dict.fromkeys(("open", "high", "low", "close"), li)})
            bars[-1]["preclose"] = round(price * 1000) + 10 * ((row - 1) % 3) if row else li
    factors = [(code, DAYS[0], 1.0) for code in leavers] + FACTORS
    overrides = home / OVERRIDES
    overrides.parent.mkdir(parents=True)
    overrides.write_text("".join(OVERRIDE.format(code=code) for code in ("600012.SH", "600013.SH")), "utf-8")
    store = Store(home)
    store.commit(
        {"source": "test"},
        replace={
            "calendar": table_frame("calendar", [{"date": day} for day in DAYS]),
            "securities": table_frame("securities", securities, source="test"),
            "bars": table_frame("bars", bars, volume=1_000_000, amount=1e7, preclose_derived=False, source="test"),
            "adj_factor": table_frame("adj_factor", [{"code": c, "ex_date": d, "factor": f} for c, d, f in factors]),
        },
    )
    return store


def _panel_case(store: Store, scratch: Path, load: dict) -> dict:
    """A panel's delisted stocks, and a run under each delisting rule that buys every stock on its first day."""
    panel = load_panel(store=store, cache_dir=scratch / "cache" / "delistings", **load)
    index = {code: j for j, code in enumerate(panel.codes.tolist())}
    runs = []
    for rule in RULES:
        execution = Execution(delisting=rule, failure_recovery=0.25 if rule == "write_down" else 0.0)
        every = [(j, 1000.0) for j in range(len(index))]
        send = lambda account: {"calls": [every]} if account.t == 1 else {}  # noqa: E731
        runs.append(_replay(panel, 1_000_000.0, 0, execution, send))
    return {"load": load, "codes": list(index), "delistings": _left(panel.delistings, index), "runs": runs}
