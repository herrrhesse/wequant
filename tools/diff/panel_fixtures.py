"""The fixture of wq-core's panel: the whole demo home exported to the App format, and what the Python panel reads from
the home for several panels (rows, columns, every matrix, the small vectors and the indexes) and the errors it raises.
Each matrix is the sha256 of its cells column by column (tools.app_export.fixture.digest), so the repository holds no
table of values (D20) and the Rust test still compares every cell bit for bit.

Run: uv run python -m tools.fixtures panel

Synthetic data only (tools/demo_home, seed 7): an ST stock, a suspension, a delisting, a new listing, limit streaks, a
bonus issue, a dividend, a dropped bar and an index. The App's code axis is ordered by first day and the new listing
comes last, so a panel of every code shows Python's column order only if the App sorts the codes it holds.
"""

from __future__ import annotations

import gc
import json
import shutil
import tempfile
from pathlib import Path

from tools import demo_home
from tools.app_export.export import export
from tools.app_export.fixture import KEPT, STAMP, STAMPED, digest
from wequant.data.store import Store
from wequant.panel import NotInPanel, load_panel
from wequant.panel.build import PRICE_FIELDS, RAW_FIELDS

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
PANELS = {  # name: load_panel's start, end, codes and after
    "every code, every day": {},
    "some codes, from a Saturday to a Sunday": {  # the store knows the next day: the one given is not read
        "start": "2024-03-02",
        "end": "2025-06-15",
        "codes": CODES,
        "after": "2030-01-02",
    },
    "every code until a day: the store knows the next": {"end": "2024-06-28"},
    "the last days, the next day given": {"start": "2025-12-01", "codes": CODES[:3], "after": "2026-01-05"},
    "no code": {"codes": []},
}
LOAD_ERRORS = [
    {"start": "2024-06-29", "end": "2024-06-30"},  # a weekend
    {"start": "2024-07-01", "end": "2024-06-28"},
    {"end": "2022-12-30"},
    {"start": "2026-01-01"},
    {"codes": ["600010.SH", "000011.SZ", "600010.SH"]},
    {"codes": ["600010.SH", "999999.SH", "600000", "600010.SH"]},  # duplicates are found first
    {"codes": ["600010.SH", "999999.SH", "600000"]},
]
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
        export(home, app, cache=cache, created_at=STAMP, code_version_as=STAMPED)
        store = Store(home)
        expected = {
            "panels": [_panel(store, cache, name, load) for name, load in PANELS.items()],
            "load_errors": [{"load": load, **_load_error(store, cache, load)} for load in LOAD_ERRORS],
            "fields": _field_errors(store, cache),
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
    }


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
