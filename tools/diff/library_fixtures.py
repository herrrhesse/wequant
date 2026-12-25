"""The fixture of what wq-service reads from a data root: its versions (data_status), saved strategies (strategy_list,
_versions, _show, _summary, _validate, _schedule) and stock pools, and of the strategy texts and files checked beside
them (code_fixtures). Data roots Python builds, every version exported to
the App format with the same reason and time, their strategies/ and pools/ copied byte for byte, and Python's answers
in them.

The homes (synthetic data only, tools/demo_home):
- demo: the demo home with strategies saved in several versions, archived, changed by hand, of an older strategy
  format, with an index meta.json disagrees with or lacks, with a formula that now compiles to another tree; and stock
  pools, one the same as its strategy's copy, one changed, one gone.
- csi300: the demo home holding only the CSI 300 members (scope_beyond_data).
- layered: every stock from a later day, the CSI 300 members before (data_status).
- first-list-day, between-lists: history that cannot go further back (data_status's backfill_floor): it starts on the
  day the CSI 300's member lists do, or between the first lists of the CSI 300 and the CSI 500, the later one deciding.
- bare: demo's library without data.
- wide: two saved strategies, one holding the largest integer 64 bits do, one an integer beyond, which the App refuses.
- damaged: demo's data with library files WeQuant never writes (app_only::DIFFERENT_ANSWERS). Python's answers are
  those of its twin, where each such file is what the App reads it as: a damaged meta.json missing, an unreadable
  version file or pool file gone, a meta.json of a newer format's strategy gone; where the App says more (bad_file,
  saved_by_newer, version_unreadable, a list's unreadable), the answer is the twin's with it, built here with
  Python's models.
- kinds: every kind of day, of missing value and of name (read_fixtures).
- leavers: stocks that left the market in every way, some by an override; untraded-1 and untraded-3: and as
  many that never traded (read_fixtures).
- indexed: csi300's data with index members that end before its last day, and without its first version (pool_fixtures).
  Its settings keep one version, which only Python heeds (storage_fixtures).
- settings: settings and no data (storage_fixtures).
- broken-data, no-securities: demo's library on the CSI 300 data, its current version unreadable; Python's answers
  are those of the same library without data (no_store).

Each case: its home, the operation and body, the answer the App must give ({home}: the data root's path), and differs:
the DIFFERENT_ANSWERS or ERROR_CODES code of a case whose answer is not Python's own.
"""

from __future__ import annotations

import datetime as dt
import gc
import json
import os
import shutil
import tempfile
from pathlib import Path

import polars as pl
from pydantic_core import to_json

from tools import demo_home
from tools.app_export import appfmt, runs
from tools.app_export.export import export
from tools.app_export.fixture import STAMP, STAMPED, keep
from tools.diff import (
    code_fixtures,
    library_writes,
    pool_fixtures,
    read_fixtures,
    run_fixtures,
    storage_fixtures,
    trial_fixtures,
)
from tools.diff.service_types import Case, python_answer
from wequant import service
from wequant.canonical import digest, document
from wequant.data.raw import BaoStockRaw
from wequant.data.schema import TABLES
from wequant.data.scope import Layer, Scope, as_meta
from wequant.data.store import Store, version_reason
from wequant.service.base import ErrorDetail, error_body
from wequant.service.details import usage
from wequant.strategy.form import identity
from wequant.strategy.library import Library

MOMENTUM = {"factors": [{"name": "mom20", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]}], "top_n": 10}
SHORT = MOMENTUM | {"top_n": 5}
RISING = {"filters": [{"name": "rising", "expr": {"text": "C > O"}}]}
CODE = '{\n  "filters": [{"name": "上涨", "expr": {"text": "C > O"}}],\n  "max_weight": 0.2\n}\n'
OTHER_TREE = ["LT", "close", "open"]  # what RISING's formula is not: its saved tree, replaced (formula_recompiled)
LISTED = ["600010.SH", "600020.SH", "000011.SZ"]  # demo stocks
UNLISTED = [f"6009{n:02d}.SH" for n in range(25)]  # valid codes the demo data lacks: more than 20 (…)
NEWER = "meta-newer was saved by a newer WeQuant: its meta.json has format 2, this version reads format 1; update "
NEWER += "WeQuant to read it"
NEWER_HINT = "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看"
UNREADABLE_HINT = "这个策略的第 {n} 版读不出来，打不开。可以在「修改历史」里打开其他版本"
ALL_LOST_HINT = "这个策略的版本文件都读不出来，打不开"
BEYOND = 2**63  # the first integer 64 bits do not hold
BEYOND_TEXT = "Input should be less than or equal to 9223372036854775807"
BEYOND_HINT = "这个数太大了，请改小一些"
BELOW_TEXT = "Input should be greater than or equal to -9223372036854775808"
BELOW_HINT = "这个数太小了，请改大一些"
SAVED_BEYOND_HINT = "这个策略里保存的数太大，打不开；请新建一个策略，把这个数填小一些"
RUN_BEYOND_HINT = "这次回测的设置里有一个数太大，桌面版打不开；记录没有坏，可以用 Python 版（wequant）看"
WRITTEN = int(dt.datetime.fromisoformat(STAMP).timestamp())  # version file n's time: n minutes later (saved_at)
# why each home's first version was made, by the Python home and the App's alike (params by name, the order the App
# writes them in); None: written before reasons
REASONS = {
    "demo": {"code": "daily_update", "params": {"days": 3}},
    "csi300": {
        "code": "scope_extend",
        "params": {"days": 783, "first_year": 2023, "last_year": 2025, "name": "沪深300"},
    },
    "layered": None,
}
FIRST_MADE = "2025-12-31T10:00:00+00:00"  # and when
# quoted: its trading days, over two years and a weekend, the last one only in version 2; and its index bars by index
# and day: open, high, low, close (0.001 points), volume, amount, no two of them alike
QUOTED_DAYS = [dt.date(2024, 12, 27), dt.date(2024, 12, 30), dt.date(2024, 12, 31), dt.date(2025, 1, 2)]
QUOTES = {
    "000300.SH": {
        QUOTED_DAYS[0]: (3_981_034, 4_001_207, 3_966_533, 3_981_033, 15_234_567_800, 291_234_567_890.12),
        QUOTED_DAYS[1]: (3_979_991, 3_999_999, 3_950_001, 3_987_477, 14_000_000_001, 0.1),
        QUOTED_DAYS[3]: (3_934_910, 3_935_001, 3_800_777, 3_820_397, 1, 1e16),  # no bar on the 31st
    },
    "000905.SH": {  # its first stored day is the calendar's second
        QUOTED_DAYS[1]: (5_810_123, 5_822_222, 5_701_007, 5_725_713, 13_000_000_000, 170_000_000_000.5),
        QUOTED_DAYS[2]: (5_725_000, 5_730_303, 5_600_009, 5_602_109, 12_500_000_000, 165_432_109_876.54),
    },
    "399001.SZ": {QUOTED_DAYS[0]: (10_659_983, 10_700_000, 10_600_000, 10_659_984, 9, 123_456.789)},
}
ESTIMATED_LAST = dt.date(2027, 2, 4)  # the last day strategy_schedule estimates: 400 after the demo data's, a Thursday
# homes whose history cannot go further back: their first day and the indexes of their scope
BACKFILLED = {
    "first-list-day": (dt.date(2006, 1, 4), ("000300.SH",)),  # the first day of the CSI 300's member lists
    "between-lists": (dt.date(2006, 6, 1), ("000300.SH", "000905.SH")),  # the CSI 500's start on 2007-01-15
}
# Closed days made up: those after demo's last day end its week, those after between-lists' its month, and quoted's leave
# its calendar without a day to come.
NEW_YEAR = (dt.date(2026, 1, 1), dt.date(2026, 1, 2))
QUOTED_CLOSED = (dt.date(2025, 1, 1), dt.date(2025, 1, 3))
LONG_BREAK = tuple(dt.date(2006, 6, day) for day in range(3, 31))


def write(out: Path) -> None:
    """Write the fixture into out: homes/<name>/ (App data roots), records/ (what is in their runs, run_fixtures),
    cases.json, writes.json, run-changes.json, pastes.json, listing.json and words.json."""
    with tempfile.TemporaryDirectory(prefix="wq-library-fixture-", ignore_cleanup_errors=True) as scratch:
        scratch = Path(scratch)
        cases = []
        demo = _home(scratch / "demo", "all")
        _demo_library(demo)
        _raw_calendar(demo, dt.date(2026, 1, 9), NEW_YEAR)
        asked = _demo_requests() + _library_requests(demo) + _status_requests() + _schedule_requests()
        asked += _asked(read_fixtures.of_any(LISTED) + trial_fixtures.of_any(LISTED))
        cases += _cases("demo", demo, asked)
        cases += _mended("demo", demo, trial_fixtures.failing_of_any(LISTED))
        app = _app(demo, scratch / "demo-app")
        _install(app, demo, out / "homes" / "demo")

        csi300 = _home(scratch / "csi300", "csi300")
        asked = _scope_requests() + _library_requests(csi300) + _status_requests()  # strategies beyond its data
        asked += _asked(read_fixtures.of_any(LISTED) + trial_fixtures.of_any(LISTED))
        cases += _cases("csi300", csi300, asked + _schedule_requests() + _schedule_refusals())
        cases += _mended("csi300", csi300, trial_fixtures.failing_of_any(LISTED))
        cases += _beyond_the_days(csi300)
        cases += _cases("csi300", csi300, [_ask("pools_from_index", {"index": "000300.SH", "data_version": 99})])
        listing = pool_fixtures.listing(csi300, scratch)
        cases += _cases("csi300", csi300, code_fixtures.with_data())
        cases += [_row(*found, "csi300") for found in code_fixtures.differing(csi300)]
        csi300_app = _app(csi300, scratch / "csi300-app")
        _install(csi300_app, csi300, out / "homes" / "csi300")

        indexed = pool_fixtures.indexed(csi300, scratch / "indexed")
        indexed_app = _app(indexed, scratch / "indexed-app")
        Store(indexed).cleanup(keep=2, dry_run=False)  # version 1 goes, as in the App
        storage_fixtures.keep_one(indexed)
        names = [pool_fixtures.SAME, pool_fixtures.CHANGED, pool_fixtures.REORDERED]
        asked = _asked(storage_fixtures.asked()) + _pool_requests(indexed, names) + _status_requests()
        asked += _asked([("expr_indicators", {}), ("expr_indicators", {"data_version": 1})])
        cases += _cases("indexed", indexed, asked)
        _install(indexed_app, indexed, out / "homes" / "indexed")
        storage_fixtures.keep_one(out / "homes" / "indexed")

        settings = storage_fixtures.settings(scratch / "settings")
        cases += _cases("settings", settings, _asked(storage_fixtures.asked()))
        shutil.copytree(settings, out / "homes" / "settings")

        stopped = _stopped_build(scratch / "stopped-build")
        asked = _asked([("data_build_estimate", {"years": years}) for years in (1, 3)])
        cases += _cases("stopped-build", stopped, asked)
        shutil.copytree(stopped, out / "homes" / "stopped-build")

        kinds = read_fixtures.kinds(scratch / "kinds")
        _raw_calendar(kinds, dt.date(2024, 1, 5))  # not fetched again since: it ends before the data does
        asked = _asked(read_fixtures.of_kinds() + trial_fixtures.of_kinds())
        found = _cases("kinds", kinds, asked + _short_schedules())
        read_fixtures.covers(kinds, next(row["answer"] for row in found if '"delisting"' in row["body"]))
        cases += found + _mended("kinds", kinds, trial_fixtures.failing_of_kinds())
        _install(_app(kinds, scratch / "kinds-app"), kinds, out / "homes" / "kinds")

        leavers = read_fixtures.leavers(scratch / "leavers")
        cases += _cases("leavers", leavers, _asked(read_fixtures.of_leavers() + trial_fixtures.of_leavers()))
        cases += _mended("leavers", leavers, trial_fixtures.failing_of_leavers())
        _install(_app(leavers, scratch / "leavers-app"), leavers, out / "homes" / "leavers")

        for n in (1, 3):
            name = f"untraded-{n}"
            untraded = read_fixtures.leavers(scratch / name, untraded=n)
            asked = _asked([("data_delistings", {}), ("data_delistings", {"data_version": 1})])
            with read_fixtures.null_last_close():
                cases += _cases(name, untraded, asked, differs="data_root_incomplete")
            _install(_app(untraded, scratch / f"{name}-app"), untraded, out / "homes" / name)

        layered = _home(scratch / "layered", "layered")
        cases += _cases("layered", layered, _status_requests())
        _install(_app(layered, scratch / "layered-app"), layered, out / "homes" / "layered")

        for name, (first, indexes) in BACKFILLED.items():
            home = _backfilled(scratch / name, first, indexes)
            asked = [("data_status", {})]
            if name == "between-lists":
                _raw_calendar(home, dt.date(2006, 7, 7), LONG_BREAK)
                asked += trial_fixtures.of_periods(LISTED[0], [1])
            cases += _cases(name, home, _asked(asked))
            _install(_app(home, scratch / f"{name}-app"), home, out / "homes" / name)

        quoted = _quoted(scratch / "quoted")
        _raw_calendar(quoted, dt.date(2025, 1, 5), QUOTED_CLOSED)
        asked = _calendar_requests() + _index_requests() + _short_schedules() + _status_requests()
        asked += _asked([("expr_indicators", {}), *trial_fixtures.of_periods(LISTED[0], [1, 2])])
        cases += _cases("quoted", quoted, asked)
        _install(_app(quoted, scratch / "quoted-app"), quoted, out / "homes" / "quoted")

        wide = scratch / "wide"
        for id, top_n in (("fits-64-bits", BEYOND - 1), ("beyond-64-bits", BEYOND)):
            _save(wide, id, SHORT | {"top_n": top_n})
        _stamp(wide)
        cases += _wide_cases(demo, wide)
        shutil.copytree(wide / "strategies", out / "homes" / "wide" / "strategies")

        twin = scratch / "twin"
        shutil.copytree(demo, twin, ignore=shutil.ignore_patterns("strategies", "pools"))
        _twin_library(twin)
        _install(app, twin, out / "homes" / "damaged")
        _damage(out / "homes" / "damaged")
        cases += _damaged_cases(twin, _python_home(demo, out / "homes" / "damaged", scratch / "damaged"))

        bare = scratch / "bare"  # demo's library without data; on the CSI 300 data, every stock would be beyond it
        for part in ("strategies", "pools"):
            shutil.copytree(demo / part, bare / part)
            shutil.copytree(demo / part, out / "homes" / "bare" / part)
        asked = [
            Case(name, b"{}") for name in ("strategy_list", "jobs_list", "runs_list", "data_calendar", "data_update")
        ]
        asked += [_ask("data_index_bars", {"codes": ["000300.SH"]}), *_status_requests(), _schedule({})]
        asked += [_ask(f"pools_{name}", {"id": pool_fixtures.SAME}) for name in ("show", "export")]
        asked += _asked(read_fixtures.of_any(LISTED) + trial_fixtures.of_any(LISTED))
        cases += _cases("bare", bare, asked + code_fixtures.without_data())
        for name, broken in (("broken-data", _break_version), ("no-securities", _drop_securities)):
            cases += _cases(name, bare, _data_requests(), differs="no_store")
            _install(csi300_app, demo, out / "homes" / name)
            reason = code_fixtures.UNREADABLE[name].format(broken(out / "homes" / name))
            cases += [_row(*found, name) for found in code_fixtures.unreadable(bare, reason)]

        with_runs = {"demo": demo, "csi300": csi300, "leavers": leavers}
        run_fixtures.save(with_runs, _context)
        run_fixtures.write(out / "records", with_runs)
        for name, home in with_runs.items():
            with appfmt.writing(out / "homes" / name):
                runs.put(home, out / "homes" / name)
            cases += _run_cases(name, home)
        run_fixtures.limit({name: out / "homes" / name for name in with_runs})
        shutil.copytree(demo, scratch / "changed")
        changes = _run_changes("demo", scratch / "changed")
        gc.collect()
    (out / "run-changes.json").write_text(json.dumps(changes, indent=1, ensure_ascii=False), "utf-8", newline="\n")
    writes = json.dumps(library_writes.rows(), indent=1, ensure_ascii=False)
    (out / "writes.json").write_text(writes + "\n", "utf-8", newline="\n")
    (out / "pastes.json").write_text(pool_fixtures.written() + "\n", "utf-8", newline="\n")
    (out / "listing.json").write_text(json.dumps(listing, ensure_ascii=False) + "\n", "utf-8", newline="\n")
    words = json.dumps(code_fixtures.word_characters())
    (out / "words.json").write_text(words + "\n", "utf-8", newline="\n")
    text = json.dumps(cases, indent=1, ensure_ascii=False) + "\n"
    (out / "cases.json").write_text(text, "utf-8", newline="\n")


def _home(path: Path, scope: str) -> Path:
    """A demo home of that scope, its first version made earlier and for path's reason."""
    demo_home.build(path, scope=scope)
    kept = path / "manifests" / "manifest.v1.json"
    first = json.loads(kept.read_text("utf-8")) | {"created_at": FIRST_MADE, "reason": REASONS[path.name]}
    kept.write_text(json.dumps(first), "utf-8")
    return path


def _backfilled(path: Path, first: dt.date, indexes: tuple[str, ...]) -> Path:
    """A data root of one stock over two trading days from first, its scope the members of indexes."""
    _commit_one_stock(path, [first, first + dt.timedelta(1)], indexes)
    return path


def _quoted(path: Path) -> Path:
    """A data root of one stock with QUOTES: version 1 without the last day, version 2 with it."""
    for days in (QUOTED_DAYS[:-1], QUOTED_DAYS):
        fields = ("open", "high", "low", "close", "volume", "amount")
        bars = [
            {"code": code, "date": day, **dict(zip(fields, bar)), "source": "demo"}
            for code, by_day in QUOTES.items()
            for day, bar in by_day.items()
            if day in days
        ]
        _commit_one_stock(path, days, ("000300.SH",), bars)
    return path


def _commit_one_stock(path: Path, days: list[dt.date], indexes: tuple[str, ...], index_bars: list[dict] = ()) -> None:
    """A version of one stock on days, its scope the members of indexes, with index_bars."""
    code, prices = LISTED[0], dict.fromkeys(("open", "high", "low", "close", "preclose"), 10_000)
    bar = {"code": code, **prices, "volume": 100, "amount": 1000.0, "preclose_derived": False, "source": "demo"}
    listed = {"code": code, "exchange": "SH", "board": "main", "first_date": days[0], "last_date": days[-1]}
    rows = {
        "calendar": [{"date": day} for day in days],
        "securities": [listed | {"list_date": days[0], "source": "demo"}],
        "bars": [bar | {"date": day} for day in days],
        "daily_status": [{"code": code, "date": d, "tradestatus": 1, "is_st": False, "source": "demo"} for d in days],
        "adj_factor": [{"code": code, "ex_date": days[0], "factor": 1.0}],
        "index_bars": list(index_bars),
    }
    frames = {name: pl.DataFrame(rows.get(name, []), schema=table.schema) for name, table in TABLES.items()}
    scope = as_meta([Layer(Scope(indexes=indexes), days[0])])
    meta = {"source": "demo", "last_trade_date": days[-1].isoformat()} | scope
    Store(path, clock=lambda: STAMP).commit(meta, replace=frames, reason="demo")


def _python_home(data: Path, library: Path, into: Path) -> Path:
    """A Python data root at into: data's, with library's strategies/ and pools/."""
    shutil.copytree(data, into, ignore=shutil.ignore_patterns("strategies", "pools"))
    for part in ("strategies", "pools"):
        shutil.copytree(library / part, into / part)
    return into


def _app(home: Path, app: Path) -> Path:
    """Every version of home exported to the App format, under the same number and with the same reason and time."""
    store = Store(home)
    for version in store.versions():
        made = store.manifest(version)
        cache = app.with_name(app.name + "-cache")
        export(home, app, cache=cache, version=version, created_at=made["created_at"], code_version_as=STAMPED)
        path = app / "versions" / f"{version}.json"
        path.write_bytes(document(json.loads(path.read_text("utf-8")) | {"reason": version_reason(made)}))
    return app


def _raw_calendar(home: Path, until: dt.date, closed: tuple[dt.date, ...] = ()) -> None:
    """The raw layer's published calendar, three years up to until: every weekday is a trading day but those closed."""
    days = pl.date_range(until - dt.timedelta(1100), until, eager=True)
    trading = (days.dt.weekday() <= 5) & ~days.is_in(closed)
    frame = pl.DataFrame({"calendar_date": days.cast(pl.String), "is_trading_day": trading, "_fetched_at": STAMP})
    path = BaoStockRaw.at(home).trade_dates
    path.parent.mkdir(parents=True, exist_ok=True)
    frame.with_columns(pl.col("is_trading_day").cast(pl.Int8).cast(pl.String)).write_parquet(path)


def _stopped_build(home: Path) -> Path:
    """A data root without a version whose raw layer holds two stocks' histories, one of them of two windows: Python
    counts the files."""
    for code, first in (("600000.SH", 2023), ("600000.SH", 2025), ("000001.SZ", 2023)):
        path = BaoStockRaw.at(home).history(code, dt.date(first, 12, 14), dt.date(2026, 12, 11))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
    return home


def _stamp(home: Path) -> None:
    """Fixed times for the strategies' version files: the library takes a file's time where meta.json gives none."""
    for path in (home / "strategies").glob("*/*.json"):
        if path.stem.isdigit() and len(path.stem) < 3:
            os.utime(path, (WRITTEN + 60 * int(path.stem),) * 2)


def _install(app: Path, library: Path, into: Path) -> None:
    """An App data root at into: app's data, and library's strategies/, pools/ and overrides/ as they are."""
    keep(app, into)
    for part in ("strategies", "pools", "overrides"):
        if (library / part).is_dir():
            shutil.copytree(library / part, into / part)


def _context(home: Path) -> service.Context:
    return service.Context(home, home / "cache", clock=lambda: STAMP)


def _save(home: Path, id: str, form: dict | str, name: str | None = None, note: str | None = None) -> None:
    """Save a form, or a strategy's code given as text."""
    content = {"code": form} if isinstance(form, str) else {"strategy": form}
    service.strategy_save(service.SaveRequest(**content, id=id, name=name, note=note), _context(home))


def _stocks(codes: list[str], pool_id: str | None = None) -> dict:
    return {"pool": {"stocks": {"codes": codes} | ({"pool_id": pool_id, "pool_name": "旧名"} if pool_id else {})}}


def _demo_library(home: Path) -> None:
    """demo's strategies beside the demo home's own (demo-momentum: MOMENTUM, demo-csi300), and its stock pools."""
    _save(home, "demo-momentum", SHORT, name="动量", note="只留 5 只")  # version 2
    _save(home, "demo-momentum", MOMENTUM)  # version 3: version 1's content
    _save(home, "copy-of-momentum", MOMENTUM)
    _save(home, "old-momentum", MOMENTUM)
    service.strategy_archive(service.ArchiveRequest(id="old-momentum"), _context(home))
    strategies = home / "strategies"
    _save(home, "changed-by-hand", SHORT)
    path = strategies / "changed-by-hand" / "1.json"
    path.write_text(path.read_text("utf-8").replace('"top_n":5', '"top_n":6'), "utf-8")
    _save(home, "old-format", SHORT | {"top_n": 7})
    _edit_meta(home / "strategies" / "old-format", lambda meta: meta["versions"][0] | {"strategy_version": 1})
    _save(home, "rebuilt-index", SHORT | {"top_n": 8})
    _save(home, "rebuilt-index-source", SHORT | {"top_n": 9})
    shutil.copy2(strategies / "rebuilt-index-source" / "1.json", strategies / "rebuilt-index" / "2.json")
    _save(home, "no-index", SHORT | {"top_n": 11})
    (strategies / "no-index" / "meta.json").unlink()
    _save(home, "file-gone", SHORT | {"top_n": 16})
    _save(home, "file-gone", SHORT | {"top_n": 17})
    (strategies / "file-gone" / "2.json").unlink()  # meta.json lists it
    for name in ("0.json", "01.json", "02.json"):  # no version file's name: the library reads past them
        shutil.copy2(strategies / "file-gone" / "1.json", strategies / "file-gone" / name)
    _save(home, "recompiled", RISING)
    _recompiled(strategies / "recompiled")
    pool_fixtures.pool(home, pool_fixtures.SAME, "同一份", LISTED)
    pool_fixtures.pool(home, pool_fixtures.CHANGED, "改过的", [LISTED[2], "600030.SH", LISTED[0]])
    _save(home, "from-pool", _stocks(LISTED, pool_fixtures.CHANGED))
    pool_fixtures.pool(
        home, pool_fixtures.REORDERED, "换过顺序的", LISTED[::-1]
    )  # the copy's codes in another order: no drift
    pool_fixtures.pool(home, pool_fixtures.REPEATED, "重复的", LISTED)
    repeated = (
        home / "pools" / f"{pool_fixtures.REPEATED}.json"
    )  # a code twice, as no pool book writes it: compared as a set
    repeated.write_bytes(repeated.read_bytes().replace(b'"000011.SZ"', b'"000011.SZ","600010.SH"'))
    _save(home, "from-code", CODE)
    _save(home, "from-code", CODE.replace("\n", " "))  # version 2: the same content written otherwise
    _stamp(home)


def _edit_meta(folder: Path, version: callable) -> None:
    """folder's meta.json with its first version replaced by version(meta), written as the library writes it."""
    meta = json.loads((folder / "meta.json").read_text("utf-8"))
    meta["versions"][0] = version(meta)
    (folder / "meta.json").write_bytes(document(meta))


def _recompiled(folder: Path) -> None:
    """The version file's formula given another tree than its text compiles to, and the index its new hash."""
    form = json.loads((folder / "1.json").read_text("utf-8"))
    form["filters"][0]["expr"]["tree"] = OTHER_TREE
    (folder / "1.json").write_text(json.dumps(form, sort_keys=True, separators=(",", ":")) + "\n", "utf-8")
    _edit_meta(folder, lambda meta: meta["versions"][0] | {"strategy_hash": digest(identity(form))})


def _ask(operation: str, body: dict) -> Case:
    return Case(operation, json.dumps(body, ensure_ascii=False).encode())


def _pool_requests(home: Path, ids: list[str]) -> list[Case]:
    codes = Store(home).read_table("securities", columns=["code"])["code"].sort().to_list()
    return _asked(pool_fixtures.reads(codes, ids))


def _asked(requests: list[tuple[str, dict]]) -> list[Case]:
    return [_ask(operation, body) for operation, body in requests]


def _status_requests() -> list[Case]:
    return [_ask("data_status", body) for body in ({}, {"data_version": 1}, {"data_version": 2}, {"data_version": 9})]


def _ranges() -> list[dict]:
    """Ranges over QUOTED_DAYS: open, on a trading day, on a day that is none, one day, and with no day in them."""
    return [
        {},
        {"start": "2024-12-30"},
        {"end": "2024-12-31"},
        {"start": "2024-12-28", "end": "2025-01-01"},
        {"start": "2024-12-31", "end": "2024-12-31"},
        {"start": "2024-12-28", "end": "2024-12-29"},
        {"start": "2025-01-02", "end": "2024-12-27"},
        {"start": "2025-01-03"},
        {"end": "2024-12-26"},
        {"data_version": 1},
        {"data_version": 1, "start": "2024-12-31"},
        {"data_version": 9},
    ]


def _calendar_requests() -> list[Case]:
    return [_ask("data_calendar", body) for body in _ranges()]


def _index_requests() -> list[Case]:
    codes = [["399001.SZ", "000905.SH", "000300.SH"], ["000300.SH"], ["000016.SH", "000905.SH", "600010.SH"]]
    return [_ask("data_index_bars", {"codes": asked} | body) for asked in codes for body in _ranges()]


def _schedule(form: dict, **request) -> Case:
    return _ask("strategy_schedule", {"strategy": form} | request)


def _schedule_requests() -> list[Case]:
    """Every period and some intervals, from each kind of anchor: none, before the data, in it, its last day, a weekend
    after it, and the last day estimated."""
    forms = [{"period": period, "every": n} for period in ("day", "week", "month") for n in (1, 2, 7)]
    anchors = ["2020-01-01", "2024-02-10", "2025-12-31", "2026-01-03", ESTIMATED_LAST.isoformat()]
    found = [_schedule(form | anchor) for form in forms for anchor in ({}, *({"anchor": day} for day in anchors))]
    found += [_schedule({"period": "month", "every": n}) for n in (100, BEYOND - 1)]  # no day known is one
    found += [_schedule({"period": "week"}, count=n) for n in (1, 20)]
    found += [_schedule({}, data_version=n) for n in (1, 2)]
    return [*found, _ask("strategy_schedule", {"saved": {"id": "demo-momentum"}, "count": 5})]


def _schedule_refusals() -> list[Case]:
    """A strategy is judged before the data is opened."""
    bodies = [{}, {"saved": {"id": "nobody"}}, {"saved": {"id": "nobody"}, "data_version": 9}]
    found = [_ask("strategy_schedule", body) for body in bodies]
    found += [_schedule({}, count=n) for n in (0, 21)]
    return [*found, _schedule({}, data_version=9), _schedule({"top_n": 5}), _schedule({"every": 0})]


def _short_schedules() -> list[Case]:
    """Over QUOTED_DAYS and their version without the last: a week and a year end between them."""
    forms = [{"period": period, "every": n} for period in ("day", "week", "month") for n in (1, 3)]
    return [_schedule(form, data_version=n) for form in forms for n in (1, 2)]


def _beyond_the_days(csi300: Path) -> list[dict]:
    """Anchors after the last day estimated: Python fails (INTERNAL), the App answers as on that day, but no day."""
    found = []
    for days in (1, 2, 3000):
        case = _schedule({"period": "week", "anchor": (ESTIMATED_LAST + dt.timedelta(days)).isoformat()})
        answer = _python(_schedule({"period": "week", "anchor": ESTIMATED_LAST.isoformat()}), csi300)
        found.append(_row(case, _with(answer, lambda value: value.update(days=[])), "INTERNAL", "csi300"))
    return found


def _library_requests(home: Path) -> list[Case]:
    """The lists, and every version of every strategy of home that is read by its number."""
    found = [_ask("strategy_list", {}), _ask("strategy_list", {"archived": True})]
    ids = [(entry.id, [v.n for v in entry.versions]) for entry in Library(home / "strategies").entries()]
    for id, numbers in [*ids, ("nobody", []), ("Bad_Id", [])]:
        found += [_ask("strategy_versions", {"id": id}), _ask("strategy_show", {"id": id})]
        found += [_ask("strategy_show", {"id": id, "n": n}) for n in [*numbers, 99]]
    return found


def _demo_requests() -> list[Case]:
    inline = [
        MOMENTUM,
        SHORT,
        RISING,
        SHORT | {"top_n": 99},  # saved nowhere
        {"pool": {"index": "000906.SH"}},  # legacy_index
        _stocks(LISTED, pool_fixtures.SAME),
        _stocks(LISTED, pool_fixtures.CHANGED),
        _stocks(LISTED, pool_fixtures.GONE),
        _stocks(LISTED, pool_fixtures.REORDERED),
        _stocks(LISTED, pool_fixtures.REPEATED),
        _stocks([*LISTED, LISTED[0]], pool_fixtures.SAME),  # a code twice in the copy: refused before any drift
        _stocks([*LISTED, *UNLISTED]),  # stocks_not_in_data, 25 named 20 and …
        _stocks([*UNLISTED[:3], LISTED[0]]),  # three named
    ]
    saved = [
        {"id": "demo-momentum"},
        {"id": "demo-momentum", "n": 2},
        {"id": "demo-momentum", "n": 1},
        {"id": "demo-momentum", "n": 4},
        {"id": "nobody"},
        {"id": "Bad_Id"},
        {"id": "-dash"},
        {"id": "x" * 41},
        {"id": "old-momentum"},
        {"id": "demo-csi300"},
        {"id": "changed-by-hand"},
        {"id": "old-format"},
        {"id": "rebuilt-index"},
        {"id": "rebuilt-index", "n": 1},
        {"id": "no-index"},
        {"id": "file-gone"},
        {"id": "file-gone", "n": 2},
        {"id": "recompiled"},
        {"id": "from-pool"},
    ]
    bodies = [{"strategy": s} for s in inline] + [{"saved": s} for s in saved]
    return [_ask(operation, body) for operation in ("strategy_validate", "strategy_summary") for body in bodies]


def _scope_requests() -> list[Case]:
    inline = [
        {},  # every stock: beyond the CSI 300 data
        {"pool": {"index": "000300.SH"}},
        {"pool": {"index": "000905.SH"}},
        {"pool": {"index": "000852.SH"}},  # legacy and beyond
        _stocks(LISTED),
    ]
    return [_ask("strategy_validate", {"strategy": s}) for s in inline] + [
        _ask("strategy_validate", {"saved": {"id": "demo-csi300"}})
    ]


def _data_requests() -> list[Case]:
    inline = [{}, {"pool": {"index": "000906.SH"}}, _stocks([*LISTED, *UNLISTED], pool_fixtures.CHANGED)]
    return [_ask("strategy_validate", {"strategy": s}) for s in inline] + [
        _ask("strategy_validate", {"saved": {"id": "from-pool"}})
    ]


def _python(case: Case, root: Path) -> str:
    """Python's answer in root, the data root's path written {home}."""
    return python_answer(case, root).replace(json.dumps(str(root))[1:-1], "{home}")


def _cases(home: str, root: Path, requests: list[Case], differs: str | None = None) -> list[dict]:
    """Python's answer to each request in the data root root, as the App must give it in home."""
    found = []
    for case in requests:
        answer = _python(case, root)
        found.append(_row(case, answer, differs, home))
    return found


def _mended(home: str, root: Path, requests: list[tuple[str, dict]]) -> list[dict]:
    """The answers of Python with its formula_trial mended, where Python itself fails: once it no longer does, the
    request belongs with those answered as they are."""
    asked = _asked(requests)
    for case in asked:
        assert json.loads(_python(case, root)).get("name") == "INTERNAL", f"Python answers {case.body} in {home} now"
    with trial_fixtures.mended():
        return _cases(home, root, asked, differs="no_data")


def _run_cases(home: str, root: Path) -> list[dict]:
    """Python's answers about its runs, or as the App must give them once the runs are converted."""
    return [_run_case(case, home, root) for case in _asked(run_fixtures.asked(root))]


def _run_case(case: Case, home: str, root: Path) -> dict:
    python = _python(case, root)
    if json.loads(python).get("name") == "INTERNAL":
        with run_fixtures.mended():
            return _row(case, _python(case, root), "INTERNAL", home)
    if run_fixtures.beyond_64_bits(case.operation, json.loads(python)):
        refusal = _refusal("out_of_range", BEYOND_TEXT, ["strategy", "top_n"], RUN_BEYOND_HINT, complete=False)
        return _row(case, refusal, "out_of_range", home)
    answer = _with(python, lambda value: run_fixtures.of_the_app(case.operation, value, root))
    return _row(case, answer, "version_not_kept" if answer != python else None, home)


def _run_changes(home: str, root: Path) -> dict:
    """What changes the runs of the data root root, a copy of home: each request with Python's answer, or as the App
    must give it, and its settings after them all."""
    steps = []
    for operation, body in run_fixtures.changes(root):
        at_root = {key: value.replace("{home}", str(root)) if key == "path" else value for key, value in body.items()}
        step = _run_case(_ask(operation, at_root), home, root)
        steps.append(step | {"body": _ask(operation, body).body.decode()})
    return {"steps": steps, "settings": (root / "settings.json").read_text("utf-8")}


# The damaged home: each strategy id or pool id, what the App finds, and what its twin holds instead.
TWIN_SAME = SHORT | {"top_n": 12}  # meta-not-json, meta-no-versions and meta-newer hold it


def _twin_library(twin: Path) -> None:
    """The twin's library: each file the damaged home damages as the App reads it."""
    for id in ("meta-not-json", "meta-no-versions", "meta-n-float", "meta-newer"):
        _save(twin, id, TWIN_SAME)
    for id in ("meta-not-json", "meta-no-versions", "meta-n-float"):
        (twin / "strategies" / id / "meta.json").unlink()
    shutil.rmtree(twin / "strategies" / "meta-newer")
    for id in ("version-not-json", "version-not-utf8"):
        _save(twin, id, SHORT | {"top_n": 13})
        _save(twin, id, SHORT | {"top_n": 14})
    for id in ("version-lost", "versions-lost"):
        _save(twin, id, SHORT | {"top_n": 15})
    _save(twin, "only-version", SHORT | {"top_n": 19}, name="只有一版")
    for top_n in (20, 21):
        _save(twin, "both-versions", SHORT | {"top_n": top_n})
    service.strategy_archive(service.ArchiveRequest(id="both-versions"), _context(twin))
    for top_n in (22, 23):
        _save(twin, "first-version", SHORT | {"top_n": top_n})
    _save(twin, "only-code", CODE.replace("0.2", "0.3"))
    _save(twin, "code-not-utf8", CODE)
    _save(twin, "code-not-utf8", CODE + "\n")
    pool_fixtures.pool(twin, pool_fixtures.SAME, "同一份", LISTED)
    pool_fixtures.pool(twin, pool_fixtures.MOVED, "搬过的", LISTED[:2])  # there, its file says another id
    _stamp(twin)


def _damage(home: Path) -> None:
    """The damaged home's library: the twin's, with the files WeQuant never writes."""
    strategies = home / "strategies"
    (strategies / "meta-not-json" / "meta.json").write_bytes(b'{"format": 1, "versions": [')
    (strategies / "meta-no-versions" / "meta.json").write_bytes(document({"format": 1, "id": "meta-no-versions"}))
    form = json.loads((strategies / "meta-n-float" / "1.json").read_text("utf-8"))
    version = {
        "n": 1.0,
        "note": None,
        "saved_at": STAMP,
        "strategy_hash": digest(identity(form)),
        "strategy_version": 2,
    }
    meta = {"archived": False, "created_at": STAMP, "format": 1, "id": "meta-n-float", "name": "meta-n-float"}
    (strategies / "meta-n-float" / "meta.json").write_bytes(document(meta | {"versions": [version]}))  # Python reads it
    newer = strategies / "meta-newer"
    newer.mkdir()
    (newer / "1.json").write_bytes((strategies / "meta-not-json" / "1.json").read_bytes())
    meta = {"format": 2, "id": "meta-newer", "name": "新版策略", "archived": True, "versions": "elsewhere"}
    (newer / "meta.json").write_bytes(document(meta))
    (strategies / "version-not-json" / "2.json").write_bytes(b"not json\n")
    (strategies / "version-not-utf8" / "2.json").write_bytes(b'{"top_n": "\xff"}\n')
    (strategies / "version-lost" / "2.json").write_bytes(b'{"top_n": 5')
    (strategies / "only-version" / "1.json").write_bytes(b"")
    for n in (1, 2, 10):  # meta.json does not list 10
        (strategies / "both-versions" / f"{n}.json").write_bytes(b"")
    (strategies / "first-version" / "1.json").write_bytes(b"")
    for id, n in (("code-not-utf8", 2), ("only-code", 1)):  # their forms read
        (strategies / id / f"{n}.code.json").write_bytes(b'{"top_n": "\xff"}\n')
    lost = strategies / "versions-lost"
    (lost / "2.json").write_bytes(b'{"top_n": NaN}\n')
    (lost / "3.json").write_bytes(b'{"top_n": 3, "note": "\\ud800"}\n')
    (lost / "10.json").write_bytes(b"")
    (lost / "99999999999999999999.json").write_bytes((lost / "1.json").read_bytes())
    all_lost = strategies / "all-lost"  # meta.json damaged and every version file too
    all_lost.mkdir()
    (all_lost / "meta.json").write_bytes(b'{"format": 1, "versions": [')
    (all_lost / "1.json").write_bytes(b"not json\n")
    (all_lost / "2.json").write_bytes(b'{"top_n": NaN}\n')
    (all_lost / "10.json").write_bytes(b"")
    (strategies / "all-lost-no-meta").mkdir()  # no meta.json, its one version file unreadable
    (strategies / "all-lost-no-meta" / "1.json").write_bytes(b"\xff\n")
    (strategies / "meta-only").mkdir()
    (strategies / "meta-only" / "meta.json").write_bytes(document({"format": 2, "id": "meta-only"}))
    pool_fixtures.damage(home / "pools", LISTED)
    _stamp(home)


# Of the damaged home: strategies the App cannot open, with the versions it names; versions it cannot open.
ALL_LOST = {
    "all-lost": ["1", "2", "10"],
    "all-lost-no-meta": ["1"],
    "both-versions": ["1", "2", "10"],
    "only-code": ["1"],
    "only-version": ["1"],
}
UNREADABLE = {
    "version-not-json": [2],
    "version-not-utf8": [2],
    "version-lost": [2],
    "versions-lost": [2, 3, 10],
    "code-not-utf8": [2],
    "only-version": [1],
    "both-versions": [1, 2, 10],
    "first-version": [1],
    "only-code": [1],
}


def _damaged_cases(twin: Path, python: Path) -> list[dict]:
    """What the App must answer in the damaged home: its twin's answers, or those with what only the App says. python
    is a Python data root with the damaged library: a case whose answer is Python's own there is not marked."""
    found = _validated(twin) + _listed(twin) + _shown(twin) + _damaged_pools(twin)
    found += _cases("damaged", twin, [_ask("runs_list", {"offset": 3, "limit": 2})], differs="meta_rebuilt")
    for row in found:
        if row["answer"] == _python(Case(row["operation"], row["body"].encode()), python):
            del row["differs"]
    return found


def _damaged_pools(twin: Path) -> list[dict]:
    """The pools that read as the twin's, whatever id their files say; the others refused, and named by the list."""
    listed = _ask("pools_list", {})
    named = _with(_python(listed, twin), lambda value: value.update(unreadable=pool_fixtures.unreadable()))
    found = [_row(listed, named, "bad_file")]
    for operation in ("pools_show", "pools_export"):
        asked = [_ask(operation, {"id": id}) for id in (pool_fixtures.SAME, pool_fixtures.MOVED, pool_fixtures.FOLDER)]
        found += _cases("damaged", twin, asked, differs="unknown_pool")
        found += [_row(_ask(operation, {"id": id}), pool_fixtures.unknown(id), "unknown_pool") for id in ("p-1",)]
        for id in pool_fixtures.BROKEN:
            found.append(_row(_ask(operation, {"id": id}), pool_fixtures.refusal(id), pool_fixtures.BROKEN[id][0]))
    return found


def _wide_cases(demo: Path, wide: Path) -> list[dict]:
    """Integers at the edge of 64 bits: Python's answers up to 2**63 - 1, the App's refusal where the first one beyond
    is, in a request to demo or in a strategy Python saved in wide."""

    def asked(n: int) -> list[tuple[Case, list[str]]]:
        return [
            (_ask("strategy_validate", {"strategy": SHORT | {"top_n": n}}), ["strategy", "top_n"]),
            (_ask("strategy_summary", {"strategy": SHORT | {"top_n": n}}), ["strategy", "top_n"]),
            (_ask("strategy_validate", {"strategy": {"top_n": n}}), ["strategy", "top_n"]),  # and no factor
            (_ask("strategy_validate", {"saved": {"id": "demo-momentum", "n": n}}), ["saved", "n"]),
            (_ask("strategy_show", {"id": "demo-momentum", "n": n}), ["n"]),
            (_ask("data_status", {"data_version": n}), ["data_version"]),
            (_ask("data_resolve_list", {"offset": n}), ["offset"]),
        ]

    def saved(id: str) -> list[tuple[Case, list[str]]]:
        by_id = {"saved": {"id": id}}
        found = [
            (_ask(operation, by_id), ["saved", "top_n"]) for operation in ("strategy_validate", "strategy_summary")
        ]
        return [*found, (_ask("strategy_show", {"id": id}), ["top_n"])]

    # listed as any other: its file reads, so it is not among the unreadable ones
    listed = [_ask("strategy_list", {}), _ask("strategy_versions", {"id": "beyond-64-bits"})]
    bounded = [
        _ask("data_resolve_list", {"limit": BEYOND}),
        _ask("strategy_show", {"id": "demo-momentum", "n": -BEYOND - 1}),
    ]
    found = _cases("demo", demo, [case for case, _ in asked(BEYOND - 1)] + bounded)  # Python's own bounds come first
    found += _cases("wide", wide, [case for case, _ in saved("fits-64-bits")] + listed)
    beyond = (("demo", asked(BEYOND), BEYOND_HINT), ("wide", saved("beyond-64-bits"), SAVED_BEYOND_HINT))
    for home, cases, hint in beyond:
        for case, loc in cases:
            answer = _refusal("out_of_range", BEYOND_TEXT, loc, hint, complete=False)
            found.append(_row(case, answer, "out_of_range", home))
    # explain's data_version has no lower bound of its own
    explain = {"saved": {"id": "demo-momentum"}, "code": "600030.SH", "date": "2024-06-03", "data_version": -BEYOND - 1}
    below = _refusal("out_of_range", BELOW_TEXT, ["data_version"], BELOW_HINT, complete=False)
    return [*found, _row(_ask("explain", explain), below, "out_of_range", "demo")]


def _row(case: Case, answer: str, differs: str | None, home: str = "damaged") -> dict:
    row = {"home": home, "operation": case.operation, "body": case.body.decode("utf-8"), "answer": answer}
    return row | ({"differs": differs} if differs else {})


def _with(answer: str, change: callable) -> str:
    """A JSON answer changed by change, in the bytes the service writes."""
    value = json.loads(answer)
    change(value)
    return to_json(value).decode()


def _refusal(code: str, message: str, loc: list[str], hint: str, complete: bool = True) -> str:
    detail = ErrorDetail(code=code, message=message, loc=loc, hint=hint)
    return error_body(usage([detail], complete=complete)).model_dump_json()


def _unopened(id: str, n: int | None, loc: list[str]) -> str:
    """The App's refusal of version n of id, whose file does not read, or of a strategy none of whose versions does."""
    if id in ALL_LOST:
        message = f"{id}: none of its version files can be read: {'、'.join(ALL_LOST[id])}"
        return _refusal("hash_mismatch", message, loc, ALL_LOST_HINT)
    return _refusal("hash_mismatch", f"{id}@{n}: its file cannot be read", loc, UNREADABLE_HINT.format(n=n))


def _left_out(id: str) -> dict:
    """version_unreadable: the version files of id that meta.json does not list and that do not read."""
    numbers = {"version-lost": ["2"], "versions-lost": ["2", "3", "10", "99999999999999999999"]}[id]
    versions = "、".join(numbers)
    text = f"{len(numbers)} version files cannot be read and were left out: {versions}"
    return {"code": "version_unreadable", "text": text, "params": {"count": len(numbers), "versions": versions}}


def _validated(twin: Path) -> list[dict]:
    """strategy_validate: Python fails every strategy given inline, as saved_as reads meta-not-json."""
    groups = {
        "meta_rebuilt": [
            {"saved": {"id": "meta-not-json"}},
            {"saved": {"id": "meta-no-versions"}},
            {"saved": {"id": "meta-n-float"}},
            {"saved": {"id": "version-lost", "n": 2}},
            {"saved": {"id": "version-not-json", "n": 1}},
            {"saved": {"id": "meta-only"}},
            {"strategy": TWIN_SAME},
            {"strategy": SHORT | {"top_n": 14}},  # version 2 of version-not-json, which meta.json vouches for
            {"strategy": _stocks(LISTED, pool_fixtures.SAME)},
        ],
        "unknown_pool": [
            {"strategy": _stocks(LISTED, pool_fixtures.MOVED)},
            {"strategy": _stocks(LISTED, pool_fixtures.FOLDER)},
            {"strategy": _stocks(LISTED, "p-1")},
        ],
    }
    found = []
    for code, bodies in groups.items():
        found += _cases("damaged", twin, [_ask("strategy_validate", body) for body in bodies], differs=code)
    for id in pool_fixtures.BROKEN:
        case = _ask("strategy_validate", {"strategy": _stocks(LISTED, id)})
        answer = _with(_python(case, twin), lambda value, id=id: pool_fixtures.drift_unknown(value, id))
        found.append(_row(case, answer, "bad_file"))
    for id in ("version-lost", "versions-lost"):
        case = _ask("strategy_validate", {"saved": {"id": id}})
        answer = _with(_python(case, twin), lambda value, id=id: value["warnings"].insert(0, _left_out(id)))
        found.append(_row(case, answer, "meta_rebuilt"))
    # the content of strategies that cannot be opened: saved nowhere; only-code's form reads, which is all this needs
    lost = [{"strategy": SHORT | {"top_n": n}} for n in (19, 20, 21)] + [{"saved": {"id": "only-code"}}]
    for case in (_ask("strategy_validate", body) for body in lost):
        answer = _with(_python(case, twin), lambda value: value["saved_as"].clear())
        found.append(_row(case, answer, "hash_mismatch"))
    unopened = [(id, None) for id in ALL_LOST if id != "only-code"]
    for id, n in (("version-not-json", 2), ("version-not-utf8", 2), *unopened):
        found.append(
            _row(_ask("strategy_validate", {"saved": {"id": id}}), _unopened(id, n, ["saved"]), "hash_mismatch")
        )
    newer = _refusal("saved_by_newer", NEWER, ["saved", "id"], NEWER_HINT)
    found.append(_row(_ask("strategy_validate", {"saved": {"id": "meta-newer"}}), newer, "saved_by_newer"))
    return found


def _listed(twin: Path) -> list[dict]:
    """strategy_list and strategy_versions: the twin's, naming what the App cannot open."""
    names = {"both-versions": "both-versions", "only-code": "only-code", "only-version": "只有一版"}  # by meta.json
    lost = {"code": "hash_mismatch", "hint": ALL_LOST_HINT}
    unopened = [{"id": id, "name": names.get(id)} | lost for id in ALL_LOST]
    unopened.append({"id": "meta-newer", "name": "新版策略", "code": "saved_by_newer", "hint": NEWER_HINT})
    unopened.sort(key=lambda row: row["id"])

    def left(value: dict) -> None:
        value.update(rows=[row for row in value["rows"] if row["id"] not in ALL_LOST], unreadable=unopened)

    found = []
    for body in ({}, {"archived": True}):
        case = _ask("strategy_list", body)
        answer = _with(_python(case, twin), left)
        found.append(_row(case, answer, "hash_mismatch"))
    for entry in Library(twin / "strategies").entries():
        case, numbers = _ask("strategy_versions", {"id": entry.id}), UNREADABLE.get(entry.id, [])
        named = [{"n": n, "hint": f"第 {n} 版的文件读不出来，打不开"} for n in numbers]
        answer = _with(
            _python(case, twin), lambda value, named=named: value.update({"unreadable": named} if named else {})
        )
        found.append(_row(case, answer, "hash_mismatch" if named else "meta_rebuilt"))
    return found


def _shown(twin: Path) -> list[dict]:
    """strategy_show and strategy_versions' refusals: every version of every strategy, by its number and without."""
    found = []
    for entry in Library(twin / "strategies").entries():
        listed, unreadable = [v.n for v in entry.versions], UNREADABLE.get(entry.id, [])
        for n in [None, *listed, *(n for n in unreadable if n not in listed)]:
            case = _ask("strategy_show", {"id": entry.id} | ({} if n is None else {"n": n}))
            read = n or listed[-1]
            if read in listed and read in unreadable:
                found.append(_row(case, _unopened(entry.id, read, []), "hash_mismatch"))
                continue
            answer = _python(case, twin)
            if entry.id in ("version-lost", "versions-lost") and read in listed:
                answer = _with(answer, lambda value, id=entry.id: value["warnings"].insert(0, _left_out(id)))
            found.append(_row(case, answer, "meta_rebuilt"))
    for operation in ("strategy_versions", "strategy_show"):
        for id in ("all-lost", "all-lost-no-meta"):
            found.append(_row(_ask(operation, {"id": id}), _unopened(id, None, []), "hash_mismatch"))
        newer = _refusal("saved_by_newer", NEWER, ["id"], NEWER_HINT)
        found.append(_row(_ask(operation, {"id": "meta-newer"}), newer, "saved_by_newer"))
    return found


def _break_version(home: Path) -> str:
    """The current version's file cut short; its path in home."""
    current = json.loads((home / "manifest.json").read_text("utf-8"))["current"]
    path = home / "versions" / f"{current}.json"
    path.write_bytes(path.read_bytes()[:40])
    return path.relative_to(home).as_posix()


def _drop_securities(home: Path) -> str:
    """The securities list both versions have gone; its path in home."""
    [path] = home.rglob("meta/securities.*.json")
    path.unlink()
    return path.relative_to(home).as_posix()
