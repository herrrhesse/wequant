"""Differential test of one operation: each request runs in the Python version (the service function, answering the
JSON `wequant serve` would) and in the Rust one (`wq op <name>`), and the two answers are compared.

Run: uv run python -m tools.diff OPERATION REQUEST... --home DIR [--wq PATH]
A REQUEST is a JSON object, or a .json file holding one or a list of them; none means {}. --home is required, so the
user's own data root is never used by accident. Exit 0: the same answers; 1: a difference; 2: bad arguments.

The schema operation is compared as a subset: the Rust version's operations must be among the Python one's, and each
answer is cut to those operations and the models they reach; the Python operations the Rust version does not list yet
are named apart, not counted as differences.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

from tools.diff.compare import differences

REPO = Path(__file__).resolve().parents[2]
WQ = REPO / "target" / "debug" / ("wq.exe" if os.name == "nt" else "wq")


def python_answer(name: str, request: dict, home: Path) -> str:
    """The Python version's JSON for request: the result, or the ErrorBody of its failure."""
    from typing import get_type_hints

    from wequant.service import Context, ServiceError
    from wequant.service.base import error_body, failure
    from wequant.service.contract import OPERATIONS
    from wequant.service.details import validated

    operation = next((o for o in OPERATIONS if o.__name__ == name), None)
    if operation is None:
        raise SystemExit(f"no Python operation {name}")
    try:
        parsed = validated(get_type_hints(operation)["request"], request)
        return operation(parsed, Context(home)).model_dump_json()
    except ServiceError as error:
        return error_body(error).model_dump_json()
    except Exception as error:  # an operation's bug is an answer too: INTERNAL
        return failure(error).model_dump_json()


def rust_answer(name: str, request: dict, home: Path, command: list[str]) -> str:
    """The Rust version's JSON for request: what `command op name --home home` prints."""
    done = subprocess.run(
        [*command, "op", name, "--home", str(home)],
        input=json.dumps(request),
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if not done.stdout.strip():
        raise SystemExit(f"{' '.join(command)} printed nothing (exit {done.returncode}): {done.stderr.strip()}")
    return done.stdout


def schema_subset(python: dict, rust: dict) -> tuple[dict, list[str]]:
    """Python's schema document cut to the operations Rust lists and the models they reach (ErrorBody too), and the
    names of the Python operations Rust does not list. An operation or model Rust has beyond those stays a difference."""
    listed = {o["operation"] for o in rust.get("operations", [])}
    kept = [o for o in python["operations"] if o["operation"] in listed]
    defs = python.get("$defs", {})
    reached, todo = set(), [o[k] for o in kept for k in ("request", "result")] + ["ErrorBody"]
    while todo:
        name = todo.pop()
        if name in reached or name not in defs:
            continue
        reached.add(name)
        todo += _references(defs[name])
    cut = python | {"operations": kept, "$defs": {k: v for k, v in defs.items() if k in reached}}
    return cut, [o["operation"] for o in python["operations"] if o["operation"] not in listed]


def _references(value) -> list[str]:
    """The models a schema refers to ($ref: #/$defs/NAME), at any depth."""
    if isinstance(value, dict):
        found = [value["$ref"].rsplit("/", 1)[-1]] if isinstance(value.get("$ref"), str) else []
        return found + [name for v in value.values() for name in _references(v)]
    if isinstance(value, list):
        return [name for v in value for name in _references(v)]
    return []


def compared(name: str, request: dict, home: Path, command: list[str]) -> tuple[list[str], list[str]]:
    """The differences between the two versions' answers to request (empty: the same), and what is noted apart: the
    Python operations the Rust schema does not list yet."""
    python, rust = json.loads(python_answer(name, request, home)), json.loads(rust_answer(name, request, home, command))
    if name == "schema" and isinstance(rust, dict) and "operations" in python and "operations" in rust:
        python, missing = schema_subset(python, rust)
        return differences(python, rust), [f"not in Rust yet ({len(missing)}): {', '.join(missing)}"] if missing else []
    return differences(python, rust), []


def compare(name: str, requests: list[dict], home: Path, command: list[str]) -> list[list[str]]:
    """For each request, the differences between the two versions' answers (empty: the same)."""
    return [compared(name, r, home, command)[0] for r in requests]


def requests_of(given: list[str]) -> list[dict]:
    """The requests: inline JSON objects, or files of one object or a list of them."""
    found = []
    for item in given or ["{}"]:
        value = json.loads(item if item.lstrip().startswith(("{", "[")) else Path(item).read_text("utf-8"))
        found += value if isinstance(value, list) else [value]
    return found


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.diff", description=__doc__.split("\n")[0])
    parser.add_argument("operation")
    parser.add_argument("requests", nargs="*", help="JSON objects or .json files (default: {})")
    parser.add_argument("--home", type=Path, required=True, help="the data root both versions read")
    parser.add_argument("--wq", type=Path, default=Path(os.environ.get("WQ_BIN", WQ)), help="the wq binary")
    args = parser.parse_args(argv)
    if not args.wq.is_file():
        print(f"no wq at {args.wq}: run cargo build -p wq-cli, or give --wq", file=sys.stderr)
        return 2
    failed = False
    for request in requests_of(args.requests):
        found, noted = compared(args.operation, request, args.home, [str(args.wq)])
        failed |= bool(found)
        print(f"{args.operation} {json.dumps(request, ensure_ascii=False)}: {'same' if not found else 'DIFFERENT'}")
        for line in found + noted:
            print(f"  {line}")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
