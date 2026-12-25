"""The backtest records of a WeQuant home as the App keeps them, runs/<id>.wqrun (docs/app-format.md, 回测记录). They keep
their ids and can be read there, not run again: the App's data versions are other files. An export converts them; this
command does it alone, into a directory exported before.

Run: python -m tools.app_export.runs --home H --app DIR

Only reads the home. A record that is there already stays as it is, and none is removed, whatever the limit.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import math
import struct
from collections.abc import Iterator
from pathlib import Path

import numpy as np
import polars as pl

from tools.app_export import appfmt
from wequant.canonical import canonical
from wequant.data.store import Store, version_name
from wequant.rules.book import default_book, fees_in_force
from wequant.runs import Archive, Run
from wequant.runs.archive import ID, RUNS
from wequant.runs.record import run_files
from wequant.storage import settings

FORMAT = 1  # wq-store's RECORD_FORMAT
EXTENSION = ".wqrun"
MAGIC = b"WQRUN\0\0\0"
GB = 1 << 30
LIBRARIES = ("python", "numpy", "polars", "numba")
TABLES = ("daily", "positions", "orders", "delisted", "picks", "funnel", "verdicts", "detail", "anomalies", "exits")


def put(home: Path, app: Path) -> dict:
    """Convert home's records into app, whose write lock the caller holds, its pinned ones pinned there too: how many,
    how large they are together and the limit, and in words what that means for them."""
    archive = Archive(home / RUNS)
    folder = app / RUNS
    kept_limit = _limit(home, app)
    names = sorted(path.name for path in archive.root.iterdir()) if archive.root.is_dir() else []
    versions = _version_names(home)
    made, there, unreadable = [], [], []
    for run_id in filter(ID.fullmatch, names):
        path = folder / f"{run_id}{EXTENSION}"
        if path.exists():
            there.append(run_id)
            continue
        try:
            run, notes = archive.load(run_id), archive.notes(run_id)
            if notes.get("store_version_name") is None:  # archived before names were noted
                notes["store_version_name"] = versions.get(run.store_version)
            data = record(run, notes)
        except (OSError, ValueError, KeyError, TypeError, pl.exceptions.PolarsError):
            unreadable.append(run_id)
            continue
        appfmt.write_atomic(app, path, data)
        made.append(run_id)
    unpinned = _pin(home, app, {*made, *there})
    total = sum(path.stat().st_size for path in folder.glob(f"*{EXTENSION}")) if folder.is_dir() else 0
    now, problems = settings.load(app)
    limit = now.runs_limit_gb
    found = {"converted": len(made), "there": len(there), "unreadable": unreadable, "bytes": total}
    return found | {"limit_gb": limit, "said": _said(found, limit, _keeps_all(problems), unpinned) + kept_limit}


def _version_names(home: Path) -> dict[int, str]:
    """The names of the versions home still keeps: once they are gone, or their manifest does not read, nothing tells
    them."""
    store, names = Store(home), {}
    for version in store.versions():
        with contextlib.suppress(OSError, ValueError, KeyError, TypeError, AttributeError):
            names[version] = version_name(store.manifest(version))
    return names


def record(run: Run, notes: dict) -> bytes:
    """The record file of run, saved with notes (provenance.json)."""
    files, daily = run_files(run), run.ledger.daily
    tables = {name: getattr(run.ledger, name) for name in ("daily", "positions", "orders", "delisted")}
    tables |= {name: getattr(run, name) for name in ("picks", "funnel", "detail", "anomalies", "exits")}
    verdicts = run.detail.columns[2 : run.detail.columns.index("scored")]  # after date and code
    tables["verdicts"] = pl.DataFrame({"name": verdicts}, schema={"name": pl.String})
    about = {
        "id": run.id,
        "inputs": run.inputs,
        "anchor": run.anchor.isoformat(),
        "start": daily["date"][0].isoformat(),
        "end": daily["date"][-1].isoformat(),
        "next_open": None,
        "fees": _fees(run),
        "detail": {"rows": run.detail.height, "sha256": _digest(run.detail, verdicts)},
    }
    chosen = run.picks.select("date", "code").with_columns(chosen=True)
    kept = run.detail.join(chosen, on=["date", "code"], how="left", maintain_order="left")
    tables["detail"] = (
        kept.filter(pl.col("held") | pl.col("chosen"))
        .drop("chosen")
        .rename({name: f"v{i}" for i, name in enumerate(verdicts)})
    )
    warnings = [{"code": code, "text": text, "params": params} for code, (text, params) in run.warnings.items()]
    return _file(
        [
            ("run.json", canonical(about).encode()),
            ("made.json", canonical(_made(run, notes)).encode()),
            ("metrics.json", files["metrics.json"]),
            ("warnings.json", canonical(warnings).encode()),
            *_parts({name: tables[name] for name in TABLES if tables[name] is not None}),
        ]
    )


def _made(run: Run, notes: dict) -> dict:
    """How the record came to be, which no comparison looks at; Python notes no system."""
    return {
        "from": "python",
        "code_version": notes["code_version"],
        "created_at": notes["created_at"],
        "os": None,
        "arch": None,
        "libraries": {name: notes[name] for name in LIBRARIES if name in notes},
        "store_version": run.store_version,
        "store_version_name": notes.get("store_version_name"),
        "warnings": notes.get("warnings", []),
    }


def _fees(run: Run) -> list[dict] | None:
    """The stamp-tax and transfer-fee rules of the run's days; None where the rules have changed since."""
    book, days = default_book(), run.ledger.daily["date"]
    if not run.inputs["rules_key"].startswith(book.digest[:12]):  # as Panel.rules_key has it
        return None
    return [
        {
            "table": table,
            "id": rule.id,
            "since": rule.since.isoformat(),
            "until": None if until is None else until.isoformat(),
            "exchanges": None if table == "stamp_tax" else list(rule.exchanges),
            "buy_rate": float(rule.buy),
            "sell_rate": float(rule.sell),
            "basis": None if table == "stamp_tax" else rule.basis,
            "note": rule.confirm,
        }
        for table, rule, until in fees_in_force(book, days[0], days[-1])
    ]


def _digest(detail: pl.DataFrame, verdicts: list[str]) -> str:
    """The sha256 of every stock looked at, row after row: what the record leaves out can still be compared."""
    flags = [*verdicts, "scored"]
    kinds = [("date", "<i4"), ("code", "S16"), *((f"v{i}", "i1") for i in range(len(flags))), ("rank", "<i4")]
    rows = np.zeros(detail.height, dtype=kinds)
    rows["date"], rows["rank"] = appfmt.days(detail["date"].to_numpy()), _counts(detail["rank"])
    rows["code"] = appfmt.codes_s16(detail["code"].to_list())
    for i, name in enumerate(flags):
        rows[f"v{i}"] = _flags(detail[name])
    return hashlib.sha256(rows.tobytes()).hexdigest()


def _parts(tables: dict[str, pl.DataFrame]) -> Iterator[tuple[str, bytes]]:
    """The codes and texts that the tables count in, both in order, then the tables."""
    codes, texts = set(), set()
    for table in tables.values():
        for column in table:
            if column.name == "code":
                codes.update(column)
            elif column.dtype in (pl.String, pl.Enum):
                texts.update(column.drop_nulls())
    codes, texts = sorted(codes), sorted(texts)
    ends = np.cumsum([len(text.encode()) for text in texts], dtype=np.int64)
    yield "codes", appfmt.columns_bytes((("code", "s16"),), {"code": appfmt.codes_s16(codes)})
    yield "texts", appfmt.columns_bytes((("end", "u32"),), {"end": ends})
    yield "utf8", "".join(texts).encode()
    places = {"code": {code: i for i, code in enumerate(codes)}, "text": {text: i for i, text in enumerate(texts)}}
    for name, table in tables.items():
        columns = {column.name: _column(column, places) for column in table}
        spec = tuple((key, dtype) for key, (dtype, _) in columns.items())
        yield name, appfmt.columns_bytes(spec, {key: values for key, (_, values) in columns.items()})


def _column(column: pl.Series, places: dict[str, dict[str, int]]) -> tuple[str, np.ndarray]:
    """A column as the record has it: its type there, and its values."""
    if column.name == "code":
        return "i32", np.array([places["code"][code] for code in column], dtype=np.int32)
    if column.dtype in (pl.String, pl.Enum):
        return "i16", np.array([-1 if text is None else places["text"][text] for text in column], dtype=np.int16)
    if column.dtype == pl.Date:
        return "i32", appfmt.days(column.to_numpy())
    if column.dtype == pl.Boolean:
        return "i8", _flags(column)
    if column.dtype == pl.Float64:
        return "f64", column.fill_null(np.nan).to_numpy()
    return "i32", _counts(column)


def _flags(column: pl.Series) -> np.ndarray:
    return column.cast(pl.Int8).fill_null(-1).to_numpy()


def _counts(column: pl.Series) -> np.ndarray:
    return column.cast(pl.Int32).fill_null(-1).to_numpy()


def _file(parts: list[tuple[str, bytes]]) -> bytes:
    """wq_store::record_bytes: the header, the directory, then each part on a multiple of 8."""
    at, entries, padded = appfmt.HEADER * (1 + len(parts)), [], []
    for name, data in parts:
        entries.append(struct.pack("<16sQQ", name.encode("ascii"), at, len(data)) + hashlib.sha256(data).digest())
        padded.append(data + bytes(-len(data) % 8))
        at += len(padded[-1])
    head = struct.pack("<8sH6xQQ", MAGIC, FORMAT, len(parts), at)
    directory = b"".join(entries)
    return b"".join([head, hashlib.sha256(head + directory).digest(), directory, *padded])


def _limit(home: Path, app: Path) -> str:
    """Give app home's size limit, unless it has settings of its own; in words, where it does not get it."""
    if not (home / settings.FILE).exists():
        return ""
    given, there = (settings.load(root)[0].runs_limit_gb for root in (home, app))
    if given == there:
        return ""
    if not _is_finite(given):
        return "Python 版设的上限太大，桌面版用不了，没有带过来。"
    if (app / settings.FILE).exists():
        return f"Python 版设的上限是 {given:g} GB，和桌面版的不同，没有改桌面版的。"
    settings.change(app, lambda now: {"runs_limit_gb": given})
    return ""


def _is_finite(number: float) -> bool:
    try:
        return math.isfinite(number)
    except OverflowError:  # an int no float holds, which Python's settings take
        return False


def _pin(home: Path, app: Path, records: set[str]) -> list[str]:
    """Pin in app those of records that home pins; the ones it could not, where app's settings do not read."""
    pinned = records.intersection(settings.load(home)[0].pinned_runs)
    there, problems = settings.load(app)
    if problems:
        return sorted(pinned.difference(there.pinned_runs))
    if not pinned <= set(there.pinned_runs):
        settings.change(app, lambda now: {"pinned_runs": tuple(sorted(pinned.union(now.pinned_runs)))})
    return []


def _keeps_all(problems: list[str]) -> bool:
    """Whether the App deletes no run by itself, as its settings do not say which are to stay (wq_service's
    Loaded::retention): the file does not read, or the limit or the pinned runs in it do not."""
    return any(text.startswith((f"{settings.FILE} is not", "runs_limit_gb =", "pinned_runs =")) for text in problems)


def _said(found: dict, limit_gb: float, keeps_all: bool, unpinned: list[str]) -> str:
    size, limit = f"{found['bytes'] / GB:.2f} GB", f"{limit_gb:g} GB"
    said = [f"转了 {found['converted']} 条回测记录；桌面版现在一共 {size}，上限 {limit}。"]
    if keeps_all:
        said.append("桌面版设置里的上限或者置顶名单读不出来，重新设好以前不会自动删。")
    elif found["bytes"] > limit_gb * GB:
        said.append("已经超过上限：下次保存回测时会从最旧的删起，置顶的不删。想都留着，请先把上限调高。")
    if found["there"]:
        said.append(f"{found['there']} 条那里已经有了，没有动。")
    if found["unreadable"]:
        said.append(f"{len(found['unreadable'])} 条读不出来，没有转：{'、'.join(found['unreadable'])}。")
    if unpinned:
        said.append(f"桌面版的 settings.json 有读不出来的地方，没有改它；这些记录原来是置顶的：{'、'.join(unpinned)}。")
    return "".join(said)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.runs", description=__doc__.split("\n\n")[0])
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home to read (never written)")
    parser.add_argument("--app", type=Path, required=True, help="an App data directory, exported before")
    args = parser.parse_args(argv)
    try:
        with appfmt.writing(args.app):
            print(put(args.home, args.app)["said"])
    except ValueError as error:
        parser.error(f"--app is no App data directory this version writes: {error}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
