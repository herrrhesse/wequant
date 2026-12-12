"""uv run python -m tools.fixtures [NAME...]: write the named fixture sets (no NAME: every one); see tools.fixtures."""

from __future__ import annotations

import argparse
import sys

from tools.fixtures import FIXTURES, REPO, replace


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.fixtures", description=__doc__.split(":")[1].strip())
    parser.add_argument("names", nargs="*", metavar="NAME", help=f"of {', '.join(FIXTURES)} (default: every one)")
    args = parser.parse_args(argv)
    unknown = [n for n in args.names if n not in FIXTURES]
    if unknown:
        print(f"no fixture set {', '.join(unknown)}; the sets are {', '.join(FIXTURES)}", file=sys.stderr)
        return 2
    for name in args.names or FIXTURES:
        fixture = FIXTURES[name]
        directory = REPO / fixture.directory
        replace(directory, fixture.write)
        print(f"{name}: {sum(1 for p in directory.iterdir() if p.is_file())} files -> {fixture.directory}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
