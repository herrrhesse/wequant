"""What keeping versions costs on disk: the four roles of a data directory, cut from a real home at their worst ages.

Run: python -m tools.app_export.retention --home H --cache C --out DIR [--today YYYY-MM-DD] [--report FILE]

The home's data is exported (export(as_of=...)) as it stood on four days, oldest first, into one new App data
directory, so equal files are shared as they would be: the reliable version 14 days before today, the candidate 7 days
before, the previous version the trading day before, the current version today. The marks are set as the roles would
have them, so the Python writer keeps all four. Then the bytes of the files each set of kept versions needs, counted
once: current alone, plus previous, plus candidate, plus reliable. The year-end estimate scales the current year's
blocks to a full year: at the year's end every version holds its own almost full current-year block.

The home is only read; the directory and the panel cache go where --out and --cache say.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import time
from pathlib import Path

import numpy as np

from tools.app_export import appfmt
from tools.app_export.export import export

ROLES = ("current", "previous", "candidate", "reliable")  # the order versions are added to what is kept


def cuts(calendar: np.ndarray, today: str) -> dict[str, str]:
    """The day each role's version was made: today's (the last trading day up to it), the trading day before, and 7
    and 14 days before."""
    days = calendar[calendar <= np.datetime64(today, "D")]
    current = days[-1]
    return {
        "reliable": str(current - np.timedelta64(14, "D")),
        "candidate": str(current - np.timedelta64(7, "D")),
        "previous": str(days[-2]),
        "current": str(current),
    }


def build(home: Path, cache: Path, out: Path, today: str) -> dict[str, int]:
    """Export the four versions, oldest first, and mark them; each role's version id."""
    from wequant.data.store import Store
    from wequant.panel.cache import PanelCache

    if out.exists():
        raise FileExistsError(f"{out} exists: the measurement needs a new directory")
    store = Store(home)
    calendar = np.asarray(PanelCache(store, store.manifest(None), cache).array("dates"))
    days = cuts(calendar, today)
    ids = {}
    for role in ("reliable", "candidate", "previous", "current"):
        began = time.perf_counter()
        made = export(home, out, cache=cache, as_of=days[role], created_at=f"{days[role]}T18:00:00+00:00")
        ids[role] = made["version"]
        print(f"{role}: version {made['version']} as of {days[role]}, {time.perf_counter() - began:.0f} s", flush=True)
        if role in ("reliable", "candidate"):  # as the roles would be: kept through the later commits
            manifest = appfmt.read_manifest(out)
            at = dt.datetime.now(dt.UTC).isoformat(timespec="seconds")
            manifest["marks"][role] = {"version": made["version"], "by": "auto", "at": at}
            appfmt.write_atomic(out, out / "manifest.json", json.dumps(manifest, indent=1).encode("utf-8") + b"\n")
    return ids


def _kind(rel: str, year: int) -> str:
    if rel.startswith("grid/"):
        return "grid: the current year" if rel.split("/")[2].startswith(f"{year}.") else "grid: earlier years"
    if rel.startswith("versions/"):
        return "versions/<id>.json"
    if rel.startswith("issues/"):
        return "issues"
    return rel.split(".")[0]  # axis/calendar, meta/members, issues/<sha> ...


def measure(out: Path, ids: dict[str, int]) -> dict:
    manifest = appfmt.read_manifest(out)
    docs = {role: appfmt.read_version(out, ids[role]) for role in ROLES}
    files = {role: {f"versions/{ids[role]}.json", *appfmt.version_files(docs[role])} for role in ROLES}
    size = {rel: (out / rel).stat().st_size for paths in files.values() for rel in paths}
    current = docs["current"]
    year = int(current["calendar"]["last"][:4])
    blocks = {name: {b["year"]: b for b in g["blocks"]} for name, g in current["grid"].items()}
    rows_now = next(iter(blocks.values()))[year]["rows"]
    rows_full = next(iter(blocks.values()))[year - 1]["rows"]  # the year before: a full year's trading days
    this_year = sum(b[year]["bytes"] for b in blocks.values())
    table, held, extra = [], set(), {}
    for n, role in enumerate(ROLES, 1):
        added = files[role] - held
        held |= files[role]
        by_kind: dict[str, int] = {}
        for rel in added:
            by_kind[_kind(rel, year)] = by_kind.get(_kind(rel, year), 0) + size[rel]
        extra[role] = by_kind
        table.append({"kept": n, "added": role, "version": ids[role], "bytes": sum(size[r] for r in held)})
    one = table[0]["bytes"]
    # Year end: every version's current-year blocks grow from rows_now to rows_full rows; the rest as measured.
    scale = rows_full / rows_now
    grown = this_year * (scale - 1)
    year_end = []
    for n, row in enumerate(table, 1):
        later = sum(sum(extra[r].values()) - extra[r].get("grid: the current year", 0) for r in ROLES[1:n])
        year_end.append({"kept": n, "bytes": round(one + grown + (n - 1) * this_year * scale + later)})
    return {
        "manifest": {k: manifest[k] for k in ("current", "previous", "marks")},
        "days": {role: docs[role]["calendar"]["last"] for role in ROLES},
        "codes": {role: docs[role]["codes"] for role in ROLES},
        "year": year,
        "rows": {"now": rows_now, "full_year": rows_full},
        "current_year_blocks": this_year,
        "table": table,
        "extra_by_kind": extra,
        "year_end": year_end,
        "extra_4_vs_1": {"bytes": table[3]["bytes"] - one, "share": (table[3]["bytes"] - one) / one},
        "year_end_extra_4_vs_1": {
            "bytes": year_end[3]["bytes"] - year_end[0]["bytes"],
            "share": (year_end[3]["bytes"] - year_end[0]["bytes"]) / year_end[0]["bytes"],
        },
    }


def markdown(m: dict) -> str:
    mb = 1e6
    lines = [
        "| 保留 | 加上的版本 | 数据日 | 磁盘 MB | 比只留 1 个多 MB | 多出 % |",
        "| ---: | --- | --- | ---: | ---: | ---: |",
    ]
    one = m["table"][0]["bytes"]
    for row in m["table"]:
        lines.append(
            f"| {row['kept']} | {row['added']} (v{row['version']}) | {m['days'][row['added']]} | "
            f"{row['bytes'] / mb:.1f} | {(row['bytes'] - one) / mb:.1f} | {(row['bytes'] - one) / one * 100:.1f} |"
        )
    lines += ["", "每个版本比前面的多出的文件（MB）：", ""]
    kinds = sorted({k for e in m["extra_by_kind"].values() for k in e})
    lines.append("| 版本 | " + " | ".join(kinds) + " |")
    lines.append("| --- |" + " ---: |" * len(kinds))
    for role, by_kind in m["extra_by_kind"].items():
        lines.append(f"| {role} | " + " | ".join(f"{by_kind.get(k, 0) / mb:.2f}" for k in kinds) + " |")
    first = m["year_end"][0]["bytes"]
    lines += [
        "",
        f"年底估算（当年块从 {m['rows']['now']} 行长到 {m['rows']['full_year']} 行；当年块现在合计 "
        f"{m['current_year_blocks'] / mb:.1f} MB）：",
        "",
        "| 保留 | 磁盘 MB | 比只留 1 个多 MB | 多出 % |",
        "| ---: | ---: | ---: | ---: |",
    ]
    for row in m["year_end"]:
        lines.append(
            f"| {row['kept']} | {row['bytes'] / mb:.1f} | {(row['bytes'] - first) / mb:.1f} | "
            f"{(row['bytes'] - first) / first * 100:.1f} |"
        )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.retention", description=__doc__.splitlines()[0])
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home to read (never written)")
    parser.add_argument("--cache", type=Path, required=True, help="panel cache folder")
    parser.add_argument("--out", type=Path, required=True, help="a new App data directory")
    parser.add_argument("--today", default="9999-12-31", help="the current version's day (default: the home's last)")
    parser.add_argument("--report", type=Path, help="write the numbers as JSON here")
    args = parser.parse_args(argv)
    for path in (args.out, args.cache):
        if path.resolve().is_relative_to(args.home.resolve()):
            parser.error(f"{path} must not be inside the home")
    ids = build(args.home, args.cache, args.out, args.today)
    found = measure(args.out, ids)
    if args.report:
        args.report.write_text(json.dumps(found, indent=1), "utf-8")
    print(markdown(found))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
