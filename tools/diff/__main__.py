"""Differential test of one operation: each request runs in the Python version (the service function, answering the
JSON `wequant serve` would) and in the Rust one (`wq op <name>`), and the two answers are compared.

Run: uv run python -m tools.diff OPERATION REQUEST... --home DIR [--wq PATH]
A REQUEST is a JSON object, or a .json file holding one or a list of them; none means {}. --home is required, so the
user's own data root is never used by accident. Exit 0: the same answers; 1: a difference; 2: bad arguments.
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


def compare(name: str, requests: list[dict], home: Path, command: list[str]) -> list[list[str]]:
    """For each request, the differences between the two versions' answers (empty: the same)."""
    return [
        differences(json.loads(python_answer(name, r, home)), json.loads(rust_answer(name, r, home, command)))
        for r in requests
    ]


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
    requests = requests_of(args.requests)
    results = compare(args.operation, requests, args.home, [str(args.wq)])
    for request, found in zip(requests, results, strict=True):
        print(f"{args.operation} {json.dumps(request, ensure_ascii=False)}: {'same' if not found else 'DIFFERENT'}")
        for line in found:
            print(f"  {line}")
    return 1 if any(results) else 0


if __name__ == "__main__":
    raise SystemExit(main())
