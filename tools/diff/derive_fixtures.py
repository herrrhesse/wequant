"""Fixtures for wq-data's derivations: WeQuant homes exported whole to the App format (tools.app_export), so the
derived fields the exporter stores (status, list_days, delisting, the limits; delisting_days and list_days_bound) are
Python's answers. Beside each, breaches.json lists the bars the limit check finds before any void
(wequant.rules.tables.check_store). The Rust tests derive every field again from each directory's raw parts.

Homes: the demo home (tools.demo_home, seed 7 whole and seed 11 layered) and four made here around rule changes: the
1996 bands, the 2014 first-day bands and the 2012 delisting rules, STAR and ChiNext's 2020 reform with the BSE and
the 2020 delisting rules, the main board's 2023 reform and its 2026 ST band. They hold every board, suspended and
missing days, days without a daily_status row (some at a data span's ends), dropped bars, unknown prev closes, prices under one yuan, ST spans,
new listings, unknown and early listing dates, delisted codes with and without 退 or a delist_date, one delisted at a
last close of exactly one yuan (not forced), breaches (each voided by its own record) and voids on bars inside their
limits.

Synthetic data only, fixed seeds; generated, not committed (D20): uv run python -m tools.fixtures derive.
"""

from __future__ import annotations

import datetime as dt
import json
import tempfile
from pathlib import Path

import numpy as np
import polars as pl

from tools import demo_home
from tools.app_export.export import export
from wequant.data.codes import board
from wequant.data.schema import TABLES
from wequant.data.store import Store
from wequant.rules.tables import check_store

STAMP = "2026-01-01T00:00:00+00:00"  # every version's created_at
STAMPED = "fixture"  # every code_version a version file records
MAIN = ["600010.SH", "600020.SH", "601030.SH", "603040.SH", "605050.SH", "600060.SH"] + [
    "000070.SZ",
    "000080.SZ",
    "001090.SZ",
    "002100.SZ",
    "002110.SZ",
    "003120.SZ",
]
CHINEXT = ["300130.SZ", "300140.SZ", "300150.SZ", "301160.SZ", "301170.SZ", "300180.SZ"]
STAR = ["688190.SH", "688200.SH", "688210.SH", "689220.SH", "688230.SH", "688240.SH"]
BSE = ["830250.BJ", "430260.BJ", "870270.BJ", "920280.BJ", "830290.BJ", "430300.BJ"]
AT_FACE_VALUE = "600990.SH"  # delisted at a last close of exactly one yuan: a merger, not forced (面值退市 is below)
ERAS = {  # name: seed, first and last weekday, codes
    "era-1996": (11, dt.date(1995, 6, 1), dt.date(1998, 6, 30), MAIN),
    "era-2014": (12, dt.date(2012, 3, 1), dt.date(2015, 3, 31), MAIN + CHINEXT),
    "era-2020": (13, dt.date(2018, 9, 3), dt.date(2021, 9, 30), MAIN + CHINEXT + STAR + BSE + [AT_FACE_VALUE]),
    "era-2023": (14, dt.date(2022, 9, 1), dt.date(2026, 11, 30), MAIN + CHINEXT + STAR + BSE),
}
DEMOS = {"demo-7": (7, "all"), "demo-11-layered": (11, "layered")}
STALE_VOIDS = 12  # limit_breach records on bars inside their limits, per synthetic home
OVERRIDDEN = "era-2023"  # the home with an overrides file


def write(out: Path) -> None:
    """One directory per home under out: data/ (the App data directory) and breaches.json."""
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="wq-derive-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        for name, (seed, first, last, codes) in ERAS.items():
            synthetic(scratch / name, seed, first, last, codes)
            if name == OVERRIDDEN:
                _overrides(scratch / name)
            _export(scratch / name, out / name, scratch / f"{name}-cache")
        for name, (seed, scope) in DEMOS.items():
            demo_home.build(scratch / name, seed=seed, scope=scope)
            _export(scratch / name, out / name, scratch / f"{name}-cache")


def _export(home: Path, to: Path, cache: Path) -> None:
    to.mkdir(parents=True)
    export(home, to / "data", cache=cache, created_at=STAMP, code_version_as=STAMPED)
    issues = check_store(Store(home)).issues.sort("code", "date")
    breaches = [[code, day.isoformat()] for code, day in issues.select("code", "date").iter_rows()]
    (to / "breaches.json").write_text(json.dumps(breaches) + "\n", encoding="utf-8", newline="\n")


def _overrides(home: Path) -> None:
    """An overrides file giving the first two delisted codes the kinds the rule would not, and one for a code still
    listed (not used); its entries out of code order."""
    securities = Store(home).read_table("securities").sort("code")
    calendar = Store(home).read_table("calendar")["date"]
    left = securities.filter((pl.col("last_date") < calendar.max()) | pl.col("delist_date").is_not_null())
    listed = securities.filter(pl.col("last_date") == calendar.max(), pl.col("delist_date").is_null())
    entries = [
        (left["code"][1], "suspension", "停牌超过一年，仍在上市", "公告 2026-01-02"),
        (left["code"][0], "merger", "被吸收合并，换股", "交易所公告"),
        (listed["code"][0], "forced", "这只没有退市，覆盖不起作用", "测试"),
    ]
    text = "".join(
        f'["{code}"]\nkind = "{kind}"\nevidence = "{evidence}"\nsource = "{source}"\n\n'
        for code, kind, evidence, source in entries
    )
    (home / "overrides").mkdir()
    (home / "overrides" / "delisting.toml").write_text(text, encoding="utf-8", newline="\n")


def synthetic(home: Path, seed: int, first: dt.date, last: dt.date, codes: list[str]) -> None:
    """A home of codes over the weekdays from first to last (a few taken out as holidays), its limits checked."""
    rng = np.random.default_rng(seed)
    weekdays = [d for d in pl.date_range(first, last, eager=True).to_list() if d.weekday() < 5]
    days = [d for d in weekdays if rng.random() > 0.03]
    rows = {name: [] for name in ("securities", "bars", "daily_status", "adj_factor", "data_issues")}
    for i, code in enumerate(codes):
        (_at_face_value if code == AT_FACE_VALUE else _stock)(rng, i, code, days, rows)
    tables = {"calendar": pl.DataFrame({"date": days}), **{name: pl.DataFrame(found) for name, found in rows.items()}}
    tables |= {name: pl.DataFrame(schema=TABLES[name].schema) for name in ("index_bars", "index_members")}
    store = Store(home, clock=lambda: STAMP)
    store.commit({"source": "fixture", "seed": seed}, replace=_typed(tables), reason="demo")
    check_store(store, commit=True)
    _stale_voids(store, rng)


def _stock(rng: np.random.Generator, i: int, code: str, days: list[dt.date], rows: dict[str, list]) -> None:
    """One code's securities row and its daily rows, appended to rows."""
    n = len(days)
    start = 0 if rng.random() < 0.5 else int(rng.integers(1, n * 3 // 4))
    end = n - 1 if rng.random() < 0.75 else int(rng.integers(start + 1, n))
    delisted = end < n - 1
    tui = rng.random() < (0.7 if delisted else 0.1)
    name = None if rng.random() < 0.05 else (f"退市{i}" if tui else f"股票{i}")
    delist = days[end] + dt.timedelta(days=int(rng.integers(1, 20))) if delisted and rng.random() < 0.85 else None
    official = [None, days[start], days[0] - dt.timedelta(days=int(rng.integers(30, 4000)))]
    official.append(days[start] - dt.timedelta(days=int(rng.integers(0, 40))))
    span = {"first_date": days[start], "last_date": days[end]}
    listing = {"list_date": official[int(rng.integers(4))], "delist_date": delist, "name": name}
    rows["securities"].append({"code": code, "exchange": code[-2:], "board": board(code), **span, **listing})
    rows["adj_factor"].append({"code": code, "ex_date": days[start], "factor": 1.0})
    st = sorted(rng.integers(start, end + 1, 2)) if rng.random() < 0.3 else (-1, -1)
    close = int(rng.integers(20, 900)) if rng.random() < 0.15 else int(rng.integers(900, 60_000))
    preclose = None
    for t in range(start, end + 1):
        day, u = days[t], rng.random()
        quiet = t in (start, end) and rng.random() < 0.3  # no bar, no report: the data span alone decides
        reported = None if quiet or rng.random() < 0.02 else (0 if u < 0.03 else 1)
        if quiet or u < 0.05:  # no bar: suspended (reported 0), missing (reported 1) or unreported; some dropped
            if not quiet and rng.random() < 0.3:
                rows["data_issues"].append(_dropped(code, day))
        else:
            close = _bar(rng, code, day, close, preclose, rows["bars"])
            preclose = close
        if reported is not None:
            rows["daily_status"].append(
                {"code": code, "date": day, "tradestatus": reported, "is_st": st[0] <= t <= st[1]}
            )


def _at_face_value(rng: np.random.Generator, i: int, code: str, days: list[dt.date], rows: dict[str, list]) -> None:
    """A named code listed on the first day that trades at 1.00 yuan for 20 days, then leaves with a delist_date."""
    end = 19
    span = {"first_date": days[0], "last_date": days[end], "list_date": days[0]}
    listing = {"delist_date": days[end] + dt.timedelta(days=7), "name": f"股票{i}"}
    rows["securities"].append({"code": code, "exchange": code[-2:], "board": board(code), **span, **listing})
    rows["adj_factor"].append({"code": code, "ex_date": days[0], "factor": 1.0})
    for t in range(end + 1):
        bar = dict.fromkeys(("open", "high", "low", "close"), 1000)
        known = {"preclose": None if t == 0 else 1000, "preclose_derived": False, "tradestatus": 1, "source": "fixture"}
        rows["bars"].append({"code": code, "date": days[t], **bar, "volume": 1000, "amount": 1000.0, **known})
        rows["daily_status"].append({"code": code, "date": days[t], "tradestatus": 1, "is_st": False})


def _bar(rng: np.random.Generator, code: str, day: dt.date, pre: int, preclose: int | None, bars: list) -> int:
    """A bar after a close of pre 厘; its prev close is preclose, unknown now and then. Returns its close."""
    close = max(1, round(pre * (1 + rng.normal(0, 0.035))))
    open_ = max(1, round(pre * (1 + rng.normal(0, 0.01))))
    high = max(open_, close) + int(rng.integers(0, 1 + pre // 50))
    low = max(1, min(open_, close) - int(rng.integers(0, 1 + pre // 50)))
    if rng.random() < 0.01:  # far outside any band
        high, low = (round(high * 1.5), low) if rng.random() < 0.5 else (high, max(1, round(low * 0.5)))
    known = None if preclose is None or rng.random() < 0.02 else preclose
    volume = int(rng.integers(100, 10_000_000))
    bars.append(
        {
            "code": code,
            "date": day,
            "open": open_,
            "high": high,
            "low": low,
            "close": close,
            "volume": volume,
            "amount": volume * close / 1000,
            "preclose": known,
            "preclose_derived": False,
            "tradestatus": 1,
            "source": "fixture",
        }
    )
    return close


def _dropped(code: str, day: dt.date) -> dict:
    detail = json.dumps({"close": 1.0})
    return {"table": "bars", "code": code, "date": day, "kind": "off_scale", "action": "row_dropped", "detail": detail}


def _stale_voids(store: Store, rng: np.random.Generator) -> None:
    """limit_breach records on bars inside their limits (a void without a breach), committed beside the check's own."""
    issues = store.read_table("data_issues")
    breached = issues.filter(pl.col("kind") == "limit_breach").select("code", "date")
    bars = store.read_table("bars", columns=["code", "date"]).join(breached, on=["code", "date"], how="anti")
    picked = bars[rng.choice(bars.height, STALE_VOIDS, replace=False).tolist()]
    stale = picked.with_columns(table=pl.lit("bars"), kind=pl.lit("limit_breach"), action=pl.lit("limits_voided"))
    table = pl.concat([issues, _typed({"data_issues": stale})["data_issues"]])
    store.commit({}, replace=_typed({"data_issues": table}), reason="demo")


def _typed(frames: dict[str, pl.DataFrame]) -> dict[str, pl.DataFrame]:
    """Each frame in its table's columns and types (missing columns: source "fixture", others null), sorted by key."""

    def typed(name: str, frame: pl.DataFrame) -> pl.DataFrame:
        table = TABLES[name]

        def column(c: str, t):
            if c in frame.columns:
                return pl.col(c).cast(t)
            return pl.lit("fixture" if c == "source" else None, dtype=t).alias(c)

        frame = frame.select(column(c, t) for c, t in table.schema.items())
        frame = frame.sort(list(table.key)) if table.key else frame
        table.validate(frame)
        return frame

    return {name: typed(name, frame) for name, frame in frames.items()}
