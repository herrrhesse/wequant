"""The values computed for a few stocks in the library fixture (tools.diff.library_fixtures): an expression's
(expr_eval) and a formula's lines (formula_trial). Every operator's own values are compared elsewhere
(evaluate_fixtures, kernel_fixtures); here what the two operations add: which stocks, days and bars, the weeks and
months, the prices beside them, and what is refused."""

from __future__ import annotations

import json
from collections.abc import Iterator
from contextlib import contextmanager
from types import SimpleNamespace
from unittest import mock

import numpy as np

from tests.test_panel import DAYS, A, B, C, D, E
from tools.diff.read_fixtures import AFTER, BEFORE
from wequant.service import formula

FORMS = [
    "close",
    "adj_close",
    "volume",
    "list_days",
    "member@000300.SH",
    "board@main",
    ["MA", "adj_close", 2],
    ["REF", "close", 1],
    ["DIV", "close", ["SUB", "close", "close"]],
    ["GT", "adj_close", ["REF", "adj_close", 1]],
    ["AND", ["GT", "close", 0], "st_known"],
    ["IF", "st", None, 1.5],
    ["CS_RANK", "adj_close"],
    ["CS_ZSCORE", "volume"],
    ["CODES", [A, B]],
    ["WEEK", ["MA", "adj_close", 1]],
    ["MONTH", ["SUB", "adj_high", "adj_low"]],
]
NOT_FORMS = ["", "close", "[", '"nope"', "[]", "1", "null", '["MA","close"]', '["MA","close",-1]', '["REFX","close",1]']
RATIO = "A:=C/REF(C,1); XG: A>1;"
KDJ = """N:=9; {上面是常数}
RSV:=(C-LLV(L,N))/(HHV(H,N)-LLV(L,N))*100;
K:SMA(RSV,3,1);
D:SMA(K,3,1);
J:3*K-2*D;"""
LINES = [
    RATIO,
    KDJ,
    "C",
    "C; O; VOL; AMOUNT;",
    "Y:=C/(C-C); Z: Y; Y2: (C-C)/(C-C);",
    "M:MA(C,3); M2:MA(M,2); V:VOL/MA(VOL,2);",
    "A:=5; B: C>A; D: NOT(B);",
    "TS_RANK(C,3)",
]
DAILY_ONLY = ["LIST_DAYS; ST;", "MEMBER('000300.SH')", "CROSS(C,MA(C,2)); BOARD('main') AND C>1"]
LEAVERS = ["600002.SH", "600012.SH"]
WITHIN = [(DAYS[3], None), (None, DAYS[3]), (DAYS[2], DAYS[2]), ("2024-01-06", None), ("1990-01-01", None)]
WITHIN += [(None, BEFORE), (AFTER, None)]
OUTSIDE = [("2025-01-03", None), (None, "2023-12-28"), ("2024-01-06", "2024-01-07"), (DAYS[3], DAYS[2])]
REFUSED = ["", "X:=1/0; C;", "XG: C>", "XG: REFX(C,1);", "XG: 无此(C);", "A:=1;", "C;\n  X: Q+1;", "'abc'"]


def of_kinds() -> list[tuple[str, dict]]:
    """Every form and formula on the stocks with every kind of day and gap, over every kind of range."""
    found = [_eval(form, [A, B, C], data_version=n) for form in FORMS for n in (1, 2)]
    found += [_eval("close", codes) for codes in ([E, A], [D], [A, "600999.SH"], [A, A], [], ["600000"])]
    for start, end in WITHIN + OUTSIDE:
        found.append(_eval(["MA", "adj_close", 2], [A], start=start, end=end))
        found.append(_trial(RATIO, A, period="week", start=start, end=end))
    found += [("expr_eval", {"form": text, "codes": [A]}) for text in NOT_FORMS]
    found.append(_eval("close", ["600999.SH"], start="2030-01-01"))

    for text in LINES:
        found += [_trial(text, code, period=period) for code in (A, B, C) for period in ("day", "week", "month")]
    found += [_trial(text, code, data_version=n) for text in DAILY_ONLY for code in (A, B) for n in (1, 2)]
    found += [_trial(text, A, period="week") for text in DAILY_ONLY]
    found += [_trial(text, A, period=period) for text in REFUSED for period in ("day", "month")]
    anchors = [BEFORE, DAYS[0], DAYS[2], "2024-01-06", "2025-01-03", "2030-01-01"]
    found += [_trial(RATIO, A, anchor=day, period=period) for day in anchors for period in ("day", "week", "month")]
    found.append(_trial(RATIO, A, anchor=AFTER))
    found += [_trial(RATIO, A, max_bars=n) for n in (0, 1, 2, 1000, 1001)]
    found += [_trial(RATIO, code) for code in (D, E, "600999.SH", "600000", "000300.SH")]
    found.append(_trial("XG: C>", "600999.SH", anchor="2030-01-01"))
    found.append(_trial(RATIO, "600999.SH", anchor="2030-01-01"))
    return found


def of_leavers() -> list[tuple[str, dict]]:
    """Stocks that left the market: no bar on the last day, whose factor the forward-adjusted prices are measured by."""
    found = [_eval(["DIV", "adj_close", ["REF", "adj_close", 1]], LEAVERS), _eval("delisting", LEAVERS)]
    return found + [_trial(RATIO, code, period=period) for code in LEAVERS for period in ("day", "week")]


def of_any(codes: list[str]) -> list[tuple[str, dict]]:
    """What any home is asked, of each version and of one not kept: hundreds of bars where it has them."""
    found = []
    for version in ({}, {"data_version": 1}, {"data_version": 9}, {"data_version": 0}):
        found.append(_eval(["MA", "adj_close", 20], codes, start="2025-12-01", **version))
        found.append(_trial(KDJ, codes[0], **version))
        found += [_trial(KDJ, codes[0], period=period, **version) for period in ("week", "month")]
    found.append(_trial(KDJ, codes[0], period="week", end="2025-12-31"))  # with an end no week is said to be open
    return found


def before_a_holiday(codes: list[str]) -> list[tuple[str, dict]]:
    """Weeks to a last day whose week has ended only for who knows the holiday after it."""
    found = [_trial(KDJ, codes[0], period="week", **version) for version in ({}, {"data_version": 1})]
    return found + [
        _trial(KDJ, codes[0], period="week", start="2025-11-01", **end) for end in ({}, {"end": "2025-12-31"})
    ]


@contextmanager
def mended() -> Iterator[None]:
    """Python with its formula_trial's two failures (INTERNAL) mended, a line each: a start or an end narrows down the
    panel's own read-only array where the bars are days, and evaluate_all takes no bars without a day."""
    copying = SimpleNamespace(**vars(np) | {"asarray": np.array})
    evaluate = formula.evaluate_all

    def evaluated(exprs: dict, bars: object) -> dict:
        return evaluate(exprs, bars) if len(bars.dates) else {}

    with mock.patch.object(formula, "np", copying), mock.patch.object(formula, "evaluate_all", evaluated):
        yield


def failing_of_kinds() -> list[tuple[str, dict]]:
    """Days from a start or to an end; and weeks and months from the last day on, none of which has ended."""
    found = [_trial(RATIO, A, start=start, end=end) for start, end in WITHIN + OUTSIDE]
    found.append(_trial(RATIO, A, anchor=DAYS[1], start=DAYS[2], max_bars=1))
    ranges = [{}, {"start": AFTER}, {"end": AFTER}, {"start": DAYS[0], "end": AFTER}]
    return found + [_trial(KDJ, A, anchor=AFTER, period=period, **r) for period in ("week", "month") for r in ranges]


def failing_of_leavers() -> list[tuple[str, dict]]:
    """The data is part of one month: no month has ended, whatever start or end is asked for beside."""
    ranges = [{}, {"start": "2024-01-05"}, {"end": "2024-01-31"}, {"start": "2024-01-05", "end": "2024-01-31"}]
    found = [_trial(RATIO, code, period="month", **asked) for code in LEAVERS for asked in ranges]
    return found + [_trial(RATIO, code, start="2024-01-05") for code in LEAVERS]


def failing_of_any(codes: list[str]) -> list[tuple[str, dict]]:
    return [_trial(KDJ, codes[0], anchor="2024-07-01", start="2024-07-01", end="2024-08-01", max_bars=5)]


def _eval(form: object, codes: list[str], **request: object) -> tuple[str, dict]:
    return "expr_eval", {"form": json.dumps(form), "codes": codes} | request


def _trial(text: str, code: str, **request: object) -> tuple[str, dict]:
    return "formula_trial", {"text": text, "code": code} | request
