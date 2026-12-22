"""The fixture of wq-core's panel: the whole demo home exported to the App format, and what the Python panel reads from
the home for several panels (rows, columns, every matrix, the small vectors and the indexes) and the errors it raises.
Each matrix is the sha256 of its cells column by column (tools.app_export.fixture.digest), so the repository holds no
table of values (D20) and the Rust test still compares every cell bit for bit.

Run: uv run python -m tools.fixtures panel

Synthetic data only (tools/demo_home, seed 7): an ST stock, a suspension, a delisting, a new listing, limit streaks, a
bonus issue, a dividend, a dropped bar and an index. The App's code axis is ordered by first day and the new listing
comes last, so a panel of every code shows Python's column order only if the App sorts the codes it holds. A second
version adds data issues of every anomaly class (ISSUES), which the panels excluding anomaly levels read as missing, and
changes bars (_second_version) so that weekly and monthly bars tell apart what the demo's bars cannot.
Every panel's weeks and months are compared too: their bars, which days read which bar, and bars placed back on days.
The sums of a period are also compared alone (SUM_LENGTHS): numpy's summation order for every period length a month
can have and past it, on values no order adds exactly.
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
from wequant.data.schema import DATA_ISSUES
from wequant.data.store import Store
from wequant.panel import NotInPanel, load_panel
from wequant.panel.build import PRICE_FIELDS, RAW_FIELDS
from wequant.panel.periods import ADJUSTED_FIELDS, BAR_FIELDS, PERIODS, aggregate

CODES = [  # out of order: the panel keeps the order it is given
    "688013.SH",
    "600070.SH",  # delisted
    "300042.SZ",  # listed during the calendar
    "600060.SH",  # ST for a while
    "600030.SH",  # locked limit-up streaks
    "000041.SZ",  # a locked limit-down streak
    "000071.SZ",  # a bonus issue
    "000081.SZ",  # a dropped bar
    "000061.SZ",  # a suspension
    "000031.SZ",  # ST throughout
]
PANELS = {  # name: load_panel's start, end, codes, exclude and after
    "every code, every day": {},
    "every code, every level excluded": {"exclude": ["notice", "error", "suspicious"]},
    "some codes, notices excluded": {"start": "2024-03-02", "end": "2025-06-15", "codes": CODES, "exclude": ["notice"]},
    "some codes, from a Saturday to a Sunday": {  # the store knows the next day: the one given is not read
        "start": "2024-03-02",
        "end": "2025-06-15",
        "codes": CODES,
        "after": "2030-01-02",
    },
    "every code until a day: the store knows the next": {"end": "2024-06-28"},
    "the last days, the next day given": {"start": "2025-12-01", "codes": CODES[:3], "after": "2026-01-05"},
    "no code": {"codes": []},
    "some codes, Wednesday to Wednesday": {"start": "2024-03-06", "end": "2024-06-26", "codes": CODES},  # none ended
    "some codes to a Friday, notices excluded": {  # inside a month, the week ended
        "start": "2024-02-14",
        "end": "2024-06-21",
        "codes": CODES[:5],
        "exclude": ["notice"],
    },
}
LOAD_ERRORS = [
    {"start": "2024-06-29", "end": "2024-06-30"},  # a weekend
    {"start": "2024-07-01", "end": "2024-06-28"},
    {"end": "2022-12-30"},
    {"start": "2026-01-01"},
    {"codes": ["600010.SH", "000011.SZ", "600010.SH"]},
    {"codes": ["600010.SH", "999999.SH", "600000", "600010.SH"]},  # duplicates are found first
    {"codes": ["600010.SH", "999999.SH", "600000"]},
    {"exclude": ["error", "bogus", "Notice"]},
    {"start": "2024-06-29", "end": "2024-06-30", "exclude": ["bogus"]},  # the days are found first
]
ISSUES = [  # what the second version adds to data_issues: (table, code, date, kind, action)
    ("bars", "600030.SH", "2024-03-02", "price_noted", "resolved_baostock"),  # a Saturday, before some codes' first day
    ("bars", "600060.SH", "2024-03-09", "price_noted", "resolved_baostock"),  # a Saturday: on Monday's row...
    ("bars", "600060.SH", "2024-03-11", "amount_mismatch", "value_replaced"),  # ...beside a kind sorted before it
    ("daily_status", "000061.SZ", "2024-06-03", "tradestatus_conflict", "bar_kept"),
    ("bars", "600030.SH", "2024-06-03", "limit_breach", "limits_voided"),
    ("adj_factor", "000071.SZ", "2024-06-03", "event_added", "event_added"),  # a class a missing day does not remove
    ("bars", "600010.SH", "2024-06-03", "price_mismatch", "resolved_corrected"),  # in no panel of some codes
    ("bars", "688013.SH", "2025-06-14", "preclose_odd", "resolved_corrected"),  # a Saturday after some codes' last day
    ("bars", "000041.SZ", "2024-06-03", "price_noted", "duplicate_dropped"),  # an action that marks no anomaly
    ("bars", "000041.SZ", "2024-06-28", "volume_noted", "resolved_baostock"),  # a panel's last day
    ("securities", "000031.SZ", "2024-06-03", "a_newer_kind", "flagged"),  # a table no anomaly is in
]
UNCLASSIFIED = [  # a third version's rows, each of a kind ISSUE_KINDS does not class or of no anomaly
    ("bars", "600060.SH", "2024-06-04", "a_new_kind", "flagged"),
    ("daily_status", "000061.SZ", "2024-06-04", "a_new_kind", "flagged"),  # named once
    ("bars", "600030.SH", "2024-06-04", "duplicate_code", "flagged"),  # a kind of no class, its action an anomaly's
    ("bars", "600010.SH", "2024-06-04", "b_new_kind", "flagged"),  # a code the panel does not hold: named
    ("securities", "000031.SZ", "2024-06-04", "z_new_kind", "flagged"),  # a table no anomaly is in: not named
    ("bars", "000041.SZ", "2024-06-04", "y_new_kind", "security_removed"),  # an action of no anomaly: not named
    ("bars", "000041.SZ", "2024-03-02", "x_new_kind", "flagged"),  # before the panel's first day: not named
    ("bars", "000041.SZ", "2025-06-14", "w_new_kind", "flagged"),  # after its last day: not named
]
SUM_LENGTHS = [*range(1, 41), 64, 127, 128]  # days of a period whose sum is compared: a month's, and longer
UNCLASSIFIED_LOAD = {"start": "2024-03-02", "end": "2025-06-15", "codes": CODES, "exclude": ["error"]}
ROWS = ["2024-03-04", "2025-06-13", "2024-03-02", "2024-03-01", "2025-06-16"]  # in, in, weekend, before, after
FIELD_ERRORS = [("raw", "turn"), ("raw", "adj_close"), ("adjusted", "volume"), ("adjusted", "amount")]
MEMBERS = ["399300.SZ", "000905.SH"]  # the demo's CSI 300 as index_members stores it, and an index without members
INDEXES = ["000300.SH", "000905.SH"]  # the demo's index bars, and an index without bars


def write(out: Path) -> None:
    """Write the fixture into out: data/ (the App export) and expected.json."""
    with tempfile.TemporaryDirectory(prefix="wq-panel-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        home, cache, app = scratch / "home", scratch / "cache", scratch / "app"
        demo_home.build(home)
        store = Store(home, clock=lambda: demo_home.STAMP)
        _second_version(store)
        export(home, app, cache=cache, created_at=STAMP, code_version_as=STAMPED)
        expected = {
            "panels": [_panel(store, cache, name, load) for name, load in PANELS.items()],
            "load_errors": [{"load": load, **_load_error(store, cache, load)} for load in LOAD_ERRORS],
            "fields": _field_errors(store, cache),
            "unclassified": _unclassified(store, cache),  # last: a third version, which the App's data does not hold
            "sums": _sums(),
        }
        gc.collect()  # Windows keeps a mapped file: drop the panels' arrays before the folder goes
        (out / "data").mkdir(parents=True)
        for name in KEPT:
            source = app / name
            if source.is_dir():
                shutil.copytree(source, out / "data" / name)
            elif source.exists():
                shutil.copy2(source, out / "data" / name)
        text = json.dumps(expected, indent=0, ensure_ascii=False) + "\n"
        (out / "expected.json").write_text(text, "utf-8", newline="\n")


def _panel(store: Store, cache: Path, name: str, load: dict) -> dict:
    panel = load_panel(store=store, cache_dir=cache, **load)
    floats = {field: panel.raw(field) for field in RAW_FIELDS}
    floats |= {f"adj_{field}": panel.adjusted(field) for field in PRICE_FIELDS}
    floats |= {
        "factor": panel.factor,
        "limit_up_price": panel.limit_up_price,
        "limit_down_price": panel.limit_down_price,
    }
    floats |= {f"on_bars:{mask}": panel.on_bars(getattr(panel, mask)) for mask in ("limit_up", "st")}
    integers = {field: getattr(panel, field) for field in ("status", "list_days", "delisting")}
    masks = ("listed", "traded", "suspended", "missing", "st", "st_known")
    integers |= {field: getattr(panel, field) for field in (*masks, "limit_known", "limit_up", "limit_down")}
    integers |= {"limit_locked": panel.limit_locked}
    integers |= {f"member:{index}": panel.member(index) for index in MEMBERS}
    after = panel.after
    return {
        "name": name,
        "load": load,
        "excluded": list(panel.excluded),
        "anomalies": [[*row[:2], str(row[2]), *row[3:]] for row in panel.anomalies.iter_rows()],
        "codes": panel.codes.tolist(),
        "dates": [str(day) for day in panel.dates],
        "calendar_offset": panel.calendar_offset,
        "after": None if after is None else str(after),
        "f64": {key: digest(values, "<f8") for key, values in floats.items()},
        "i64": {key: digest(values, "<i8") for key, values in integers.items()},
        "vectors": {
            "boards": panel.boards.tolist(),
            "exchanges": panel.exchanges.tolist(),
            "named": panel.named.tolist(),
            "list_days_bound": panel.list_days_bound.tolist(),
            "delisting_days": [int(days) for days in panel.delisting_days],
        },
        "index_span": {index: _span(panel.index_span(index)) for index in MEMBERS},
        "index_close": {index: digest(panel.index_close(index), "<f8") for index in INDEXES},
        "rows": [_row(panel, day) for day in ROWS],
        "periods": {period: _periods(panel, period) for period in PERIODS},
    }


def _periods(panel, period: str) -> dict:
    view = panel.periods(period)
    floats = {field: view.raw(field) for field in BAR_FIELDS}
    floats |= {f"adj_{field}": view.adjusted(field) for field in ADJUSTED_FIELDS}
    floats |= {
        "to_days:close": view.to_days(view.raw("close")),
        "to_days:adj_preclose": view.to_days(floats["adj_preclose"]),
    }
    return {
        "dates": [str(day) for day in view.dates],
        "first_rows": view.first_rows.tolist(),
        "end_rows": view.end_rows.tolist(),
        "f64": {key: digest(values, "<f8") for key, values in floats.items()},
        "i64": {"traded": digest(view.traded, "<i8"), "sources": digest(view.sources(), "<i8")},
    }


def _second_version(store: Store) -> None:
    """Commit the demo with ISSUES and bars a period view tells apart: the codes' amounts with a fraction no sum of
    them holds exactly, so a sum in another order differs; a preclose after 000061.SZ's suspension, which spans a
    week, unlike the close before it (an ex-dividend day), so a week's preclose is the previous bar's close only if
    taken from it; and a traded day without an amount (a voided one), so its month's amount is unknown."""
    bars = store.read_table("bars").filter(pl.col("code").is_in(CODES))
    bars = bars.with_columns(amount=pl.col("amount") + 0.1)
    voided = (pl.col("code") == "600060.SH") & (pl.col("date") == dt.date(2024, 5, 15))
    ex_dividend = (pl.col("code") == "000061.SZ") & (pl.col("date") == dt.date(2024, 3, 13))
    bars = bars.with_columns(
        amount=pl.when(voided).then(None).otherwise(pl.col("amount")),
        preclose=pl.when(ex_dividend).then(pl.col("preclose") - 900).otherwise(pl.col("preclose")),
    )
    assert bars.filter(voided | ex_dividend).height == 2, "the demo's bars moved"
    store.commit({}, upsert={"data_issues": _issues(ISSUES), "bars": bars}, reason="demo")


def _issues(rows: list[tuple]) -> pl.DataFrame:
    found = [(t, c, dt.date.fromisoformat(d), k, a, None, "panel fixture") for t, c, d, k, a in rows]
    return pl.DataFrame(found, schema={col.name: col.dtype for col in DATA_ISSUES.columns}, orient="row")


def _unclassified(store: Store, cache: Path) -> dict:
    """Python's error for anomaly rows of kinds it does not class: reading them, and reading a grid that excludes."""
    store.commit({}, upsert={"data_issues": _issues(UNCLASSIFIED)}, reason="demo")
    panel = load_panel(store=store, cache_dir=cache, **UNCLASSIFIED_LOAD)
    found = []
    for read in (lambda: panel.anomalies, lambda: panel.raw("close")):
        try:
            read()
        except ValueError as error:
            found.append(str(error))
    assert len(found) == 2 and found[0] == found[1], found
    plain = load_panel(store=store, cache_dir=cache, **(UNCLASSIFIED_LOAD | {"exclude": []}))
    plain.raw("close")  # without an excluded level the grids never read the anomalies
    return {"rows": UNCLASSIFIED, "load": UNCLASSIFIED_LOAD, "invalid": found[0]}


def _sums() -> list[dict]:
    """Python's sum of one period's days (periods.aggregate, numpy's add.reduceat) for each length of SUM_LENGTHS, as
    f64 bits. Each set's values have a fraction no binary number holds (0.1) and mixed signs: alike in size (where the
    order of adding shows), like amounts, a few orders of magnitude apart, and from 1e-17 to 1e8; the last two sets
    have days without a bar, and now and then a day without a value or with inf."""
    rng = np.random.default_rng(76)
    sizes = [
        lambda length: rng.uniform(-1, 1, length) * 1e3,
        lambda length: rng.uniform(0, 1, length) * 1e8,
        lambda length: rng.standard_normal(length) * 10.0 ** rng.integers(0, 4, length),
        lambda length: rng.standard_normal(length) * 10.0 ** rng.integers(-17, 9, length),
        lambda length: rng.uniform(-1, 1, length) * 1e3,
        lambda length: rng.uniform(0, 1, length) * 1e8,
    ]
    found = []
    for length in SUM_LENGTHS:
        for n, size in enumerate(sizes):
            values = size(length) + 0.1
            bars = rng.random(length) < 0.8 if n >= len(sizes) - 2 else np.ones(length, dtype=bool)
            if n == len(sizes) - 1 and length % 10 == 3:  # a value missing or infinite now and then
                values[length // 2] = np.nan if length % 20 == 3 else np.inf
            total = aggregate(values[:, None], bars[:, None], np.array([0]), "sum")[0, 0]
            found.append({"values": _bits(values), "bars": bars.tolist(), "sum": _bits(np.array([total]))[0]})
    return found


def _bits(values: np.ndarray) -> list[int]:
    """Each float64 as its bits, an int JSON holds exactly."""
    return np.asarray(values, dtype="<f8").view("<u8").tolist()


def _load_error(store: Store, cache: Path, load: dict) -> dict:
    try:
        load_panel(store=store, cache_dir=cache, **load)
    except NotInPanel as error:
        return {"not_in_panel": error.code, "message": error.args[0]}
    except ValueError as error:
        return {"invalid": str(error)}
    raise AssertionError(f"{load} loaded")


def _field_errors(store: Store, cache: Path) -> list[dict]:
    panel = load_panel(store=store, cache_dir=cache, codes=CODES[:2])
    found = []
    for method, field in FIELD_ERRORS:
        try:
            getattr(panel, method)(field)
        except ValueError as error:
            found.append({"method": method, "field": field, "invalid": str(error)})
        else:
            raise AssertionError(f"{method}({field!r}) read")
    return found


def _row(panel, day: str) -> dict:
    try:
        return {"day": day, "row": panel.row(day)}
    except NotInPanel as error:
        return {"day": day, "not_in_panel": error.code, "message": error.args[0]}


def _span(span) -> list[str] | None:
    return None if span is None else [str(day) for day in span]
