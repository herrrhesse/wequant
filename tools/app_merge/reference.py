"""The App's merge of BaoStock raw data, done with wequant's own merge: the Python answer crates/wq-data's merge has
to match byte for byte once both are in the App format (tools.diff.merge_fixtures).

wequant.data.merge.plan_merge merges; around it come the App's rules. A whole input the merge cannot use stops it
(Stop). Rows and stocks that break a convention are skipped and recorded (tools.app_merge.screen, .factors). The
conflicts Python holds for a resolution are kept as flagged rows. One cause, one row: a cell whose bar the checks
dropped gets no tradestatus_conflict / no_bar and no before_first_bar. A merged bar without a preclose gets a derived
one (tools.app_merge.preclose). The limit check follows, committed with it. Of a snapshot only the stocks the data
scope holds are merged (tools.app_merge.scope); a row whose code names no stock may be one of any and stays recorded.
"""

from __future__ import annotations

import datetime as dt
import re
import tempfile
from collections.abc import Iterable
from dataclasses import dataclass, field
from pathlib import Path

import polars as pl

from tools.app_merge import preclose, tables
from tools.app_merge.factors import unusable
from tools.app_merge.flags import CONFLICTS, checked, conflict, issue
from tools.app_merge.scope import NO_STOCKS, due, held
from tools.app_merge.screen import Screened, screen
from wequant.data.delistings import overrides_text, parse_overrides
from wequant.data.indexes import OFFERED
from wequant.data.merge.plan import MergePlan, apply_merge, plan_merge
from wequant.data.raw import META_COLUMNS, BaoStockRaw
from wequant.data.schema import DATA_ISSUES, TABLES
from wequant.data.sources.baostock import from_baostock, parse_daily, to_baostock
from wequant.data.store import Store
from wequant.rules.tables import check_store

SNAPSHOT_FIELDS = (  # query_daily_history_k_AStock's
    "date",
    "code",
    "open",
    "high",
    "low",
    "close",
    "preclose",
    "volume",
    "amount",
    "adjustflag",
    "turn",
    "tradestatus",
    "pctChg",
    "peTTM",
    "pbMRQ",
    "psTTM",
    "pcfNcfTTM",
    "isST",
)
FACTOR_FIELDS = ("code", "dividOperateDate", "foreAdjustFactor", "backAdjustFactor", "adjustFactor")
KEY = ["code", "date"]
SUPPRESSED = (pl.col("kind") == "before_first_bar") | (
    (pl.col("kind") == "tradestatus_conflict") & (pl.col("action") == "no_bar")
)


class Stop(ValueError):
    """A whole input the merge cannot use; nothing is written. kind names the case."""

    def __init__(self, kind: str, message: str):
        super().__init__(f"{kind}: {message}")
        self.kind = kind


@dataclass
class Inputs:
    """One merge's raw data, as text rows without the raw layer's own columns."""

    snapshots: dict[dt.date, list[dict]]
    daily_factors: dict[dt.date, list[dict]]
    tables: dict[str, list[dict] | None]  # each SH/SZ factor code's own table; None: not delivered
    version: str  # the newest _baostock_version of the snapshots
    basic: list[dict] | None = None  # stock_basic; None: not delivered
    index_bars: dict[str, list[dict]] = field(default_factory=dict)  # each offered index's rows over the days
    members: dict[str, list[dict]] = field(default_factory=dict)  # each offered index's member list of the last day


def merge(store: Store, raw_root: Path, days: Iterable[dt.date], factor_codes: Iterable[str]) -> pl.DataFrame:
    """Merge the days' snapshots and the factor codes' factors into store as one daily_update version, then commit
    the limit check; Stop when an input cannot be used. Returns (code, date, preclose_source) of each derived
    preclose: the Python store keeps only preclose_derived, so the export takes these (export's preclose_sources)."""
    check_overrides(store)
    days = check_days(store, days)
    codes = sorted(set(factor_codes))
    inputs = read(BaoStockRaw(raw_root), days, codes)
    source = f"baostock@{inputs.version}"
    members, member_issues = _members(store, inputs, days, source)
    kept = _kept(store, members, days[-1])
    screened = [_cut(screen(day, inputs.snapshots[day], source), kept) for day in days]
    codes = [code for code in codes if kept is None or code in kept]
    bad = _unusable(inputs, codes)
    stored = set(store.read_table("adj_factor", columns=["code"])["code"])
    rebuilt = [c for c in codes if c not in bad or (c not in stored and not c.endswith(".BJ"))]
    factor_issues = [_factor_issue(code, check, row, days[-1], source) for code, (check, row) in bad.items()]
    with tempfile.TemporaryDirectory(prefix="app-merge-raw-", ignore_cleanup_errors=True) as scratch:
        raw = _sanitized(Path(scratch), inputs, screened, bad, rebuilt)
        plan = plan_merge(store, raw, days=days, factor_codes=rebuilt, daily=_daily(screened, source))
    derived = preclose.derive(plan, store, inputs.daily_factors, source)
    other = _other_tables(plan, inputs, days, source) + member_issues
    plan.upsert["index_members"] = pl.concat([store.read_table("index_members").clear(), *members.values()])
    rows = [row for s in screened for row in s.issues] + factor_issues + other + _flagged(plan, source)
    _finish(plan, rows, _cells(s.dropped for s in screened), _cells(s.no_status for s in screened))
    apply_merge(store, plan, reason="daily_update")
    check_store(store, commit=True)
    return derived


def check_overrides(store: Store) -> None:
    """Stop when the home's overrides file cannot be used: the delisting kinds are derived with it."""
    try:
        parse_overrides(overrides_text(store.home))
    except ValueError as error:
        raise Stop("overrides", str(error)) from None


def check_days(store: Store, days: Iterable[dt.date]) -> list[dt.date]:
    """The days sorted; Stop when there are none, one is in the calendar already or they skip a calendar day."""
    days = sorted(set(days))
    if not days:
        raise Stop("no_days", "no day to merge")
    calendar = store.read_table("calendar")["date"]
    present = sorted(set(days) & set(calendar))
    if present:
        raise Stop("day_present", f"already in the version: {present}")
    holes = calendar.filter(calendar.is_between(days[0], days[-1]))
    if holes.len():
        raise Stop("calendar_hole", f"the days skip {holes.to_list()}")
    return days


def read(raw: BaoStockRaw, days: list[dt.date], codes: list[str]) -> Inputs:
    """The raw tables of a merge; Stop when a snapshot is missing or empty, or a table's fields or a row's date are
    not the request's. Day by day, then the daily factor tables, then each code's."""
    snapshots, versions = {}, set()
    for day in days:
        frame = _snapshot(raw.daily(day), day)
        snapshots[day] = _rows(frame)
        versions |= set(frame["_baostock_version"])
    daily = {day: _rows(_table(path)) for day in days if (path := raw.daily_factor(day)).exists()}
    shsz = [code for code in codes if not code.endswith(".BJ")]
    own = {c: _rows(_table(p)) if (p := raw.adjust_factor(c)).exists() else None for c in shsz}
    inputs = Inputs(snapshots, daily, own, _newest(versions))
    if raw.stock_basic.exists():
        inputs.basic = _rows(_table(raw.stock_basic, tables.BASIC_FIELDS))
    for index in OFFERED:
        if (path := raw.index(index, days[0], days[-1])).exists():
            inputs.index_bars[index] = _rows(_table(path, tables.INDEX_FIELDS))
    for index in OFFERED:
        if (path := raw.members(index, days[-1])).exists():
            inputs.members[index] = _rows(_table(path, tables.MEMBER_FIELDS))
    return inputs


def _snapshot(path: Path, day: dt.date) -> pl.DataFrame:
    if not path.exists():
        raise Stop("snapshot_missing", f"no snapshot of {day}")
    frame = pl.read_parquet(path)
    if frame.height == 0:
        raise Stop("snapshot_missing", f"the snapshot of {day} has no rows")
    _fields(frame, SNAPSHOT_FIELDS, path)
    wrong = frame.filter(pl.col("date") != day.isoformat())
    if wrong.height:
        raise Stop("snapshot_date", f"the snapshot of {day} has rows of {sorted(set(wrong['date']))}")
    return frame


def _table(path: Path, fields: tuple[str, ...] = FACTOR_FIELDS) -> pl.DataFrame:
    frame = pl.read_parquet(path)
    _fields(frame, fields, path)
    return frame


def _fields(frame: pl.DataFrame, fields: tuple[str, ...], path: Path) -> None:
    found = tuple(c for c in frame.columns if c not in META_COLUMNS)
    if found != fields:
        raise Stop("fields", f"{path.name} has fields {found}, the request {fields}")


def _rows(frame: pl.DataFrame) -> list[dict]:
    return frame.drop(META_COLUMNS, strict=False).to_dicts()


def _newest(versions: set[str]) -> str:
    """The highest version, compared number by number (as plan_merge picks the merge's source)."""
    return max(versions, key=lambda v: [int(n) for n in re.findall(r"[0-9]+", v)])


def _unusable(inputs: Inputs, codes: list[str]) -> dict[str, tuple[str, dict]]:
    """{code: (check, offending row)} of the factor codes whose factor data the merge cannot use."""
    daily = [row for rows in inputs.daily_factors.values() for row in rows]
    found = {code: unusable(code, inputs.tables.get(code), daily) for code in codes}
    return {code: problem for code, problem in found.items() if problem is not None}


def _factor_issue(code: str, check: str, row: dict, day: dt.date, source: str) -> dict:
    return issue("factor_unusable", "stored_kept", code, day, checked("factor_unusable", check, row), source)


def _sanitized(root: Path, inputs: Inputs, screened: list[Screened], bad: dict, rebuilt: list[str]) -> BaoStockRaw:
    """A raw layer of the rows the merge uses: the screened snapshots, the daily factor rows of usable codes, and the
    rebuilt codes' tables (empty for a new code whose factors are unusable)."""
    raw = BaoStockRaw(root)
    for day, s in zip(sorted(inputs.snapshots), screened, strict=True):
        raw.write(raw.daily(day), _text(s.rows, SNAPSHOT_FIELDS, inputs.version))
    dropped = {to_baostock(code) for code in bad if not code.endswith(".BJ")}
    for day, rows in inputs.daily_factors.items():
        raw.write(
            raw.daily_factor(day), _text([r for r in rows if r["code"] not in dropped], FACTOR_FIELDS, inputs.version)
        )
    for code in rebuilt:
        rows = [] if code in bad else inputs.tables[code]
        raw.write(raw.adjust_factor(code), _text(rows, FACTOR_FIELDS, inputs.version))
    return raw


def _text(rows: list[dict], fields: tuple[str, ...], version: str) -> pl.DataFrame:
    """A raw-layer frame of text rows."""
    frame = pl.DataFrame(rows, schema=dict.fromkeys(fields, pl.String))
    return frame.with_columns(_request=pl.lit("app_merge"), _fetched_at=pl.lit(""), _baostock_version=pl.lit(version))


def _daily(screened: Iterable[Screened], source: str, fields: tuple[str, ...] = SNAPSHOT_FIELDS) -> pl.DataFrame:
    """The screened rows as read_daily gives them: parsed, with turn and source."""
    frame = pl.DataFrame([row for s in screened for row in s.rows], schema=dict.fromkeys(fields, pl.String))
    return parse_daily(frame, turn=True).with_columns(source=pl.lit(source))


def _kept(store: Store, members: dict[str, pl.DataFrame], last: dt.date) -> set[str] | None:
    """The stocks an update keeps (None: every one): those the version has and those the data scope owes up to last,
    the last new day. wequant.data.update._in_scope looks at the members of that day alone, and so leaves out a former
    member whose first bar comes later."""
    layers = held(store)
    if layers[0].scope.all:
        return None
    key = ["index_code", "code", "start_date"]
    new = pl.concat([store.read_table("index_members").clear(), *members.values()])
    spans = pl.concat([store.read_table("index_members").join(new, on=key, how="anti"), new])
    return set(store.read_table("securities")["code"]) | set(due(layers, last, NO_STOCKS, spans))


def _cut(screened: Screened, kept: set[str] | None) -> Screened:
    """A day's screened rows without the stocks outside kept (None: every stock), nor anything they raised."""
    if kept is None:
        return screened
    return Screened(
        [row for row in screened.rows if from_baostock(row["code"]) in kept],
        [row for row in screened.issues if row["kind"] == "code_malformed" or row["code"] in kept],
        {cell for cell in screened.dropped if cell[0] in kept},
        {cell for cell in screened.no_status if cell[0] in kept},
    )


def _members(
    store: Store, inputs: Inputs, days: list[dt.date], source: str
) -> tuple[dict[str, pl.DataFrame], list[dict]]:
    """The index_members rows each index's member list gives; the lists' issues."""
    stored, before = store.read_table("index_members"), store.read_table("calendar")["date"].max()
    spans, issues = {}, []
    for index, rows in sorted(inputs.members.items()):
        spans[index], found = tables.member_spans(stored, index, rows, before, days, source)
        issues += found
    return spans, issues


def _other_tables(plan: MergePlan, inputs: Inputs, days: list[dt.date], source: str) -> list[dict]:
    """stock_basic applied to the plan's securities and the index bars put in its upserts; their issues."""
    issues = []
    if inputs.basic is not None:
        plan.replace["securities"], found = tables.names(plan.replace["securities"], inputs.basic, days[-1], source)
        issues += found
    bars = [pl.DataFrame(schema=TABLES["index_bars"].schema)]
    for index, rows in sorted(inputs.index_bars.items()):
        found, dropped = tables.index_bars(index, rows, days, source)
        bars.append(found)
        issues += dropped
    plan.upsert["index_bars"] = pl.concat(bars)
    return issues


def _flagged(plan: MergePlan, source: str) -> list[dict]:
    """The plan's conflicts as flagged rows; ValueError on a kind the App does not keep that way."""
    kinds = dict(CONFLICTS)
    other = set(plan.unresolved["kind"]) - set(kinds)
    if other:
        raise ValueError(f"conflicts the App has no flagged row for: {sorted(other)}")
    rows = plan.unresolved.to_dicts()
    return [issue(r["kind"], "flagged", r["code"], r["date"], conflict(r["kind"], r), source) for r in rows]


def _cells(groups: Iterable[set]) -> pl.DataFrame:
    cells = sorted(set().union(*groups))
    return pl.DataFrame(cells, schema={"code": pl.String, "date": pl.Date}, orient="row")


def _finish(plan: MergePlan, rows: list[dict], dropped: pl.DataFrame, no_status: pl.DataFrame) -> None:
    """The plan as the App commits it: its issues with the App's rows (a row replaces one of its key) and without the
    rows a dropped bar would repeat, the status rows of malformed status taken out, no conflict left."""
    key = list(DATA_ISSUES.key)
    table = plan.replace["data_issues"]
    repeated = table.filter(SUPPRESSED).join(dropped, on=KEY, how="semi")
    table = table.join(repeated.select(key), on=key, how="anti")
    new = pl.DataFrame(rows, schema=DATA_ISSUES.schema)
    plan.replace["data_issues"] = pl.concat([table.join(new.select(key), on=key, how="anti"), new]).sort(key)
    status = plan.replace_parts["daily_status"]
    plan.replace_parts["daily_status"] = status.join(no_status, on=KEY, how="anti")
    plan.unresolved = plan.unresolved.clear()
