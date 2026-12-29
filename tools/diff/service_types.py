"""The service contract layer of the Rust version (crates/wq-service) against the Python one: request bodies through
both, as POST /api/<operation> reads them, and the answers compared.

Each case is an operation and a body's bytes. Python: app._body, details.validated, then the operation for the ones
Rust computes (PORTED), or error_body of the failure; Rust: the call example of wq-service (wq_service::call_body), or
with --wq `wq op`, which prints call_body's text as it is. Answers are compared as tools.diff.compare compares them
(keys in any order, floats by their bits); a request Python accepts for an operation Rust does not compute yet must
get not_ported. The bytes are compared too, and reported.

Run: uv run python -m tools.diff.service_types [--call PATH | --wq PATH]
Exit 0: no difference but the expected ones; 1: a difference.

The Rust test (crates/wq-service/tests/validation.rs) replays the cases from a fixture of Python's answers, generated
rather than committed (D20): uv run python -m tools.fixtures service, which calls write_fixture. It needs Python only:
the answers come from an empty data root made for the run and a fixed clock, so they are the same bytes on every
machine and every day.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path

from tools.diff.__main__ import schema_subset
from tools.diff.compare import differences

REPO = Path(__file__).resolve().parents[2]
CALL = REPO / "target" / "debug" / "examples" / ("call.exe" if os.name == "nt" else "call")
FIXTURES = REPO / "crates" / "wq-service" / "tests" / "fixtures"
FIXTURE = "service_cases.json"
CLOCK = "2024-01-02T07:00:00+00:00"  # what a call would stamp; none of the answers here holds a time, but none can
PORTED = (
    "backtest",
    "explain",
    "labels",
    "schema",
    "expr_check",
    "formula_check",
    "formula_format",
    "formula_vocab",
    "strategy_schema",
    "strategy_validate",
    "strategy_summary",
    "strategy_list",
    "strategy_versions",
    "strategy_show",
    "strategy_save",
    "strategy_archive",
    "strategy_schedule",
    "strategy_templates",
    "strategy_code_check",
    "strategy_code_reference",
    "strategy_import_preview",
    "strategy_import",
    "strategy_export",
    "data_status",
    "data_calendar",
    "data_index_bars",
    "data_resolve_list",
    "jobs_list",
    "jobs_show",
    "jobs_cancel",
    "jobs_result",
    "runs_list",
    "runs_show",
    "runs_report",
    "runs_diff",
    "runs_orders",
    "runs_day",
    "runs_anomalies",
    "runs_pin",
    "runs_delete",
    "runs_export",
    "runs_import",
    "pools_list",
    "pools_show",
    "pools_save",
    "pools_delete",
    "pools_parse",
    "pools_from_index",
    "pools_export",
    "pools_import",
    "data_securities",
    "data_bars",
    "expr_indicators",
    "data_issues",
    "data_delistings",
    "expr_eval",
    "formula_trial",
    "settings_show",
    "settings_update",
    "storage_usage",
    "storage_cleanup",
    "data_build_estimate",
    "data_update",
)
# without data; cases in library_fixtures
NAMING_THE_ROOT = (
    "strategy_schedule",
    "data_status",
    "data_calendar",
    "data_index_bars",
    "data_securities",
    "data_issues",
    "data_delistings",
    "expr_eval",
    "formula_trial",
    "settings_show",
    "settings_update",
    "storage_usage",
    "storage_cleanup",
    "data_update",
)
UNTYPED = "the operations outside this track have no request types in Rust yet: any request gets not_ported unchecked"
SURROGATE = "a lone surrogate has no Rust char: the App reads it as U+FFFD (pyjson), so a message quoting it differs"
CONSTANT = "Python fails INTERNAL building FormulaVariable (value: float) for a constant line that is no finite number"
TREE = (
    "Python fails INTERNAL building FormulaCheck for a tree 256 levels deep (about 100 on Windows): pydantic validates"
)
TREE += " its tree, a JsonValue, no deeper; the App answers the check"
NESTING = (
    "Python's recursion fails INTERNAL on a formula nesting a few hundred levels; the App reads 500 (too_deep past)"
)
DEEP_FORM = (
    "Python's json.loads reads 9,996 levels, about 3,000 on Windows (its C recursion limit), then fails INTERNAL"
)
BIG_INT = "the App reads a JsonValue field's int beyond u64 as a float: needs_integer, where Python gives out_of_range"
BEYOND = "the App refuses an integer beyond 64 bits (wq_service::app_only::DIFFERENT_ANSWERS, out_of_range)"
NO_YEARS = (
    "the App lists the choices for a number beyond 64 bits (wq_service::app_only::DIFFERENT_ANSWERS, not_a_choice)"
)
OWN_WORDS = {"error_codes": ["no_job_queue"], "job_stages": ["crashed", "interrupted"]}  # wq_service::app_only::LABELS
TOO_DEEP = "the App refuses a body nesting deeper than 500 levels (wq_service::app_only::DIFFERENT_ANSWERS)"


@dataclass(frozen=True)
class Case:
    operation: str
    body: bytes
    expected: str = ""  # why the answers may differ; empty: they must not


def cases() -> list[Case]:
    """Bodies refused for each reason pydantic and the HTTP layer have, a few accepted, and the static operations."""
    found = [Case(op, b"{}") for op in PORTED if op not in NAMING_THE_ROOT]
    found += [Case("labels", body) for body in (b"", b"  \n", b"\x0c", b"nope", b"{", b'{"a" 1}', b"[1]", b"1", b'"x"')]
    found += [Case("labels", body) for body in (b"null", b'{"a": 1,}', b"NaN", b"\xff{}", b"{}\n x", b'{"x": 1}')]
    found += [Case("labels", b"\xef\xbb\xbf{}"), Case("labels", "{}".encode("utf-16")), Case("labels", b'"\xe4\x41"')]
    found += [Case("labels", b'{"a": "\\ud800"}'), Case("labels", b'{"z": 1, "a": 2, "z": 3}')]
    bars = [
        {},
        {"codes": "x"},
        {"codes": []},
        {"codes": [1]},
        {"codes": ["60000"]},
        {"codes": ["600000.SH", "600000.SH"]},
        {"codes": ["600000.SH"], "fields": ["x"]},
        {"codes": ["600000.SH"], "fields": ["open", "open"]},
        {"codes": ["600000.SH"], "bogus": 1, "zzz": 2},
        {"codes": ["600000.SH"], "start": "2024-02-01", "end": "2024-01-01"},
    ]
    for version in ("x", 2.5, 0, -5, "-5", True, "3", " 3 ", "3.0", "3.5", "1_000", "1e3", "", 1e19, 9.2e18, [1]):
        bars.append({"codes": ["600000.SH"], "data_version": version})
    for start in ("2024-13-01", "2024/01/01", "20240101", 20240101, 0, 86400, 1.5, True, "2024-01-01T00:00:00"):
        bars.append({"codes": ["600000.SH"], "start": start})
    for start in ("2024-01-01T00:00:01", "2024-01-01 00:00", "2024-02-30", "2024-1-01", "abcd-01-01", "2024", ""):
        bars.append({"codes": ["600000.SH"], "start": start})
    for start in ("2024-01-01x", "2024-01-01T", "1700000000", -86400, 1e20, "2024-W01-1", [2024], None):
        bars.append({"codes": ["600000.SH"], "start": start})
    found += [Case("data_bars", json.dumps(b).encode()) for b in bars]
    found += [
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": NaN}'),
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": Infinity}'),
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": 1000000000000000000000000000000}', BEYOND),
    ]
    found.append(Case("data_update", b'{"days": 1}'))
    for years in (2**63, -(2**63) - 1):
        body = json.dumps({"years": years}).encode()
        found += [Case(name, body, NO_YEARS) for name in ("data_build", "data_build_estimate", "setup_save")]
    strategy = [
        {"factors": [{"name": "f", "expr": {"text": 5}}]},
        {"universe": {"text": "x", "bad": 1}},
        {"universe": 5},
        {"universe": None},
        {"filters": [5]},
        {"filters": {}},
        {"top_n": "5"},
        {"top_n": 5.0},
        {"top_n": True},
        {"top_n": 0},
        {"max_weight": 1},
        {"max_weight": "0.5"},
        {"max_weight": True},
        {"pool": {"exclude_st": 1}},
        {"pool": {"boards": []}},
        {"pool": {"boards": ["x"]}},
        {"pool": 5},
        {"sell": {"stop_loss": 1}},
        {"sell": {"stop_loss": 0}},
        {"anchor": "2024-13-01"},
        {"anchor": "2024-01-01T00:00:00"},
        {"anchor": 20240101},
        {"anchor": "2024-W01-1"},
        {"formula": 5},
        {"formula": {"text": "C", "period": "year"}},
        {"filters": [{"name": "a", "conditions": []}]},
        {"filters": [{"name": "a", "expr": {"text": "C >"}}]},  # located in the formula's text
        {"filters": [{"name": "a", "expr": ["ADD", "close", ["REF", "close"]]}]},  # located in the expression
    ]
    found += [Case("strategy_validate", json.dumps({"strategy": s}).encode()) for s in strategy]
    found += [
        Case("strategy_validate", b'{"strategy": {"max_weight": NaN}}'),
        Case("strategy_validate", json.dumps({"strategy": {"filters": [{"conditions": 5}]}}).encode()),
        Case("strategy_validate", json.dumps({"strategy": {"filters": [{"name": "", "expr": "close"}]}}).encode()),
        Case(
            "strategy_validate", json.dumps({"strategy": {"pool": {"stocks": {"codes": ["600000.SH"] * 2}}}}).encode()
        ),
    ]
    requests = [
        ("strategy_validate", {"strategy": 5}),
        ("strategy_validate", {"strategy": None}),
        ("strategy_validate", {}),
        ("strategy_validate", {"strategy": {}, "saved": {"id": "x"}}),
        # Both given, the strategy's only error a formula's: complete as far as the core's errors are.
        (
            "strategy_validate",
            {"strategy": {"filters": [{"name": "a", "expr": {"text": "C >"}}]}, "saved": {"id": "x"}},
        ),
        ("strategy_validate", {"saved": {"id": ""}}),
        ("strategy_validate", {"saved": {"id": "x", "n": 0}, "bogus": 1, "zzz": 2}),
        ("strategy_validate", {"saved": {"id": "x"}}),
        ("strategy_save", {}),
        ("strategy_save", {"strategy": {}, "code": "x"}),
        ("data_status", {"data_version": 0}),
        ("data_resolve_list", {"offset": 2, "limit": 7, "status": "proposed"}),
        ("data_resolve_list", {"limit": 501}),
        ("data_resolve_list", {"offset": -1}),
        ("data_resolve_list", {"status": "open"}),
        ("data_resolve_list", {"code": "600000", "date": "2024-02-30"}),
        ("strategy_list", {"archived": 1}),
        ("strategy_list", {"archived": 2}),
        ("strategy_list", {"archived": 1.0}),
        ("strategy_list", {"archived": 0.5}),
        ("strategy_list", {"archived": "YES"}),
        ("strategy_list", {"archived": " true "}),
        ("strategy_list", {"archived": None}),
        ("strategy_list", {"archived": []}),
        ("backtest", {"saved": {"id": "x"}, "cash": True}),
        ("backtest", {"saved": {"id": "x"}, "cash": "1e5"}),
        ("backtest", {"saved": {"id": "x"}, "cash": " 100 "}),
        ("backtest", {"saved": {"id": "x"}, "cash": "inf"}),
        ("backtest", {"saved": {"id": "x"}, "cash": "1_000"}),
        ("backtest", {"saved": {"id": "x"}, "cash": "abc"}),
        ("backtest", {"saved": {"id": "x"}, "cash": 0}),
        ("backtest", {"saved": {"id": "x"}, "cash": None}),
        ("backtest", {"saved": {"id": "x"}, "execution": {"commission_rate": 1}}),
        ("backtest", {"saved": {"id": "x"}, "execution": {"price": "mid"}}),
        ("backtest", {"saved": {"id": "x"}, "metrics": {"tail_fraction": 0.5}}),
        ("backtest", {"saved": {"id": "x"}, "data": {"anomalies": 1}}),
        ("explain", {"code": "600000.SH", "date": "2024-01-02"}),
        ("explain", {"run": "r", "code": "60000", "date": "2024-13-01"}),
        ("explain", {"run": "r", "code": "600000.SH", "date": "2024-W01-1"}),
        ("explain", {"run": "r", "code": "600000.SH", "date": 20240101}),
        ("runs_list", {"strategy_hash": "XYZ"}),
        ("runs_orders", {"id": "r", "limit": 101, "offset": -1}),
        ("runs_orders", {"id": "", "start": "2024-13-01"}),
        ("formula_check", {"text": "C" * 20001}),
        ("formula_format", {"forms": [1] * 501}),
        ("formula_format", {"forms": []}),
        ("jobs_start", {"kind": "nothing", "request": 5}),
        ("jobs_start", {"kind": "data_own_import", "request": {"z": 1, "a": [1, {"b": None}]}}),
        ("jobs_show", {"id": "x"}),
        *((operation, {"id": 1}) for operation in ("jobs_show", "jobs_cancel", "jobs_result")),
        ("settings_update", {"runs_limit_gb": 0}),
        *(("data_build_estimate", estimate) for estimate in _estimates()),
        ("pools_save", {"name": "p", "codes": ["600000.SH", "600000.SH"]}),
        ("expr_check", {"form": 5}),
        ("formula_vocab", {"x": 1}),
        ("schema", {"operations": True}),
    ]
    found += [Case(op, json.dumps(r).encode()) for op, r in requests]
    found += _deep_cases()
    found += _formula_cases()
    found += [Case("nothing", b"{}"), Case("data_check", b'{"anything": 1}', UNTYPED)]
    found += [  # refused only: an accepted body would run the operation, which writes the user's settings or data
        *(
            Case(operation, body)
            for operation, bodies in (
                ("runs_pin", (b"{}", b'{"id": 1}', b'{"id": "r", "pinned": "maybe"}', b'{"id": "r", "pinned": null}')),
                ("runs_delete", (b"{}", b'{"id": null}', b'{"id": "r", "x": 1}')),
                ("runs_export", (b"{}", b'{"id": "r", "path": 5}')),
                ("runs_import", (b"{}", b'{"path": 5}', b'{"path": "x", "id": "r"}')),
            )
            for body in bodies
        ),
        Case("setup_status", b'{"x": 1}'),
        Case("setup_save", b'{"years": 2}'),
        Case("setup_save", b'{"source": "web", "job_id": "x"}'),
        Case("setup_save", b'{"clear": 2}'),
        *(Case("data_build", body) for body in (b'{"years": 2}', b'{"scope": {}}', b'{"pool_name": ""}', b'{"x": 1}')),
        *(Case("data_relocate", body) for body in (b'{"to": "/x"}', b'{"to": "/x", "mode": "link"}', b'{"to": 1}')),
        *(Case("data_backfill", body) for body in (b'{"oldest": 1989}', b'{"oldest": "x"}', b'{"x": 1}')),
        *(
            Case(operation, body)
            for operation in ("data_extend", "data_extend_estimate")
            for body in (b"{}", b'{"scope": {}}', b'{"scope": {"all": true}, "x": 1}', b'{"scope": {"stocks": ["1"]}}')
        ),
        Case("data_extend", b'{"scope": {"all": true}, "pool_name": ""}'),
        Case("data_use_home", b"{}"),
        Case("data_use_home", b'{"path": 5}'),
        Case("data_use_home", b'{"path": "/x", "empty_ok": "maybe"}'),
    ]
    return found


def _estimates() -> list[dict]:
    """Builds of every number of years and kind of scope, and scopes refused."""
    both, listed = ["000905.SH", "000300.SH"], ["600519.SH", "000001.SZ", "300750.SZ"]
    scopes = [{"all": True}, {"indexes": both}, {"indexes": both[:1]}, {"indexes": both[1:]}]
    scopes += [{"stocks": listed}, {"indexes": both, "stocks": listed}]
    found = [{"years": years, "scope": scope} for years in (1, 3, 5) for scope in scopes]
    found += [{"years": years} for years in (5, 2, 3.0, 2.5, "3", True, False, None)]
    found.append(
        {"years": 1, "scope": {"stocks": [f"{n:06}.SZ" for n in range(1, 151)]}}
    )  # 556.5 seconds, rounded to even
    bad = [{}, None, {"all": True, "indexes": both}, {"all": True, "stocks": listed}, {"indexes": ["000852.SH"]}]
    bad += [{"indexes": both + both}, {"stocks": listed * 2}, {"stocks": ["600519"]}, {"stocks": [1]}, {"x": 1}]
    return found + [{"scope": scope} for scope in bad]


def _formula_cases() -> list[Case]:
    """expr check, formula check and formula format: every refusal of a form and of a text, warnings, roles, periods,
    a quoted name as a constant (Python's FormulaVariable takes a float: pydantic reads the text as a number or fails),
    and the hint Python cannot fill (an unclosed comment)."""
    forms = ['"close"', '["MA","close",20]', '["GT",["MA","adj_close",5],10]', '["WEEK",["MA","close",5]]', "5", "[]",
             '["MA","close",0]', '["MA","close",2.5]', '["MA","close",1000000000000000000000000000000]', '["REF","close",-1]',
             '["NOSUCH","close"]', '["ZIG","close"]', '"turn"', '"board@xx"', '["CODES","60000"]', '["ADD","close",1e999]',
             '["NOT","close"]', '["IF","st",1]', "", "nope", "[1,", '{"a": 1}', '["MA", "close", 20]  x', '"\\ud800"',
             "[" * 300 + '"close"' + "]" * 300]  # fmt: skip
    found = [Case("expr_check", json.dumps({"form": f}).encode(), SURROGATE if "ud800" in f else "") for f in forms]
    texts = ["C>1", "C", "c > ma(c, 5)", "XG: CROSS(MA(C,5), MA(C,20)), COLORRED", "N:=5; M:=N*2; MA(C,M) > C",
             "C:=O; C>1", "A:C>1; B:C<1", "MEMBER('000300.SH') AND C>10", "WEEK(C)>MA(C,5)", "CS_RANK(C) > 0.5",
             "", "C>", "(C>1", "C @ O", "{open", "C>1 {x} AND", "1/0", "MA(C,N)", "N:=C; MA(C,N)", "MA(C)", "ZIG(C,5)",
             "FINANCE(1)", "DRAWTEXT(C>1, L, 'x')", "MACD", "CLSE > 1", "X1 > 1", "A:=C; A:=O; A", "C:=1",
             "A:='1_000'; C>1", "A:=' 5 '; C>1", "A:='5'; C>A", "A:='abc'; A>1", "A:=1e999; C>A", "C>1e16", "C>1e-7",
             "C>0.1", "VOL>100", "C＞１；O＜2", "{\U0001f600} C > 1 @", "C" * 20000]  # fmt: skip
    found += [Case("formula_check", json.dumps({"text": t}, ensure_ascii=False).encode()) for t in texts]
    constants = ["A:='abc'; C>1", "A:='inf'; C>1", "A:='" + "x" * 80 + "'; C>1", "A:'abc'; C>1", "A:='abc'; B:=A; C>1",
                 "A:=1e999; C>1", "A:=1e308*10; C>1", "A:=1e999-1e999; C>1", "X:=5;\n  A:=-1e999 ; C>1"]  # fmt: skip
    found += [Case("formula_check", json.dumps({"text": t}).encode(), CONSTANT) for t in constants]
    deep = [("ABS(" * n + "C" + ")" * n + ">1", TREE) for n in (98, 120, 253, 254)]  # 254: 256 levels with GT's
    # too_deep as a tree, before Python's recursion fails
    deep += [("ABS(" * n + "C" + ")" * n + ">1", "") for n in (255, 300)]
    deep += [("(" * n + "C" + ")" * n + ">1", NESTING) for n in (450, 499, 500, 600)]
    found += [Case("formula_check", json.dumps({"text": t}).encode(), why) for t, why in deep]
    found += [Case("expr_check", json.dumps({"form": f}).encode()) for f in _deep_forms(1001) + _deep_forms(2500)]
    found += [Case("expr_check", json.dumps({"form": f}).encode(), DEEP_FORM) for f in _deep_forms(5000)]
    found += [Case("formula_format", b'{"forms": [["MA", "close", 1000000000000000000000000000000]]}', BIG_INT)]
    found += [Case("formula_check", json.dumps({"text": t, "period": p, "role": r}).encode())
              for t in ("C>1", "C", "ST", "CS_RANK(C)") for p in ("day", "week") for r in (None, "condition", "factor")]  # fmt: skip
    trees = ["close", ["MA", "close", 20], ["GT", ["MA", "adj_close", 5], 10], ["WEEK", ["MA", "close", 5]],
             ["MONTH", ["GT", "close", 1]], ["SUB", 0.0, "close"], ["DIV", "volume", 100.0], ["ADD", "close", None],
             ["MA", ["ADD", "close", None], 5], ["CODES", "600000.SH", "000001.SZ"], "member@000300.SH", 5, [],
             ["MA", "close", 0], ["NOSUCH", "close"], ["NOT", ["NOT", "st"]], ["ADD", "close", 1e16], {"a": 1}]  # fmt: skip
    found += [Case("formula_format", json.dumps({"forms": trees}).encode())]
    found += [Case("formula_format", json.dumps({"forms": [t]}).encode()) for t in trees[:6]]
    return found


def _deep_forms(depth: int) -> list[str]:
    """Forms nesting depth levels, as text: Python reads 9,996 (about 3,000 on Windows), the App any (loads_form)."""
    calls = '["ABS",' * depth + '"close"' + "]" * depth  # too_deep by its depth alone
    dicts = '["ABS",' + '{"a":' * depth + "1" + "}" * depth + "]"  # bad_constant, the dict's repr shown whole
    return [calls, "[" * depth + "]" * depth, dicts, "[" * depth, calls[:-1]]


def _nested(depth: int, leaf=None, key: str | None = None):
    """leaf inside depth lists, or depth objects of one key when key is given."""
    for _ in range(depth):
        leaf = [leaf] if key is None else {key: leaf}
    return leaf


def _deep_cases() -> list[Case]:
    """Deep requests: pydantic validates a JsonValue to 255 levels (99 on Windows: its RECURSION_GUARD_LIMIT differs
    by platform), json.loads reads 9,996, the App 500. Both limits are tested on each platform: a form 100 levels deep
    passes on Linux and is refused on Windows, each as the Python there answers.

    A refusal leaves pydantic-core's recursion guard as it was mid-way: on Windows each one lowers the limit of the rest
    of the request by a level, and everywhere a refused None, bool, small int or short str (an object CPython shares
    between equal values) is refused as a cycle wherever it recurs. Each leaf is refused at both limits, so each case
    tests one platform's answer and the other's not mistaking an equal value of its own for a shared one."""
    mixed = [{"k": [_nested(126, "x")]}]  # lists and objects in turn
    edges = (98, 99, 100, 101, 254, 255, 256, 257)
    forms = [[_nested(depth, "x")] for depth in edges] + [[_nested(depth, 1, key="k")] for depth in edges]
    forms += [
        [_nested(300, "x")],
        [_nested(254, [])],
        [_nested(255, [])],
        [_nested(254, "x"), [_nested(254, "x"), _nested(300)], {"a": _nested(260), "b": 1}],
        [_nested(126, mixed)],
        [_nested(300)] * 5,
        [_nested(120)] * 101
        + ["x", "x", 5, 300, None, [None], {"k": True}],  # Windows: 99 refusals leave the rest no level
    ]
    leaves = [None, True, False, 0, 1, -5, -6, 256, 257, 1.0, "x", "\xe9", "\xff", "\u0100", "\u4e2d", "", "xy"]
    forms += [[_nested(depth, leaf), leaf, [leaf], {"k": leaf}] for depth in (99, 255) for leaf in leaves]
    forms += [[_nested(depth, True), 1, _nested(depth, 1), True, 1] for depth in (99, 255)]  # True is not 1
    found = [Case("formula_format", json.dumps({"forms": f}).encode()) for f in forms]
    for depth in (99, 255):  # -0 is the int 0, a shared object
        deep = "[" * depth + "0" + "]" * depth
        found += [Case("formula_format", f'{{"forms": [{deep}, -0, "\\u0078", "x"]}}'.encode())]
    found += [Case("jobs_start", json.dumps({"kind": "data_own_import", "request": {"z": _nested(depth)}}).encode())
              for depth in (98, 99, 254, 255)]  # fmt: skip
    found += [Case("labels", json.dumps({"a": _nested(499)}).encode())]  # 500 levels with the body's object
    found += [Case("labels", json.dumps({"a": _nested(500)}).encode(), TOO_DEEP)]
    return found


class _Request:
    """What app._body reads of a request: its body."""

    def __init__(self, raw: bytes) -> None:
        self.raw = raw

    async def body(self) -> bytes:
        return self.raw


def _body_of(body: bytes) -> dict:
    """A body for the fixture: its text when it is UTF-8 Python reads as such, else its bytes in hex."""
    try:
        text = body.decode("utf-8")
    except UnicodeDecodeError:
        return {"body_hex": body.hex()}
    return {"body": text} if not text.startswith("\ufeff") else {"body_hex": body.hex()}


def python_answer(case: Case, home: Path) -> str:
    """The Python version's JSON for case: the result or the ErrorBody; "valid" when it accepts the request of an
    operation the Rust version does not compute, which Rust then refuses with not_ported."""
    from typing import get_type_hints

    from wequant.api.app import _body
    from wequant.service import Context, ServiceError
    from wequant.service.base import error_body, failure
    from wequant.service.contract import OPERATIONS
    from wequant.service.details import validated
    from wequant.service.queue import Jobs

    operation = next((o for o in OPERATIONS if o.__name__ == case.operation), None)
    if operation is None:
        return "unknown"
    try:
        parsed = validated(get_type_hints(operation)["request"], asyncio.run(_body(_Request(case.body))))
        if case.operation not in PORTED:
            return "valid"
        context = Context(home, clock=lambda: CLOCK, jobs=Jobs(home, {}))  # with a job queue, as wequant serve has
        return operation(parsed, context).model_dump_json()
    except ServiceError as error:
        return error_body(error).model_dump_json()
    except Exception as error:  # as app._respond: anything else is failure's body (INTERNAL)
        return failure(error).model_dump_json()


def rust_answer(case: Case, home: Path, command: list[str]) -> str:
    """What command (the call example, or wq op) prints for case's body."""
    done = subprocess.run([*command, case.operation, "--home", str(home)], input=case.body, capture_output=True)
    if not done.stdout.strip():
        raise SystemExit(f"{command} printed nothing (exit {done.returncode}): {done.stderr.decode(errors='replace')}")
    return done.stdout.decode("utf-8").removesuffix("\n")


def compared(case: Case, python: str, rust: str) -> tuple[list[str], bool]:
    """The differences, and whether the bytes are the same."""
    found = json.loads(rust)
    if python in ("valid", "unknown"):
        code = "not_ported" if python == "valid" else "unknown_operation"
        ok = isinstance(found, dict) and found.get("detail", [{}])[0].get("code") == code
        return ([] if ok else [f"$: Python {python}, Rust {rust[:200]}"]), True
    expected = json.loads(python)
    if case.operation == "schema" and "operations" in expected:
        found = schema_subset(found, expected)[0]  # without the operations only the App has (wq_service::app_only)
        expected = schema_subset(expected, found)[0]
        return differences(expected, found), _bytes(expected) == _bytes(found)
    if case.operation == "data_build_estimate" and "bytes" in found:
        app_only = ("bytes", "history_bytes", "history_seconds")  # wq_service::app_only::FIELDS
        found = {key: value for key, value in found.items() if key not in app_only}
        return differences(expected, found), _bytes(found) == python
    if case.operation == "labels" and "error_codes" in expected:
        found = _python_labels(found, expected)
        return differences(expected, found), _bytes(found) == python
    return differences(expected, found), python == rust


def _bytes(value) -> str:
    """value in the bytes the service writes."""
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False)


def _python_labels(rust: dict, python: dict) -> dict:
    """Rust's labels answer without the issue kinds and actions, metric reasons, error codes and version reasons Python
    lacks, and with Python's words where the App has its own (wq_service::app_only, whose tests hold the rest to
    Python's answer byte for byte)."""
    cut = dict(rust)
    for key in ("issue_kinds", "issue_actions", "metric_reasons", "error_codes", "version_reasons"):
        known = {entry["code"] for entry in python[key]}
        cut[key] = [entry for entry in rust.get(key, []) if entry["code"] in known]
    for key, codes in OWN_WORDS.items():
        theirs = {entry["code"]: entry for entry in python[key] if entry["code"] in codes}
        cut[key] = [theirs.get(entry["code"], entry) for entry in cut[key]]
    return cut


def fixture_rows(home: Path) -> list[dict]:
    """The cases and Python's answers, as validation.rs reads them: a long answer once, then by the index of its first
    case; the schema operation's full answer left out (tests/schema.rs holds the Rust schema to the snapshot)."""
    rows, seen = [], {}
    for case in cases():
        python = python_answer(case, home).replace(json.dumps(str(home))[1:-1], "{home}")
        if case.operation == "schema" and not python.startswith('{"exit"'):
            continue
        row = {"operation": case.operation, **_body_of(case.body), "python": python}
        if python in seen:
            row = row | {"python": None, "python_of": seen[python]}
        elif len(python) > 1000:
            seen[python] = len(rows)
        rows.append(row | ({"expected": case.expected} if case.expected else {}))
    return rows


def write_fixture(directory: Path) -> list[Path]:
    """Write the fixture into directory (made if missing) and return its path. Python only; the data root is an empty
    directory made for the run, written {home}, so nothing of this machine's data, settings or clock reaches the
    answers."""
    with tempfile.TemporaryDirectory() as home:
        rows = fixture_rows(Path(home))
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / FIXTURE
    text = json.dumps(rows, ensure_ascii=False, indent=1) + "\n"
    path.write_text(text, encoding="utf-8", newline="\n")  # LF on Windows too: the same bytes on every machine
    return [path]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.diff.service_types", description=__doc__.split("\n")[0])
    parser.add_argument("--call", type=Path, default=CALL, help="wq-service's call example (built if missing)")
    parser.add_argument("--wq", type=Path, help="run the cases through this wq binary's `wq op` instead")
    args = parser.parse_args(argv)
    if args.wq is None and args.call == CALL:
        subprocess.run(["cargo", "build", "-q", "-p", "wq-service", "--example", "call"], cwd=REPO, check=True)
    command = [str(args.wq), "op"] if args.wq else [str(args.call)]
    total, failed, same_bytes = 0, 0, 0
    with tempfile.TemporaryDirectory() as home:
        for case in cases():
            python, rust = python_answer(case, Path(home)), rust_answer(case, Path(home), command)
            found, identical = compared(case, python, rust)
            total, same_bytes = total + 1, same_bytes + identical
            why = case.expected
            verdict = "same" if not found else ("expected difference" if why else "DIFFERENT")
            failed += bool(found) and not why
            body = case.body.decode("utf-8", errors="backslashreplace")
            print(f"{case.operation} {body[:100]}: {verdict}{'' if identical else ' (bytes differ)'}")
            for line in found[:8]:
                print(f"  {line}")
            if found and why:
                print(f"  why: {why}")
    print(f"{total} cases: {total - failed} as expected, {failed} different; {same_bytes} with the same bytes")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
