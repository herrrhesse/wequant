"""The App format exporter: what it writes reads back as the Python panel's values, the committed Rust fixture is what
it writes today, and its versions follow the protocol crates/wq-store implements (two kept, axis only appended, one
writer)."""

import json
import re
import shutil

import numpy as np
import pytest

from tools import demo_home
from tools.app_export import appfmt, fixture
from tools.app_export.export import export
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


def test_one_writer_at_a_time(tmp_path):
    with appfmt.Writer(tmp_path / "app"):
        with pytest.raises(appfmt.Locked):
            appfmt.Writer(tmp_path / "app")
    appfmt.Writer(tmp_path / "app").close()


def test_wq_store_knows_every_issue_kind_at_its_level():
    """Candidates are judged by levels from wq-store's own table of kinds: it must be wequant's."""
    from wequant.data.schema import ISSUE_KINDS

    rust = (fixture.REPO / "crates" / "wq-store" / "src" / "roles.rs").read_text("utf-8")
    table = dict(re.findall(r'\("(\w+)", IssueLevel::(\w+)\)', rust))
    names = {"Error": "error", "Suspicious": "suspicious", "Notice": "notice", "None": None}
    assert {k: names[v] for k, v in table.items()} == {k: v.level for k, v in ISSUE_KINDS.items()}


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
