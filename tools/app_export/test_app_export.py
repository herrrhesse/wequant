"""The App format exporter: what it writes reads back as the Python panel's values, the committed Rust fixture is what
it writes today, and its versions follow the protocol crates/wq-store implements (two kept, axis only appended, one
writer)."""

import datetime as dt
import json
import os
import re
import shutil
from pathlib import Path

import numpy as np
import polars as pl
import pytest

from tools import demo_home
from tools.app_export import appfmt, fixture
from tools.app_export.export import export
from tools.app_export.preclose import differences, limit_rows, sources
from wequant.data.store import Store
from wequant.panel import load_panel

STAMP = "2026-01-01T00:00:00+00:00"


@pytest.fixture(scope="module")
def demo(tmp_path_factory):
    root = tmp_path_factory.mktemp("app")
    demo_home.build(root / "home")
    export(root / "home", root / "app", cache=root / "cache", created_at=STAMP)
    return root


def bits(values):
    return np.asarray(values, dtype=np.float64).view(np.uint64)


def test_the_export_reads_back_as_the_python_panel_bit_for_bit(demo):
    panel = load_panel(store=Store(demo / "home"), cache_dir=demo / "cache")
    app = demo / "app"
    doc = appfmt.read_version(app, appfmt.read_manifest(app)["current"])
    axis = appfmt.read_codes(app, doc)
    cols = [axis.index(c) for c in panel.codes]
    assert np.array_equal(appfmt.read_table(app, doc, "axis/calendar")["date"], appfmt.days(panel.dates))

    def grid(name):
        return appfmt.read_grid(app, doc, name)[:, cols]

    for price in ("open", "high", "low", "close", "preclose"):
        raw = grid(price)
        yuan = np.where(raw == appfmt.NA_I32, np.nan, raw / 1000.0)
        assert np.array_equal(bits(yuan), bits(panel.raw(price))), price
    volume = grid("volume")
    assert np.array_equal(bits(np.where(volume == appfmt.NA_I64, np.nan, volume)), bits(panel.raw("volume")))
    assert np.array_equal(bits(grid("amount")), bits(panel.raw("amount")))
    for name in ("status", "list_days", "delisting"):
        assert np.array_equal(grid(name), getattr(panel, name)), name
    st = grid("st")
    assert np.array_equal(st == 1, panel.st) and np.array_equal(st != -1, panel.st_known)
    state, up = grid("limit_state"), grid("limit_up")
    limited = np.where(up == appfmt.NA_I32, np.nan, up / 1000.0)
    up_yuan = np.where(state == 1, limited, np.where(state == 2, np.inf, np.nan))
    assert np.array_equal(bits(up_yuan), bits(panel.limit_up_price))


def test_the_rust_fixture_is_generated_byte_for_byte_the_same(tmp_path):
    """The fixture is generated, not committed (D20): two generations write the same bytes, so a cached copy is as
    good as a new one."""
    fixture.build(tmp_path / "one")
    fixture.build(tmp_path / "two")

    def files(root):
        return {p.relative_to(root).as_posix(): p.read_bytes() for p in sorted(root.rglob("*")) if p.is_file()}

    one = files(tmp_path / "one")
    assert one == files(tmp_path / "two")
    doc = json.loads(one["data/versions/1.json"])
    assert doc["created_at"] == fixture.STAMP and doc["source"]["code_version"] == fixture.STAMPED
    assert "readers/" not in "".join(one) and ".lock" not in "".join(one)


def test_a_new_version_appends_to_the_code_axis_and_only_two_versions_stay(demo, tmp_path):
    home, out = demo / "home", tmp_path / "app"
    first = ["000031.SZ", "600030.SH"]
    export(home, out, cache=demo / "cache", codes=first, created_at=STAMP)
    export(home, out, cache=demo / "cache", created_at=STAMP)
    manifest = appfmt.read_manifest(out)
    assert (manifest["current"], manifest["previous"]) == (2, 1)
    second = appfmt.read_version(out, 2)
    axis = appfmt.read_codes(out, second)
    assert axis[:2] == first and len(axis) == len(Store(home).read_table("securities"))
    old_close = appfmt.read_grid(out, appfmt.read_version(out, 1), "close")
    assert np.array_equal(appfmt.read_grid(out, second, "close")[:, :2], old_close)
    export(home, out, cache=demo / "cache", created_at=STAMP)
    assert appfmt.read_manifest(out) == {
        "format": 2,
        "current": 3,
        "previous": 2,
        "marks": {},
        "ruled_out": [],
        "last_id": 3,
        "names": {second["name"].split(".")[0]: 4},
    }
    assert sorted(p.name for p in (out / "versions").iterdir()) == ["2.json", "3.json"]
    kept = set(appfmt.version_files(appfmt.read_version(out, 2))) | set(
        appfmt.version_files(appfmt.read_version(out, 3))
    )
    held = {p.relative_to(out).as_posix() for d in appfmt.DATA_DIRS for p in (out / d).rglob("*") if p.is_file()}
    assert held == kept, "files only version 1 used are gone"
    assert appfmt.read_version(out, 3)["grid"] == appfmt.read_version(out, 2)["grid"], "the same data, the same files"


def test_a_marked_version_stays_and_its_mark_carries_over(demo, tmp_path):
    """A manifest wq-store marked (the candidate, the reliable version, a role neither knows yet): the Python writer
    keeps those versions with their files and check records, carries the marks and ruled_out over, and never gives a
    dropped version's id."""
    home, out = demo / "home", tmp_path / "app"
    export(home, out, cache=demo / "cache", codes=["000031.SZ"], created_at=STAMP)
    export(home, out, cache=demo / "cache", codes=["000031.SZ", "600030.SH"], created_at=STAMP)
    at = "2026-12-12T00:00:00+00:00"

    def mark(**marks):
        manifest = appfmt.read_manifest(out)
        by = {"candidate": "auto"}
        manifest["marks"] |= {role: {"version": v, "by": by.get(role, "user"), "at": at} for role, v in marks.items()}
        (out / "manifest.json").write_text(json.dumps(manifest), "utf-8")
        return manifest

    mark(reliable=1, candidate=2)
    export(home, out, cache=demo / "cache", codes=["000031.SZ", "600030.SH", "000071.SZ"], created_at=STAMP)
    manifest = mark(pinned=3)
    manifest["ruled_out"] = [{"version": 3, "why": "marked_bad", "detail": "marked bad by the user", "at": at}]
    manifest["last_id"] = 9  # as after versions 3 to 9 came and went
    (out / "manifest.json").write_text(json.dumps(manifest), "utf-8")
    (out / "checks").mkdir()
    for version in (1, 2, 3, 7):
        (out / "checks" / f"{version}.json").write_text("{}", "utf-8")
    for _ in range(2):
        export(home, out, cache=demo / "cache", created_at=STAMP)
    after = appfmt.read_manifest(out)
    assert (after["current"], after["previous"], after["last_id"]) == (11, 10, 11)
    assert (after["marks"], after["ruled_out"]) == (manifest["marks"], manifest["ruled_out"])
    assert appfmt.version_ids(out) == [1, 2, 3, 10, 11]
    for version in (1, 2, 3):
        assert all((out / rel).is_file() for rel in appfmt.version_files(appfmt.read_version(out, version)))
    assert sorted(p.name for p in (out / "checks").iterdir()) == ["1.json", "2.json", "3.json"]


def test_what_a_manifest_remembers_of_versions_gone_carries_over(demo, tmp_path):
    """Version 1 goes on from one time the user went back, version 2 from another; and a version of the data's day, .8,
    came and went."""
    home, out = demo / "home", tmp_path / "app"
    made = [export(home, out, cache=demo / "cache", codes=["000031.SZ"], created_at=STAMP) for _ in range(2)]
    day = made[0]["name"].split(".")[0]
    at = "2026-12-12T00:00:00+00:00"
    back = {"to": 1, "last_id": 2, "after": "2024-06-28", "at": at}
    manifest = appfmt.read_manifest(out) | {"current": 1, "previous": 2, "names": {"20000104": 3, day: 8}}
    manifest["rollbacks"] = [back | {"versions": [1]}, back | {"versions": [2]}]
    (out / "manifest.json").write_text(json.dumps(manifest), "utf-8")

    made = export(home, out, cache=demo / "cache", created_at=STAMP)

    after = appfmt.read_manifest(out)
    assert (after["current"], after["previous"]) == (3, 1)
    assert after["rollbacks"] == [back | {"versions": [1, 3]}], "version 2 is gone, 3 was made from 1"
    assert (made["name"], after["names"]) == (f"{day}.9", {day: 9}), "no kept version is of a day in 2000"


def test_what_a_manifest_remembers_is_of_the_versions_kept_and_of_every_name_on_the_disk(tmp_path):
    """Version 5 follows 4; 2 is the reliable one, 3 goes. A reader still holds 1, and a name of June 28 above 3's."""
    (tmp_path / "versions").mkdir()
    for version, name in enumerate(["20240627.1", "20240628.4", "20240628.2", "20240701.1", "20240702.1"], 1):
        doc = {"format": appfmt.VERSION_FORMAT, "name": name}
        (tmp_path / "versions" / f"{version}.json").write_text(json.dumps(doc), "utf-8")
    back = {"to": 2, "last_id": 3, "after": "2024-06-28", "at": "2026-12-12T00:00:00+00:00"}
    marks = {"reliable": {"version": 2}}
    before = {"current": 4, "previous": 3, "marks": marks, "rollbacks": [back | {"versions": [2, 3]}]}
    after = {"current": 5, "previous": 4, "marks": marks}
    names = {"20240628": 4, "20240701": 1, "20240702": 1}
    assert appfmt._remembered(tmp_path, before, after) == {"rollbacks": [back | {"versions": [2]}], "names": names}
    given = before | {"names": {"20240628": 7}}
    assert appfmt._remembered(tmp_path, given, after)["names"] == names | {"20240628": 7}


def _renamed(home, to, name):
    """A copy of a home whose version is called name (None: a legacy version, written before versions had names)."""
    shutil.copytree(home, to)
    store = Store(to)
    manifest = store.manifest() | {"name": name}
    if name is None:
        del manifest["name"]
    for path in (to / "manifest.json", store._manifest_path(manifest["version"])):
        path.write_text(json.dumps(manifest), "utf-8")
    return to


def test_an_export_has_the_name_the_version_has_in_the_home(demo, tmp_path):
    held = Store(demo / "home").manifest()
    day = held["last_trade_date"].replace("-", "")
    assert held["name"] == f"{day}.2", "the demo data, then its limit check: the App's own rule would give 1"
    assert appfmt.read_version(demo / "app", 1)["name"] == held["name"]
    for name, expected in ((f"{day}.7", f"{day}.7"), (None, f"{day}.{held['version']}")):
        home = _renamed(demo / "home", tmp_path / f"home-{name}", name)
        made = export(home, tmp_path / f"app-{name}", cache=tmp_path / f"cache-{name}", created_at=STAMP)
        assert (made["name"], made["home_name"]) == (expected, expected)
        assert appfmt.read_version(tmp_path / f"app-{name}", 1)["name"] == expected


def test_an_export_whose_name_a_version_of_the_app_has_takes_the_next_number_of_that_day(demo, tmp_path):
    out, home_name = tmp_path / "app", Store(demo / "home").manifest()["name"]
    day = home_name.split(".")[0]
    made = [export(demo / "home", out, cache=demo / "cache", codes=["000031.SZ"], created_at=STAMP) for _ in range(3)]
    assert [m["name"] for m in made] == [f"{day}.2", f"{day}.3", f"{day}.4"]
    assert {m["home_name"] for m in made} == {home_name}


def test_a_version_name_is_a_date_and_a_number_and_a_new_one_is_past_the_highest_of_its_day():
    taken = ["20261106.2", "20261106.10", "20261107.30"]
    assert appfmt.new_name("20261106", taken) == "20261106.11"
    assert appfmt.new_name("20261109", taken) == "20261109.1"
    assert appfmt.new_name("20261109", taken, "20261106.3") == "20261106.3"
    assert appfmt.new_name("20261109", taken, "20261106.2") == "20261106.11"
    given = {"20261106": 12, "20261109": 4}  # .11 and .12 have gone
    assert appfmt.new_name("20261106", taken, given=given) == "20261106.13"
    assert appfmt.new_name("20261109", taken, "20261106.11", given) == "20261106.13"
    for wrong in ("20261106", "20261106.0", "20261106.02", "20261131.1", "2026-11-06.1", "20261106.99999999999"):
        assert appfmt.name_parts(wrong) is None, wrong
        with pytest.raises(ValueError, match="no version name"):
            appfmt.new_name("20261109", taken, wrong)


def test_as_of_exports_the_market_as_it_stood_that_day(demo, tmp_path):
    """The cut the retention measurement uses: days, codes, events, spans, ranges and issues known by that day."""
    from tools.app_export.retention import cuts

    day = "2024-04-03"  # before a listing (2024-04-08), an adjustment event and a delisting
    out = tmp_path / "app"
    export(demo / "home", out, cache=demo / "cache", as_of=day, created_at=STAMP)
    doc = appfmt.read_version(out, 1)
    last = appfmt.days(np.array([doc["calendar"]["last"]], dtype="datetime64[D]"))[0]
    assert doc["calendar"]["last"] <= day and doc["reason"]["params"]["subset"]["as_of"] == day
    assert appfmt.read_table(out, doc, "meta/factors")["ex_date"].max() <= last
    members = appfmt.read_table(out, doc, "meta/members")
    assert members["start"].max() <= last and members["end"].max() <= last
    securities = json.loads((out / doc["files"][appfmt.SECURITIES]["path"]).read_text("utf-8"))["securities"]
    assert all(s["first_date"] <= day and s["last_date"] <= day for s in securities)
    assert all(s["delist_date"] is None for s in securities), "the delisting at the end of 2024 is not known yet"
    assert len(securities) < len(Store(demo / "home").read_table("securities")), "codes listed later are left out"
    issues = (out / doc["files"][appfmt.ISSUES]["path"]).read_text("utf-8").splitlines()
    assert issues and all(json.loads(line)["date"] <= day for line in issues)
    calendar = np.array(["2026-10-21", "2026-10-22", "2026-10-23", "2026-11-05", "2026-11-06"], dtype="datetime64[D]")
    assert cuts(calendar, "2026-11-08") == {
        "reliable": "2026-10-23",
        "candidate": "2026-10-30",
        "previous": "2026-11-05",
        "current": "2026-11-06",
    }


HASH = "0123456789abcdef" * 4  # of no file here
OURS = [f"grid/open/2024.{HASH}.bin", f"meta/factors.{HASH}.bin", f"issues/{HASH}.jsonl", "checks/7.json"]
OURS += ["tmp/1-2-3.tmp", "tmp/1-py-00ff.tmp"]
FOREIGN = ["axis/note.txt", "grid/open/2024.bin", f"grid/old/open/2024.{HASH}.bin", "meta/说明.txt", "tmp/mine.tmp"]
FOREIGN += ["checks/07.json", "checks/1.txt", "versions/01.json", "versions/copy of 1.json", "strategies/s1/1.json"]


@pytest.fixture
def app(demo, tmp_path):
    """A copy of the exported data directory, of one version."""
    return Path(shutil.copytree(demo / "app", tmp_path / "app"))


def _files(root):
    """Every file below root with its bytes, the locks apart."""
    found = {p.relative_to(root).as_posix(): p for p in root.rglob("*") if p.is_file()}
    return {rel: p.read_bytes() for rel, p in found.items() if rel != ".lock" and not rel.startswith("readers/")}


def _put(root, *names):
    for name in names:
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text("mine", "utf-8")


def _refuses(app, message=None):
    """The clean-up and a writer refuse (with message) and change no file."""
    before = _files(app)
    for write in (lambda: appfmt.collect(app, appfmt.read_manifest(app)), lambda: appfmt.Writer(app)):
        with pytest.raises(ValueError, match=message):
            write()
    assert _files(app) == before


def test_a_clean_up_removes_only_files_named_as_wequant_names_them(app):
    before = _files(app)
    _put(app, *OURS, *FOREIGN)
    appfmt.Writer(app).close()
    assert _files(app) == before | dict.fromkeys(FOREIGN, b"mine")


@pytest.mark.parametrize("name", ["axis", "grid", "meta", "issues", "versions", "checks", "readers", "tmp"])
def test_a_linked_folder_is_never_written_to_or_cleaned_up(app, tmp_path, name):
    outside = tmp_path / "outside"
    (app / name).mkdir(exist_ok=True)
    (app / name).rename(outside)
    _put(outside, "1-2-3.tmp", "7.json", f"{HASH}.jsonl", f"codes.{HASH}.bin")
    before = _files(outside)
    try:
        (app / name).symlink_to(outside, target_is_directory=True)
    except OSError:
        pytest.skip("no right to make a link here")
    _refuses(app, "is a link")
    assert _files(outside) == before


def test_a_copy_that_is_written_to_is_never_copied_over(app):
    """crates/wq-store's relocate copies over a folder with its mark; one left as it was found keeps it."""
    _put(app, "relocating.json")
    with appfmt.exclusive(app / ".lock"), pytest.raises(appfmt.Locked):
        appfmt.Writer(app)
    assert (app / "relocating.json").exists()
    appfmt.Writer(app).close()
    assert not (app / "relocating.json").exists()


def test_versions_without_a_manifest_are_never_cleaned_up(app):
    (app / "manifest.json").unlink()
    _refuses(app, "no manifest.json")


def test_a_version_being_read_that_does_not_read_stops_the_clean_up(app):
    _put(app, *OURS, "versions/9.json", "readers/9.lock")
    fd = os.open(app / "readers" / "9.lock", os.O_RDWR)
    try:
        assert appfmt._try_lock(fd)
        _refuses(app)
    finally:
        os.close(fd)
    appfmt.Writer(app).close()
    assert appfmt.version_ids(app) == [1], "once nobody reads it, it goes"


def test_one_writer_at_a_time(tmp_path):
    with appfmt.Writer(tmp_path / "app"):
        with pytest.raises(appfmt.Locked):
            appfmt.Writer(tmp_path / "app")
    appfmt.Writer(tmp_path / "app").close()


def _rust_kinds(name: str) -> dict[str, tuple]:
    """wq-store's table of issue kinds called name (issue_kinds.rs), in its order: kind -> (table, state, anomaly,
    level), as wequant names classes and levels."""
    rust = (fixture.REPO / "crates" / "wq-store" / "src" / "issue_kinds.rs").read_text("utf-8")
    block = re.search(rf"pub const {name}: &\[IssueKind\] = &\[(.*?)\n\];", rust, re.DOTALL).group(1)
    row = r'kind\("(\w+)", "(\w+)", (true|false), (None|Some\(A::(\w+)\)), L::(\w+)\)'
    levels = {"Error": "error", "Suspicious": "suspicious", "Notice": "notice", "None": None}
    return {
        kind: (table, state == "true", anomaly.lower() if anomaly else None, levels[level])
        for kind, table, state, _, anomaly, level in re.findall(row, block)
    }


def test_wq_store_knows_every_issue_kind_as_wequant_does():
    """Candidates are judged by levels, and the panel excludes days by classes, from wq-store's own table of kinds: it
    must be wequant's, in its order."""
    from wequant.data.schema import ISSUE_KINDS

    wanted = [(k, (v.table, v.state, v.anomaly, v.level)) for k, v in ISSUE_KINDS.items()]
    assert list(_rust_kinds("ISSUE_KINDS").items()) == wanted


def test_wq_store_s_levels_and_actions_without_an_anomaly_are_wequant_s():
    from wequant.data.schema import LEVELS, NOT_ANOMALOUS_ACTIONS

    rust = (fixture.REPO / "crates" / "wq-store" / "src" / "issue_kinds.rs").read_text("utf-8")
    for name, python in (("LEVELS", LEVELS), ("NOT_ANOMALOUS_ACTIONS", NOT_ANOMALOUS_ACTIONS)):
        block = re.search(rf"pub const {name}: [^=]+= &?\[(.*?)\];", rust, re.DOTALL).group(1)
        assert tuple(re.findall(r'"(\w+)"', block)) == python, name


def test_the_app_s_own_issue_kinds_are_none_of_wequant_s():
    """The kinds only the App records are added beside wequant's, never one of them at another level."""
    from wequant.data.schema import ISSUE_KINDS

    app = _rust_kinds("APP_ISSUE_KINDS")
    assert app and not set(app) & set(ISSUE_KINDS)
    assert not any(state for _, state, _, _ in app.values()), "an App kind is never a state"


def test_the_app_s_issue_kinds_are_labelled_and_name_the_tables_its_merge_records_them_in():
    """labels (wq-service) names each kind of wq-store's App table once, in its order, and wq-store gives each a table
    of the merge's flag table."""
    crates = fixture.REPO / "crates"
    labels = (crates / "wq-service" / "src" / "ops" / "labels.rs").read_text("utf-8")
    block = re.search(r"pub const APP_ISSUE_KIND_TEXT: &\[Entry\] = &\[(.*?)\n\];", labels, re.DOTALL).group(1)
    labelled = re.findall(r'\(\s*"(\w+)",', block)
    flags = (crates / "wq-data" / "src" / "merge" / "flags.rs").read_text("utf-8")
    recorded = set(re.findall(r'\("(\w+)", "(\w+)", "\w+"\)', flags))
    app = _rust_kinds("APP_ISSUE_KINDS")
    assert labelled == list(app)
    assert {(kind, table) for kind, table in recorded if kind in app} == {(k, v[0]) for k, v in app.items()}


def test_the_format_numbers_are_wq_store_s_and_another_format_is_refused_by_its_number(demo, tmp_path):
    crate = fixture.REPO / "crates" / "wq-store" / "src"
    rust = (crate / "version.rs").read_text("utf-8") + (crate / "header.rs").read_text("utf-8")
    for name, value in (
        ("MANIFEST_FORMAT: u32", appfmt.MANIFEST_FORMAT),
        ("VERSION_FORMAT: u32", appfmt.VERSION_FORMAT),
        ("FORMAT: u16", appfmt.HEADER_FORMAT),
    ):
        assert re.search(rf"pub const {name} = {value};", rust), name
    out = tmp_path / "app"
    shutil.copytree(demo / "app", out)
    path = out / "versions" / "1.json"
    doc = json.loads(path.read_text("utf-8"))
    doc["format"] = appfmt.VERSION_FORMAT - 1
    path.write_text(json.dumps(doc), "utf-8")
    with pytest.raises(ValueError, match=f"version file of format {appfmt.VERSION_FORMAT - 1}, this reader reads"):
        appfmt.read_version(out, 1)
    with pytest.raises(ValueError, match="version file of format"):
        appfmt.Writer(out)  # builds on nothing it cannot read, and deletes nothing
    with appfmt.exclusive(out / ".lock") as free:
        assert free, "the writer that gave up let go of the lock"
    assert sorted(p.name for p in (out / "grid" / "close").iterdir()) == sorted(
        p.name for p in (demo / "app" / "grid" / "close").iterdir()
    )


DAY = dt.date


def bars_of(precloses: list, derived: list[bool]) -> pl.LazyFrame:
    """One stock's bars on Tuesday 2024-01-02 and the trading days after it, one per preclose."""
    days = [DAY(2024, 1, 2), DAY(2024, 1, 3), DAY(2024, 1, 4), DAY(2024, 1, 5), DAY(2024, 1, 9), DAY(2024, 1, 10)]
    return pl.LazyFrame(
        {"code": "600000.SH", "date": days[: len(precloses)], "preclose": precloses, "preclose_derived": derived}
    )


def test_a_derived_preclose_is_2_when_an_event_falls_after_the_previous_bar_else_1():
    bars = bars_of([None, 10_000, 10_100, 9_000, 9_100, 9_200], [True, True, True, False, True, True])
    events = [DAY(2024, 1, 2), DAY(2024, 1, 4), DAY(2024, 1, 6)]  # the last on a Saturday, its factor unchanged
    adj = pl.LazyFrame({"code": "600000.SH", "ex_date": events, "factor": [1.0, 1.1, 1.1]})
    found = sources(bars, adj)["preclose_source"].to_list()
    # no preclose; no event; event on the day; a source preclose; event on the weekend before; no event
    assert found == [-1, 1, 2, 0, 2, 1]


def test_given_codes_win_over_the_rule():
    bars = bars_of([None, 10_000, 10_100], [True, True, True])
    adj = pl.LazyFrame({"code": "600000.SH", "ex_date": [DAY(2024, 1, 2)], "factor": [1.0]})
    given = pl.DataFrame({"code": ["600000.SH"], "date": [DAY(2024, 1, 4)], "preclose_source": [3]})
    assert sources(bars, adj, given)["preclose_source"].to_list() == [-1, 1, 3]


def test_a_limit_breach_detail_carries_the_bar_s_preclose_source_in_place_of_preclose_derived():
    detail = '{"high": 11500, "preclose": 10000, "preclose_derived": true}'
    issues = pl.DataFrame(
        {"code": "600000.SH", "date": [DAY(2024, 1, 3)] * 2, "kind": ["limit_breach", "off_scale"], "detail": detail}
    )
    found = pl.DataFrame({"code": ["600000.SH"], "date": [DAY(2024, 1, 3)], "preclose_source": [2]}).cast(
        {"preclose_source": pl.Int8}
    )
    rows = {r["kind"]: r["detail"] for r in limit_rows(issues, found).iter_rows(named=True)}
    assert rows == {"limit_breach": '{"high": 11500, "preclose": 10000, "preclose_source": 2}', "off_scale": detail}


def test_a_derived_preclose_the_user_s_rule_would_not_give_is_listed_with_the_rule_s_value():
    bars = pl.LazyFrame(
        {
            "code": "600000.SH",
            "date": [DAY(2024, 1, 2), DAY(2024, 1, 3), DAY(2024, 1, 4), DAY(2024, 1, 5)],
            "close": [10_090, 10_010, 10_090, 5_100],
            "preclose": [None, 10_090, 10_000, 5_040],
            "preclose_derived": True,
        }
    )
    adj = pl.LazyFrame({"code": "600000.SH", "ex_date": [DAY(2024, 1, 5)], "factor": [2.0]})
    found = sources(bars, adj)  # -1, 1, 1, 2
    rows = differences(bars, adj, found).select("date", "preclose_source", "preclose", "rule").rows()
    # 1-03 repeats the close before it; 1-04 does not; 1-05 rounds 5045 half to even, the rule half-up
    assert rows == [(DAY(2024, 1, 4), 1, 10_000, 10_010), (DAY(2024, 1, 5), 2, 5_040, 5_050)]
