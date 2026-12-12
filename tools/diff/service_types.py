"""The service contract layer of the Rust version (crates/wq-service) against the Python one: request bodies through
both, as POST /api/<operation> reads them, and the answers compared.

Each case is an operation and a body's bytes. Python: app._body, details.validated, then the operation for the ones
Rust computes (labels, schema, formula_vocab, strategy_schema), or error_body of the failure; Rust: the call example
of wq-service (wq_service::call_body), or with --wq `wq op` (wq_service::call on a serde_json Value). Answers are compared as tools.diff.compare compares them (keys in any order,
floats by their bits); a request Python accepts for an operation Rust does not compute yet must get not_ported. The
bytes are compared too, and reported.

Run: uv run python -m tools.diff.service_types [--fixture [PATH]] [--call PATH | --wq PATH]
Exit 0: no difference but the expected ones; 1: a difference. --fixture writes the cases and Python's answers for the
Rust test (crates/wq-service/tests/validation.rs).
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

from tools.diff.compare import differences

REPO = Path(__file__).resolve().parents[2]
CALL = REPO / "target" / "debug" / "examples" / ("call.exe" if os.name == "nt" else "call")
FIXTURE = REPO / "crates" / "wq-service" / "tests" / "fixtures" / "service_cases.json"
PORTED = ("labels", "schema", "formula_vocab", "strategy_schema")
CORE = "the core's strategy checks (Strategy.from_form) add details for an inline strategy pydantic refuses (P4)"
UNTYPED = "the operations outside this track have no request types in Rust yet: any request gets not_ported unchecked"
LOSSY = "wq op reads the body into a serde_json Value: no NaN or infinity, no int beyond 64 bits, keys sorted"
SUBSET = "Rust lists its 63 operations and their models, Python all 90 (the rest wait for the plan's decision)"


@dataclass(frozen=True)
class Case:
    operation: str
    body: bytes
    expected: str = ""  # why the answers may differ; empty: they must not
    lossy: bool = False  # the body holds what a serde_json Value cannot: wq op (and the desktop shell) answer otherwise


def cases() -> list[Case]:
    """Bodies refused for each reason pydantic and the HTTP layer have, a few accepted, and the static operations."""
    found = [Case(op, b"{}") for op in PORTED]
    found += [Case("labels", body) for body in (b"", b"  \n", b"\x0c", b"nope", b"{", b'{"a" 1}', b"[1]", b"1", b'"x"')]
    found += [Case("labels", body) for body in (b"null", b'{"a": 1,}', b"NaN", b"\xff{}", b"{}\n x", b'{"x": 1}')]
    found += [Case("labels", b"\xef\xbb\xbf{}"), Case("labels", "{}".encode("utf-16")), Case("labels", b'"\xe4\x41"')]
    found += [Case("labels", b'{"a": "\\ud800"}'), Case("labels", b'{"z": 1, "a": 2, "z": 3}', lossy=True)]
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
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": NaN}', lossy=True),
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": Infinity}', lossy=True),
        Case("data_bars", b'{"codes": ["600000.SH"], "data_version": 1000000000000000000000000000000}', lossy=True),
    ]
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
    ]
    found += [Case("strategy_validate", json.dumps({"strategy": s}).encode()) for s in strategy]
    found += [
        Case("strategy_validate", b'{"strategy": {"max_weight": NaN}}', lossy=True),
        Case("strategy_validate", json.dumps({"strategy": {"filters": [{"conditions": 5}]}}).encode()),
        Case(
            "strategy_validate", json.dumps({"strategy": {"filters": [{"name": "", "expr": "close"}]}}).encode(), CORE
        ),
        Case(
            "strategy_validate",
            json.dumps({"strategy": {"pool": {"stocks": {"codes": ["600000.SH"] * 2}}}}).encode(),
            CORE,
        ),
    ]
    requests = [
        ("strategy_validate", {"strategy": 5}),
        ("strategy_validate", {"strategy": None}),
        ("strategy_validate", {}),
        ("strategy_validate", {"strategy": {}, "saved": {"id": "x"}}),
        ("strategy_validate", {"saved": {"id": ""}}),
        ("strategy_validate", {"saved": {"id": "x", "n": 0}, "bogus": 1, "zzz": 2}),
        ("strategy_validate", {"saved": {"id": "x"}}),
        ("strategy_save", {}),
        ("strategy_save", {"strategy": {}, "code": "x"}),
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
        ("jobs_start", {"kind": "backtest", "request": {"z": 1, "a": [1, {"b": None}]}}),
        ("jobs_show", {"id": "x"}),
        ("settings_update", {"runs_limit_gb": 0}),
        ("pools_save", {"name": "p", "codes": ["600000.SH", "600000.SH"]}),
        ("expr_check", {"form": 5}),
        ("formula_vocab", {"x": 1}),
        ("schema", {"operations": True}),
    ]
    found += [Case(op, json.dumps(r).encode()) for op, r in requests]
    found += [Case("nothing", b"{}"), Case("data_build", b'{"anything": 1}', UNTYPED)]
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
    from wequant.service.base import error_body
    from wequant.service.contract import OPERATIONS
    from wequant.service.details import validated

    operation = next((o for o in OPERATIONS if o.__name__ == case.operation), None)
    if operation is None:
        return "unknown"
    try:
        parsed = validated(get_type_hints(operation)["request"], asyncio.run(_body(_Request(case.body))))
        if case.operation not in PORTED:
            return "valid"
        return operation(parsed, Context(home)).model_dump_json()
    except ServiceError as error:
        return error_body(error).model_dump_json()


def rust_answer(case: Case, home: Path, command: list[str]) -> str:
    """What command (the call example, or wq op) prints for case's body."""
    done = subprocess.run([*command, case.operation, "--home", str(home)], input=case.body, capture_output=True)
    if not done.stdout.strip():
        raise SystemExit(f"{command} printed nothing (exit {done.returncode}): {done.stderr.decode(errors='replace')}")
    return done.stdout.decode("utf-8").removesuffix("\n")


def subset(python: dict, rust: dict) -> dict:
    """The Python schema document cut to the operations and models the Rust one has."""
    names = {o["operation"] for o in rust["operations"]}
    return python | {
        "operations": [o for o in python["operations"] if o["operation"] in names],
        "$defs": {k: v for k, v in python["$defs"].items() if k in rust["$defs"]},
    }


def compared(case: Case, python: str, rust: str) -> tuple[list[str], bool]:
    """The differences, and whether the bytes are the same."""
    found = json.loads(rust)
    if python in ("valid", "unknown"):
        code = "not_ported" if python == "valid" else "unknown_operation"
        ok = isinstance(found, dict) and found.get("detail", [{}])[0].get("code") == code
        return ([] if ok else [f"$: Python {python}, Rust {rust[:200]}"]), True
    expected = json.loads(python)
    if case.operation == "schema" and "operations" in expected:
        expected = subset(expected, found)
        return differences(expected, found), json.dumps(expected, separators=(",", ":"), ensure_ascii=False) == rust
    return differences(expected, found), python == rust


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.diff.service_types", description=__doc__.split("\n")[0])
    parser.add_argument("--call", type=Path, default=CALL, help="wq-service's call example (built if missing)")
    parser.add_argument("--wq", type=Path, help="run the cases through this wq binary's `wq op` instead")
    parser.add_argument("--fixture", type=Path, nargs="?", const=FIXTURE, help="write the cases for the Rust test")
    args = parser.parse_args(argv)
    if args.wq is None and args.call == CALL:
        subprocess.run(["cargo", "build", "-q", "-p", "wq-service", "--example", "call"], cwd=REPO, check=True)
    command = [str(args.wq), "op"] if args.wq else [str(args.call)]
    failed, same_bytes, rows = 0, 0, []
    with tempfile.TemporaryDirectory() as home:
        for case in cases():
            python, rust = python_answer(case, Path(home)), rust_answer(case, Path(home), command)
            found, identical = compared(case, python, rust)
            same_bytes += identical
            why = case.expected or (LOSSY if case.lossy and args.wq else "")
            expected = case.expected or (SUBSET if case.operation == "schema" and not found else "")
            verdict = "same" if not found else ("expected difference" if why else "DIFFERENT")
            failed += bool(found) and not why
            body = case.body.decode("utf-8", errors="backslashreplace")
            print(f"{case.operation} {body[:100]}: {verdict}{'' if identical else ' (bytes differ)'}")
            for line in found[:8]:
                print(f"  {line}")
            if found and why:
                print(f"  why: {why}")
            rows.append(
                {"operation": case.operation, **_body_of(case.body), "python": python}
                | ({"expected": expected} if expected else {})
            )
    print(f"{len(rows)} cases: {len(rows) - failed} as expected, {failed} different; {same_bytes} with the same bytes")
    if args.fixture:
        kept, seen = [], {}
        for row in rows:
            if row["operation"] == "schema" and not row["python"].startswith('{"exit"'):
                continue  # Python's 90 operations; tests/schema.rs holds the Rust schema to the snapshot
            if row["python"] in seen:  # a long answer once, then by the index of its first case
                row = row | {"python": None, "python_of": seen[row["python"]]}
            elif len(row["python"]) > 1000:
                seen[row["python"]] = len(kept)
            kept.append(row)
        args.fixture.parent.mkdir(parents=True, exist_ok=True)
        args.fixture.write_text(json.dumps(kept, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {len(kept)} cases to {args.fixture}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
