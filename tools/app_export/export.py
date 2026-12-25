"""Export one version of a WeQuant home to the App's data format: a new version of the App data directory.

Run: python -m tools.app_export.export --home H --out DIR [--cache C] [--version N] [--codes A,B] [--start D] [--end D]

Reads the home through wequant's own readers (Store, the panel builders, load_limits) and never writes it; the panel
arrays it builds go to --cache (a temporary folder by default). Every value is the one the Python panel reads: the
raw bars, daily_status, and the derived status, list_days, delisting and limits as the panel builds them.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import tempfile
import time
from importlib.resources import files
from pathlib import Path

import numpy as np
import polars as pl

from tools.app_export import appfmt, library, preclose, runs, trading_days
from tools.diff.__main__ import WQ
from wequant.data.delistings import OVERRIDES, classify, delisted, parse_overrides
from wequant.data.store import Store, tables_digest, version_name
from wequant.panel.cache import FORMAT as PANEL_FORMAT
from wequant.panel.cache import PanelCache
from wequant.panel.grid import cells, find_sorted, scatter
from wequant.panel.status import TRADED
from wequant.rules.book import default_book
from wequant.rules.limits import LIMITS_FORMAT
from wequant.rules.tables import load_limits
from wequant.version import code_version

REASON = "pipeline_export"


def export(
    home: Path,
    out: Path,
    *,
    cache: Path,
    version: int | None = None,
    codes: list[str] | None = None,
    start: str | None = None,
    end: str | None = None,
    created_at: str | None = None,
    code_version_as: str | None = None,
    as_of: str | None = None,
    preclose_sources: pl.DataFrame | None = None,
    wq: Path | None = None,
) -> dict:
    """Commit the home's version (current by default) as a new version of out, with the home's scope key when it has
    one and the version's name in the home (another of its day when a version of out has that name, appfmt.new_name);
    codes, start and end cut a subset (for test fixtures; the scope stays the home's). code_version_as replaces
    every code_version the version file would record (the exporter's and the home's own), so that a fixture's bytes do
    not depend on the commit that wrote it.

    as_of (YYYY-MM-DD) exports the whole market as it stood after that day's update, as near as the home can tell: its
    days up to then, the codes listed by then, their bar ranges and delistings as known then, adjustment events and
    index spans up to then (spans still open end there), index bars and issues up to then. For measuring what keeping
    versions of different days costs (tools.app_export.retention). preclose_sources (code, date, preclose_source)
    gives derived precloses their source codes where the home's own rule cannot tell (tools.app_merge.preclose).
    The home's published trading calendar goes with it (trading_days.put), and with the whole of its newest version its
    saved strategies and stock pools (library.put, which has the program wq read the copies) and its backtest records
    (runs.put). Returns what was written."""
    if as_of is not None:
        if codes is not None or end is not None:
            raise ValueError("as_of cuts the codes and the days itself")
        end = as_of
    store = Store(home)
    manifest = store.manifest(version)
    if manifest is None:
        raise LookupError(f"{home} has no manifest" + ("" if version is None else f" for version {version}"))
    src = PanelCache(store, manifest, Path(cache))
    dates, names = np.asarray(src.array("dates")), np.asarray(src.array("codes"))
    lo = 0 if start is None else int(np.searchsorted(dates, np.datetime64(start, "D"), "left"))
    hi = len(dates) if end is None else int(np.searchsorted(dates, np.datetime64(end, "D"), "right"))
    rows = slice(lo, hi)
    if as_of is not None:
        listed = src.scan("securities").filter(pl.col("first_date") <= np.datetime64(as_of, "D").item()).collect()
        codes = listed["code"].to_list()
    if codes is None:
        cols = np.arange(len(names))
    else:
        cols, found = find_sorted(names, np.asarray(sorted(codes)))
        if not found.all():
            raise LookupError(f"codes not in the home: {sorted(set(codes) - set(names.tolist()))}")
    held = names[cols].tolist()
    securities = src.scan("securities").sort("code").collect()[cols]
    day = None if as_of is None else dates[hi - 1].item()  # the last trading day as_of
    if day is not None:
        securities = securities.with_columns(
            last_date=pl.min_horizontal("last_date", pl.lit(day)),
            delist_date=pl.when(pl.col("delist_date") <= day).then("delist_date"),
        )
    published = trading_days.published(Path(home))  # one that does not read stops the export before it writes
    with appfmt.Writer(out) as writer:
        base = writer.base_codes()
        known = set(base)
        new = securities.sort("first_date", "code")["code"].to_list()
        axis = base + [code for code in new if code not in known]
        position = {code: j for j, code in enumerate(held)}
        take = np.array([position.get(code, -1) for code in axis], dtype=np.int64)

        def on_axis(grid: np.ndarray, fill) -> np.ndarray:
            """A full-grid array (panel rows and sorted codes) cut to the export's days and laid on the axis."""
            part = np.asarray(grid)[rows][:, cols]
            laid = np.full((part.shape[0], len(axis)), fill, dtype=part.dtype)
            laid[:, take >= 0] = part[:, take[take >= 0]]
            return laid

        calendar = appfmt.days(dates[rows])
        writer.put_calendar(calendar)
        writer.put_codes(axis)
        derived = zip(np.asarray(src.array("delisting_days"))[cols], np.asarray(src.array("list_days_bound"))[cols])
        overrides = _overrides(Path(home), Path(out))
        cut = {name: np.asarray(src.array(name))[rows][:, cols] for name in ("status", "close")}
        kinds = _delistings(
            securities, cut, dates[rows], parse_overrides(None if overrides is None else overrides.decode())
        )
        entries = {
            row["code"]: _security(row, int(days), bool(bound)) | {"delisting": kinds.get(row["code"])}
            for row, (days, bound) in zip(securities.iter_rows(named=True), derived)
        }
        writer.put_securities([entries.get(code) for code in axis])
        timings = {}
        sources = preclose.sources(src.scan("bars"), src.scan("adj_factor"), preclose_sources)
        for field in appfmt.FIELDS:
            began = time.perf_counter()
            writer.put_field(field.name, on_axis(_grid(src, field, sources), field.fill))
            timings[field.name] = round(time.perf_counter() - began, 3)
        index = {code: j for j, code in enumerate(axis)}
        writer.put_table("meta/factors", _factors(src, index, held, day))
        writer.put_table("meta/members", _members(src, day))
        writer.put_table("meta/index_bars", _index_bars(src, dates[rows]))
        whole = codes is None and start is None and end is None
        writer.put_issues(_issues(src, held, dates[rows], whole, day, sources))
        subset = {"codes": held, "start": str(dates[lo]), "end": str(dates[hi - 1])} if codes or start or end else None
        if as_of is not None:
            subset = {"as_of": as_of, "end": str(dates[hi - 1]), "codes": len(held)}
        params = {"store_version": manifest["version"]} | ({"subset": subset} if subset else {})
        digest = None if overrides is None else hashlib.sha256(overrides).hexdigest()
        source, scope = _source(manifest, code_version_as), manifest.get("scope") or None
        home_name = version_name(manifest)
        made = writer.commit(REASON, params, source, _derived(digest), created_at, scope, home_name)
        calendar_said = trading_days.put(published, Path(out))
        newest = whole and version is None
        saved = library.put(Path(home), Path(out), wq) if newest else None
        records = runs.put(Path(home), Path(out)) if newest else None
    differ = _differences(src, sources)
    named = {"name": appfmt.read_version(out, made)["name"], "home_name": home_name}
    counts = {"days": hi - lo, "codes": len(axis)}
    said = {"trading_days": calendar_said, "library": saved, "runs": records, "preclose_differences": differ}
    return {"version": made, **named, **counts, "seconds": timings, **said}


def _differences(src: PanelCache, sources: pl.DataFrame, cells: int = 100) -> dict:
    """The derived precloses the user's rule would not give: their count by year and source, and the first cells."""
    found = preclose.differences(src.scan("bars"), src.scan("adj_factor"), sources)
    by_year = found.group_by(year=pl.col("date").dt.year(), source="preclose_source").len().sort("year", "source")
    rows = found.head(cells).with_columns(pl.col("date").cast(pl.String))
    return {"bars": found.height, "by_year": by_year.to_dicts(), "cells": rows.to_dicts()}


def _security(row: dict, delisting_days: int, list_days_bound: bool) -> dict:
    text = {
        k: (None if row[k] is None else str(row[k])) for k in ("first_date", "last_date", "list_date", "delist_date")
    }
    return (
        {k: row[k] for k in ("code", "exchange", "board", "name", "source")}
        | text
        | {
            "delisting_days": delisting_days,
            "list_days_bound": list_days_bound,
        }
    )


def _overrides(home: Path, out: Path) -> bytes | None:
    """The home's overrides file, copied into the App directory: the kinds are derived with it there too. An App
    directory holding another one is refused rather than overwritten or left to disagree."""
    given, held = home / OVERRIDES, out / OVERRIDES
    found = given.read_bytes() if given.is_file() else None
    if held.is_file() and held.read_bytes() != found:
        raise ValueError(f"{held} is not the home's {OVERRIDES}: move it into the home, or remove it")
    if found is not None:
        held.parent.mkdir(parents=True, exist_ok=True)
        held.write_bytes(found)
    return found


def _delistings(securities: pl.DataFrame, cut: dict[str, np.ndarray], calendar: np.ndarray, overrides) -> dict:
    """The meta/securities delisting of each code that left the market, over the exported days
    (wequant.data.delistings.classify): its last bar is the last traded day among them."""
    chosen = np.flatnonzero(delisted(securities, calendar))
    traded = cut["status"][:, chosen] == TRADED
    row, ever = len(traded) - 1 - np.argmax(traded[::-1], axis=0), traded.any(axis=0)
    last_bar = np.where(ever, calendar[row], np.datetime64("NaT", "D"))
    last_close = np.where(ever, cut["close"][row, chosen], np.nan)
    codes = securities[chosen].with_columns(last_bar=pl.Series(last_bar, dtype=pl.Date), last_close=last_close)
    found = classify(codes, calendar, overrides)
    keys = {"kind": "kind", "by": "classified_by", "evidence": "evidence", "source": "source"}
    return {row["code"]: {k: row[c] for k, c in keys.items()} for row in found.iter_rows(named=True)}


def _place(src: PanelCache, frame: pl.DataFrame, values: np.ndarray, fill) -> np.ndarray:
    dates, codes = src.array("dates"), src.array("codes")
    rows, cols = cells(frame, dates, codes)
    return scatter((len(dates), len(codes)), rows, cols, values, fill)


def _grid(src: PanelCache, field: appfmt.Field, sources: pl.DataFrame | None = None) -> np.ndarray:
    """The field on the full grid of the panel (its rows, its sorted codes), in the field's App type; preclose_source
    places sources (preclose.sources)."""
    name, numpy_dtype = field.name, appfmt.DTYPES[field.dtype][1]
    if name in ("open", "high", "low", "close", "preclose", "volume", "amount", "turn"):
        frame = src.scan("bars", columns=["code", "date", name]).collect()
        if field.dtype == "f64":
            values = frame[name].cast(pl.Float64).to_numpy()  # null: NaN
        else:
            values = frame[name].fill_null(field.fill).to_numpy().astype(numpy_dtype)
        return _place(src, frame, values, numpy_dtype.type(field.fill))
    if name == "preclose_source":
        return _place(src, sources, sources["preclose_source"].to_numpy(), np.int8(-1))
    if name == "tradestatus":
        daily = src.scan("daily_status", columns=["code", "date", "tradestatus"]).collect()
        return _place(src, daily, daily["tradestatus"].cast(pl.Int8).to_numpy(), np.int8(-1))
    if name in ("st", "status", "list_days", "delisting"):
        grid = np.asarray(src.array(name))  # the panel's own builders
        assert grid.dtype == numpy_dtype, (name, grid.dtype)
        return grid
    limits = load_limits(src.store, manifest=src.manifest)
    if name == "limit_state":
        return _place(src, limits, limits["limit_state"].cast(pl.Int8).to_numpy(), np.int8(0))
    values = limits[name].fill_null(appfmt.NA_I32).cast(pl.Int32).to_numpy()
    return _place(src, limits, values, np.int32(appfmt.NA_I32))


def _factors(src: PanelCache, index: dict[str, int], held: list[str], known=None) -> dict[str, np.ndarray]:
    events = src.scan("adj_factor").filter(pl.col("code").is_in(held)).collect()
    if known is not None:
        events = events.filter(pl.col("ex_date") <= known)
    events = events.with_columns(col=pl.col("code").replace_strict(index, return_dtype=pl.UInt32)).sort(
        "col", "ex_date"
    )
    return {
        "col": events["col"].to_numpy(),
        "ex_date": appfmt.days(events["ex_date"].to_numpy()),
        "factor": events["factor"].to_numpy(),
    }


def _members(src: PanelCache, known=None) -> dict[str, np.ndarray]:
    """Every span: the panel's span of an index runs over all of its members, known codes or not. With known (as_of),
    the spans begun by then, ending there at the latest."""
    spans = src.scan("index_members").collect().sort("index_code", "code", "start_date")
    if known is not None:
        spans = spans.filter(pl.col("start_date") <= known).with_columns(
            end_date=pl.min_horizontal("end_date", pl.lit(known))
        )
    return {
        "index": appfmt.codes_s16(spans["index_code"].to_list()),
        "code": appfmt.codes_s16(spans["code"].to_list()),
        "start": appfmt.days(spans["start_date"].to_numpy()),
        "end": appfmt.days(spans["end_date"].to_numpy()),
    }


def _index_bars(src: PanelCache, dates: np.ndarray) -> dict[str, np.ndarray]:
    bars = src.scan("index_bars", start=dates[0].item(), end=dates[-1].item()).collect().sort("code", "date")
    return {
        "code": appfmt.codes_s16(bars["code"].to_list()),
        "date": appfmt.days(bars["date"].to_numpy()),
        **{k: bars[k].to_numpy().astype(np.int32) for k in ("open", "high", "low", "close")},
        "volume": bars["volume"].to_numpy().astype(np.int64),
        "amount": bars["amount"].cast(pl.Float64).to_numpy(),
    }


def _issues(
    src: PanelCache, held: list[str], dates: np.ndarray, whole: bool, known, sources: pl.DataFrame
) -> list[dict]:
    issues = preclose.limit_rows(src.scan("data_issues").collect(), sources)
    if known is not None:  # as_of: every issue recorded up to then, a removed code's included
        issues = issues.filter(pl.col("date") <= known)
    elif not whole:
        inside = pl.col("code").is_in(held) & pl.col("date").is_between(dates[0].item(), dates[-1].item())
        issues = issues.filter(inside)
    issues = issues.sort("table", "code", "date", "kind")
    return [row | {"date": str(row["date"])} for row in issues.iter_rows(named=True)]


def _source(manifest: dict, code_version_as: str | None = None) -> dict:
    meta = {k: v for k, v in manifest.items() if k != "tables"}
    source = {
        "kind": "wequant",
        "manifest": meta,
        "tables_digest": tables_digest(manifest),
        "code_version": code_version(),
    }
    return source if code_version_as is None else _replace(source, "code_version", code_version_as)


def _replace(value, key: str, by):
    """value with every key's value, at any depth, replaced by by."""
    if isinstance(value, dict):
        return {k: by if k == key else _replace(v, key, by) for k, v in value.items()}
    if isinstance(value, list):
        return [_replace(v, key, by) for v in value]
    return value


def _derived(overrides: str | None) -> dict:
    """What the stored derived fields were computed with; a change in any means exporting again. overrides: the
    sha256 of the overrides file's bytes (wq_store::delistings::DIGEST_KEY), None without one."""
    delisting = files("wequant.rules").joinpath("delisting.toml").read_bytes()
    return {
        "rules": default_book().digest,
        "limits_format": LIMITS_FORMAT,
        "panel_format": PANEL_FORMAT,
        "delisting_toml": hashlib.sha256(delisting).hexdigest(),
        "overrides": overrides,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.app_export.export", description=__doc__.splitlines()[0])
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home to read (never written)")
    parser.add_argument("--out", type=Path, required=True, help="the App data directory (created, or a new version)")
    parser.add_argument("--cache", type=Path, help="panel cache folder (default: a temporary one)")
    parser.add_argument("--version", type=int, help="the home's version to export (default: current)")
    parser.add_argument("--codes", help="comma-separated codes: a subset, for test fixtures")
    parser.add_argument("--start", help="first day of a subset, YYYY-MM-DD")
    parser.add_argument("--end", help="last day of a subset, YYYY-MM-DD")
    parser.add_argument("--created-at", help="the version's timestamp (default: now)")
    parser.add_argument("--wq", type=Path, default=WQ, help="the App's command, which checks the copied strategies")
    args = parser.parse_args(argv)
    if args.out.resolve().is_relative_to(args.home.resolve()):
        parser.error("--out must not be inside the home")
    codes = args.codes.split(",") if args.codes else None
    with tempfile.TemporaryDirectory(prefix="app-export-cache-", ignore_cleanup_errors=True) as scratch:
        cache = args.cache or Path(scratch)
        if cache.resolve().is_relative_to(args.home.resolve()):
            parser.error("--cache must not be inside the home")
        began = time.perf_counter()
        done = export(
            args.home,
            args.out,
            cache=cache,
            version=args.version,
            codes=codes,
            start=args.start,
            end=args.end,
            created_at=args.created_at,
            wq=args.wq,
        )
    done["total_seconds"] = round(time.perf_counter() - began, 1)
    print(json.dumps(done, indent=1, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
