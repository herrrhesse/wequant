"""The reads of a version's stocks in the library fixture (tools.diff.library_fixtures): the stock search
(data_securities), a stock's bars (data_bars), the indicators with their days (expr_indicators), the import's issues
(data_issues) and the delisted stocks (data_delistings).

kinds: a data root of two versions over ten trading days, the first and the last, each in a year of its own, without a
bar; with every day status, every kind of
missing value (_covers fails when one is gone) and names a search could misread. Version 2 renames a stock, drops one
and adds one. Synthetic, as all of it.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import get_args
from unittest import mock

from tests.test_panel import BARS, DAYS, TABLE_ROWS, A, B, C, D, E, bar, commit, issue, security, status_row
from tools.app_export.fixture import STAMP
from tools.diff.account_fixtures import DAYS as LEFT_DAYS
from tools.diff.account_fixtures import LEAVERS, leavers_store
from wequant.data.delistings import OVERRIDES
from wequant.data.store import Store
from wequant.service import delistings
from wequant.service.bars import BarField
from wequant.service.specs import ExecutionSpec

FIELDS = list(get_args(BarField))
BEFORE, AFTER = "2023-12-29", "2025-01-02"  # trading days before the first bar and after the last, in other years
NAMES = {A: "浦发银行", B: "ST*A(1)", C: None, D: "万\u3000科Ａ"}  # of version 1
OTHERS = {  # one bar each: names that hold what a search, a pattern or a change of case could take for something else
    "600010.SH": "a.c",
    "600011.SH": "abc",
    "600012.SH": "ABC [x]\\",
    "600013.SH": "100%_银行",
    "600014.SH": "Straße STRASSE",
    "600015.SH": " 前后空格 ",
    "600016.SH": "",
    "600017.SH": "e\u0301é",
    "600018.SH": "600000",  # another stock's code
    "300010.SZ": "平安银行",
    "300011.SZ": "平安银行",
}
UNTRADED = {  # stocks that never traded, as LEAVERS has them: official dates, none, and still listed officially
    "600015.SH": LEAVERS["600015.SH"],
    "600016.SH": (None, LEFT_DAYS[3], None, None, None, 5.0),
    "600017.SH": (None, LEFT_DAYS[5], "2001-01-02", None, "庚股份", 5.0),
}
QUERIES = [
    *("", " ", "\u3000\x1c\n", "6", "600", " 600000 ", "600000.SH", "600000.sh", "600000.Sh", "600000.ſh", "600000sh"),
    *(
        "SH",
        "sh600000",
        ".SZ",
        "0",
        "000001.SZX",
        "３００",
        "６",
        "*",
        "(1)",
        "ST*",
        "st*",
        ".",
        "a.c",
        "a",
        "A",
        "[x]",
    ),
    *(
        "\\",
        "%",
        "_",
        "银行",
        "平安银行",
        "银 行",
        "行银",
        "ß",
        "ss",
        "SS",
        "前后",
        " 前后空格 ",
        "e\u0301",
        "é",
        "e",
        "Ａ",
    ),
    *("ａ", "万 科", "万\u3000科", "\u200b600", "\x00", "^6", "6|3", "null", "None", "𠀀", "\ufeff600"),
]


def kinds(home: Path) -> Path:
    """The data root kinds; its two versions."""
    store = Store(home, clock=lambda: STAMP)
    voided = [row | {"amount": None} if row == bar(D, 2, 10230, 10000) else row for row in BARS]
    listed = [row | {"name": NAMES[row["code"]]} for row in TABLE_ROWS["securities"]]
    listed = [
        row | {"list_date": DAYS[2]} if row["code"] == B else row for row in listed
    ]  # no limits on its first days
    listed += [security(code, _board(code), 2, 2) | {"name": name} for code, name in OTHERS.items()]
    held = [
        status_row(A, 3, 0, False),
        status_row(A, 4, 0, True),
        status_row(B, 4, 1, True),
        status_row(D, 6, 1, False),
    ]
    members = [("399300.SZ", A, 2, 5), ("399300.SZ", D, 4, 7), ("000905.SH", B, 3, 8), ("000852.SH", E, 1, 2)]
    first = {
        "calendar": [{"date": BEFORE}, *TABLE_ROWS["calendar"], {"date": AFTER}],
        "securities": listed,
        "bars": voided + [bar(code, 2, 10000, 9900) for code in OTHERS],
        "daily_status": held,
        "index_members": [_member(*span) for span in members],
        "data_issues": [*TABLE_ROWS["data_issues"], issue(C, 3, "off_scale", "limits_voided")],
    }
    commit(store, **TABLE_ROWS | first)
    renamed = {A: "新的名字", B: None}
    now = [row | {"name": renamed.get(row["code"], row["name"])} for row in listed if row["code"] != D]
    now.append(security(E, "main", 2, 8) | {"name": "后来的"})
    bars = [row for row in first["bars"] if row["code"] != D] + [bar(E, 2, 7000), bar(E, 8, 7700, 7000)]
    held = [row for row in held if row["code"] != D]
    issues = first["data_issues"][:-1]
    members = [_member("399300.SZ", A, 4, 8)]
    commit(store, securities=now, bars=bars, daily_status=held, index_members=members, data_issues=issues)
    return home


def leavers(home: Path, untraded: int = 0) -> Path:
    """The data root leavers: the account fixture's stocks that left the market in every way, some by an override, and
    the first untraded of UNTRADED; in version 2 one of them has another name, and with it another kind."""
    traded = {code: row for code, row in LEAVERS.items() if code not in UNTRADED}
    store = leavers_store(home, traded | dict(list(UNTRADED.items())[:untraded]))
    given = [("600012.SH", "merger"), ("600013.SH", "merger"), ("600003.SH", "forced"), ("600007.SH", "suspension")]
    entry = '["{}"]\nkind = "{}"\nevidence = "公告 “{}”"\nsource = "https://example.com/?a=1&b=2"\n'
    listed = [entry.format("600001.SH", "forced", "still listed: not used")]
    (home / OVERRIDES).write_text("".join([entry.format(c, k, c) for c, k in given] + listed), "utf-8")
    rows = store.read_table("securities").to_dicts()
    renamed = [row | {"name": "退市丙"} if row["code"] == "600004.SH" else row for row in rows]
    commit(store, securities=renamed)
    return home


def null_last_close():
    """Python with a stock that never traded answered with no last close: its NaN fails data_delistings (INTERNAL)."""
    plan = delistings.delisting_plan
    return mock.patch.object(delistings, "delisting_plan", lambda *args: plan(*args).fill_nan(None))


def of_leavers() -> list[tuple[str, dict]]:
    """The delistings of both versions under every rule, and the executions no delisting can be treated under."""
    rules = get_args(ExecutionSpec.model_fields["delisting"].annotation)
    found = [("data_delistings", {"data_version": n, "execution": {"delisting": r}}) for n in (1, 2) for r in rules]
    found += [("data_delistings", {"execution": {"delisting": r, "failure_recovery": 0.35}}) for r in rules]
    refused = [{"failure_recovery": 1.5}, {"min_commission": 0.001}, {"commission_rate": 1}, {"delisting": "sell"}]
    found += [("data_delistings", {"execution": execution}) for execution in refused]
    return found + of_any(["600002.SH"])


def _board(code: str) -> str:
    return "main" if code.endswith("SH") else "chinext"


def _member(index: str, code: str, first: int, last: int) -> dict:
    return {"index_code": index, "code": code, "start_date": DAYS[first - 1], "end_date": DAYS[last - 1]}


def of_kinds() -> list[tuple[str, dict]]:
    """The requests of kinds: each query, each field of each stock in both versions, and what is refused."""
    found = [("data_securities", {"query": query, "limit": 100}) for query in QUERIES]
    found += [("data_securities", body) for body in ({"limit": 1}, {"limit": 0}, {"limit": 101}, {"query": 6})]
    found += [
        ("data_securities", {"query": query, "data_version": 1}) for query in ("", "浦发", "新的", "科", "600001")
    ]
    codes = {1: [D, A, C, B, "600016.SH"], 2: [B, E, A, C]}
    found += [("data_bars", {"codes": held, "fields": FIELDS, "data_version": n}) for n, held in codes.items()]
    found += [("data_bars", {"codes": [code]}) for code in (A, B)]
    ranges = [(DAYS[3], None), (None, BEFORE), (DAYS[1], DAYS[1]), ("2024-01-06", "2024-01-08"), ("1990-01-01", None)]
    empty = [
        ("2024-01-06", "2024-01-07"),
        ("2024-01-12", "2025-01-01"),
        ("2025-01-03", None),
        (None, "2023-12-28"),
        (DAYS[2], DAYS[1]),
    ]
    for start, end in ranges + empty:
        found.append(("data_bars", {"codes": [A], "fields": ["close", "st"], "start": start, "end": end}))
    unknown = [[D], [A, "600999.SH", D], ["000300.SH"], ["600000"], [A, A], []]
    found += [("data_bars", {"codes": held}) for held in unknown]
    found.append(("data_bars", {"codes": ["600999.SH"], "start": "2030-01-01"}))  # no day comes before no code
    found += [("data_bars", {"codes": [A], "fields": fields}) for fields in ([], ["close", "close"], ["turn"])]
    return found + _of_issues() + of_any([A])


def _of_issues() -> list[tuple[str, dict]]:
    """Each filter of data_issues by itself and together, and what matches nothing."""
    tables = ("bars", "daily_status", "securities", "BARS", "")
    asked = [{"table": table} for table in tables] + [{"kind": kind} for kind in ("off_scale", "limit_breach", "x")]
    asked += [{"codes": codes} for codes in ([A], [C, A], [A, A], [], ["600000"], ["600999.SH"], [B, "nope"])]
    asked += [
        {"start": DAYS[3]},
        {"end": DAYS[3]},
        {"start": DAYS[2], "end": DAYS[2]},
        {"start": DAYS[3], "end": DAYS[2]},
    ]
    asked += [{"limit": limit} for limit in (0, 1, 3, 1000, -1)] + [{"data_version": 1, "limit": 2}]
    asked += [{"table": "bars", "codes": [A, B, C], "start": DAYS[1], "limit": 2}]
    return [("data_issues", body) for body in asked]


def of_any(codes: list[str]) -> list[tuple[str, dict]]:
    """What any home is asked: the indicators' days, a search and codes' bars, of each version and of one not kept."""
    versions = [{}, {"data_version": 1}, {"data_version": 2}, {"data_version": 9}]
    found = [("expr_indicators", version) for version in [*versions, {"data_version": 0}, {"data_version": -1}]]
    found += [("data_securities", {"data_version": -1}), ("data_bars", {"codes": codes, "data_version": -1})]
    found += [("data_securities", {"query": "1"} | version) for version in versions]
    found += [("data_bars", {"codes": codes, "start": "2025-12-01"} | version) for version in versions]
    return found + [(name, version) for name in ("data_issues", "data_delistings") for version in versions]


def covers(home: Path, answer: str) -> None:
    """Fail unless answer, version 1's stocks with every field, has each kind of day and of missing value."""
    rows = json.loads(answer)["rows"]
    traded = [row["values"] for row in rows if row["status"] == "traded"]
    assert {row["status"] for row in rows} == {"not_listed", "traded", "suspended", "missing"}, home
    limits = {(v["limit_known"], v["limit_up_price"] is None) for v in traded}
    assert limits == {(1.0, False), (1.0, True), (0.0, True)}, limits  # limited, free and unknown
    assert any(v["amount"] is None for v in traded) and any(v["preclose"] is None for v in traded)
    assert {(v["st"], v["st_known"]) for v in traded} == {(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)}
    assert {v["limit_locked"] for v in traded} == {0.0, 1.0} and any(v["adj_close"] != v["close"] for v in traded)
