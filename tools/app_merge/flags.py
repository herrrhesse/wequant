"""The data_issues rows the App's merge writes beyond wequant's: each kind with its table and action, the checks that
raise it with the raw-text fields their detail carries, and the conflicts Python holds for a resolution, kept as
flagged rows with the parsed values. crates/wq-data's merge holds the same table; its tests read flags.json."""

from __future__ import annotations

import datetime as dt
import json
from pathlib import Path

from wequant.data.issues import encode

KINDS = (  # kind, table, action
    ("code_malformed", "bars", "row_dropped"),
    ("duplicate_row", "bars", "duplicate_dropped"),
    ("duplicate_row", "bars", "row_dropped"),
    ("status_malformed", "daily_status", "status_dropped"),
    ("row_malformed", "bars", "row_dropped"),
    ("price_missing", "bars", "row_dropped"),
    ("price_order", "bars", "flagged"),
    ("turn_malformed", "bars", "value_dropped"),
    ("preclose_odd", "bars", "flagged"),
    ("stale_volume", "bars", "flagged"),
    ("amount_carried", "bars", "flagged"),
    ("average_price", "bars", "flagged"),
    ("factor_unusable", "adj_factor", "stored_kept"),
    ("basic_malformed", "securities", "stored_kept"),
    ("index_row_malformed", "index_bars", "row_dropped"),
    ("invalid_member_code", "index_members", "span_dropped"),
    ("members_unusable", "index_members", "spans_kept"),
    ("member_count_off", "index_members", "flagged"),
    ("price_differs", "bars", "flagged"),  # the refill (tools.app_merge.refill)
    ("volume_differs", "bars", "flagged"),
    ("amount_differs", "bars", "flagged"),
    ("source_differs", "bars", "flagged"),
    ("outside_span", "bars", "row_dropped"),
    ("bar_added", "bars", "row_added"),
)
PRICES = ("open", "high", "low", "close")
CHECKS = (  # kind, check, the raw-text fields of the detail (code_malformed and duplicate_row count rows instead)
    ("code_malformed", "code", ()),
    ("code_malformed", "stock", ()),
    ("duplicate_row", "unique", ()),
    ("status_malformed", "status", ("tradestatus", "isST")),
    ("row_malformed", "date", ("date",)),  # a row of a stock's own history (tools.app_merge.histories)
    ("row_malformed", "code", ("code",)),
    ("row_malformed", "volume", ("volume",)),
    ("row_malformed", "price", PRICES),
    ("row_malformed", "preclose", ("preclose",)),
    ("row_malformed", "amount", ("amount",)),
    ("price_missing", "price_missing", (*PRICES, "amount")),
    ("price_order", "price_order", PRICES),
    ("turn_malformed", "turn", ("turn",)),
    ("factor_unusable", "beijing", ()),
    ("factor_unusable", "missing", ()),
    ("factor_unusable", "code", ("code",)),
    ("factor_unusable", "ex_date", ("dividOperateDate",)),
    ("factor_unusable", "factor", ("dividOperateDate", "backAdjustFactor")),
    ("factor_unusable", "clash", ("dividOperateDate",)),
    ("basic_malformed", "date", ("ipoDate", "outDate")),
    ("basic_malformed", "unique", ()),
    ("index_row_malformed", "date", ("date",)),
    ("index_row_malformed", "code", ("code",)),
    ("index_row_malformed", "unique", ()),
    ("index_row_malformed", "number", (*PRICES, "volume", "amount")),
    ("invalid_member_code", "code", ("code",)),
    ("members_unusable", "date", ("updateDate", "last", "kept")),  # until last; kept: members of a list before
    ("members_unusable", "empty", ("last", "kept")),
    ("member_count_off", "count", ("members", "nominal")),  # numbers: a list's stocks and how many the index has
)
COUNTED = ("code_malformed", "duplicate_row")  # their detail is {"check", "rows"}
CONFLICTS = (  # Python's conflict kinds the App keeps as flagged rows, and the parsed values of the detail
    ("preclose_odd", ("preclose",)),
    ("stale_volume", ("volume", "amount")),
    ("amount_carried", ("volume", "amount")),
    ("average_price", ("low", "high", "volume", "amount")),
)
TABLE = {kind: table for kind, table, _ in KINDS}
FIELDS = {(kind, check): fields for kind, check, fields in CHECKS}


def checked(kind: str, check: str, row: dict, rows: int | None = None) -> dict:
    """The detail of a check that failed on row (its raw text), or on rows rows for the kinds that count them."""
    fields = FIELDS[(kind, check)]
    return {"check": check, "rows": rows} if kind in COUNTED else {"check": check, **{f: row[f] for f in fields}}


def conflict(kind: str, row: dict) -> dict:
    """The detail of a conflict kept as a flagged row: the bar's parsed values."""
    return {f: row[f] for f in dict(CONFLICTS)[kind]}


def issue(kind: str, action: str, code: str, day: dt.date, detail: dict, source: str) -> dict:
    """A data_issues row of an App kind; ValueError if the table has no such kind and action."""
    found = [table for k, table, a in KINDS if (k, a) == (kind, action)]
    if not found:
        raise ValueError(f"the App flag table has no {kind!r} with action {action!r}")
    cell = {"code": code, "date": day}
    return {"table": found[0], **cell, "kind": kind, "action": action, "detail": encode(detail), "source": source}


def write_json(path: Path) -> None:
    """The table as flags.json: {"kinds": [[kind, table, action]], "checks": [[kind, check, [fields]]], "conflicts":
    [[kind, [fields]]]}."""
    table = {
        "kinds": [list(k) for k in KINDS],
        "checks": [[kind, check, list(fields)] for kind, check, fields in CHECKS],
        "conflicts": [[kind, list(fields)] for kind, fields in CONFLICTS],
    }
    text = json.dumps(table, sort_keys=True, ensure_ascii=False) + "\n"
    path.write_text(text, encoding="utf-8", newline="\n")
