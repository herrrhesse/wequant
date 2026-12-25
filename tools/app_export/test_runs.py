"""Python's backtest records as the App keeps them (tools.app_export.runs): which are converted, what is said of them,
and what a record says that no table does."""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import shutil
import struct

import pytest

from tools import demo_home
from tools.app_export import appfmt, runs
from tools.app_export.export import export
from wequant import service
from wequant.backtest import run_form
from wequant.data.store import Store, version_name
from wequant.runs import Archive
from wequant.storage import settings

FORM = {"strategy": {"factors": [{"name": "price", "expr": "close"}], "top_n": 3}, "end": "2024-12-31"}


@pytest.fixture(scope="module")
def made(tmp_path_factory):
    """A home with two runs, from 2024-10 and from 2024-11, and the runs."""
    home = tmp_path_factory.mktemp("runs") / "home"
    demo_home.build(home, scope="csi300")
    found = [run_form(FORM | {"start": f"2024-{month}-01"}, store=Store(home)) for month in (10, 11)]
    for run in found:
        Archive(home / "runs").save(run)
    return home, found


@pytest.fixture
def home(made, tmp_path):
    """A home of the test's own with those runs, and nothing else."""
    archive = Archive(tmp_path / "home" / "runs")
    for run in made[1]:
        archive.save(run)
    return tmp_path / "home"


@pytest.fixture
def app(tmp_path):
    root = tmp_path / "app"
    root.mkdir()
    (root / "manifest.json").write_text(json.dumps({"format": appfmt.MANIFEST_FORMAT}), "utf-8")
    return root


def _put(home, app):
    with appfmt.writing(app):
        return runs.put(home, app)


def _records(app):
    return {path.stem: path.read_bytes() for path in (app / "runs").iterdir()}


def _document(record, name):
    """The JSON of a part, found by the directory as docs/app-format.md has it."""
    for i in range(struct.unpack_from("<Q", record, 16)[0]):
        part, at, length = struct.unpack_from("<16sQQ", record, 64 * (i + 1))
        if part.rstrip(b"\0").decode() == name:
            return json.loads(record[at : at + length])
    raise KeyError(name)


def test_every_run_that_reads_is_converted_and_any_other_is_named(made, home, app):
    first, second = (run.id for run in made[1])
    (home / "runs" / first / "daily.parquet").write_bytes(b"damaged")
    (home / "runs" / "notes").mkdir()
    found = _put(home, app)
    assert (found["converted"], found["there"], found["unreadable"]) == (1, 0, [first])
    assert list(_records(app)) == [second]
    assert first in found["said"]


def test_a_record_that_is_there_stays_as_it_is(made, home, app):
    first, second = (run.id for run in made[1])
    (app / "runs").mkdir()
    (app / "runs" / f"{first}.wqrun").write_bytes(b"the App's own")
    found = _put(home, app)
    assert (found["converted"], found["there"]) == (1, 1)
    assert _records(app)[first] == b"the App's own"


def test_records_beyond_the_limit_all_stay_and_the_size_and_the_limit_are_told(home, app):
    settings.change(app, lambda now: {"runs_limit_gb": 1e-6})
    found = _put(home, app)
    records = _records(app)
    assert len(records) == 2
    assert found["bytes"] == sum(map(len, records.values())) > 1e-6 * (1 << 30)
    assert "上限 1e-06 GB" in found["said"] and "已经超过上限" in found["said"]
    settings.change(app, lambda now: {"runs_limit_gb": 2.0})
    assert "已经超过上限" not in _put(home, app)["said"]


@pytest.mark.parametrize(
    ("app_settings", "goes"),
    [
        ('{"runs_limit_gb": 1e-6, "later": 1, "keep_versions": 0}', True),
        ('{"runs_limit_gb": 1e-6, "pinned_runs": "5"}', False),
        ('{"runs_limit_gb": null}', False),
        ("{", False),
    ],
)
def test_the_oldest_are_said_to_go_only_where_the_app_settings_say_which_stay(home, app, app_settings, goes):
    (app / "settings.json").write_text(app_settings, "utf-8")
    said = _put(home, app)["said"]
    assert ("从最旧的删起" in said, "不会自动删" in said) == (goes, not goes)


def test_the_size_limit_comes_along_unless_the_app_has_settings_of_its_own(home, app):
    settings.change(home, lambda now: {"runs_limit_gb": 5})
    found = _put(home, app)
    assert settings.load(app)[0].runs_limit_gb == found["limit_gb"] == 5
    settings.change(app, lambda now: {"runs_limit_gb": 3})
    found = _put(home, app)
    assert settings.load(app)[0].runs_limit_gb == found["limit_gb"] == 3
    assert "Python 版设的上限是 5 GB" in found["said"]


@pytest.mark.parametrize("limit", ["1e999", "1" + "0" * 400])
def test_a_size_limit_the_app_cannot_read_stays_behind_and_is_told(home, app, limit):
    (home / "settings.json").write_text(f'{{"runs_limit_gb": {limit}}}', "utf-8")
    assert "上限太大" in _put(home, app)["said"]
    assert not (app / "settings.json").exists()


def test_a_pinned_run_is_pinned_in_the_app_too_beside_those_pinned_there(made, home, app):
    first = made[1][0].id
    settings.change(home, lambda now: {"pinned_runs": (first, "0123456789abcdef")})  # the other is gone
    settings.change(app, lambda now: {"pinned_runs": ("fedcba9876543210",)})
    _put(home, app)
    assert set(settings.load(app)[0].pinned_runs) == {first, "fedcba9876543210"}


def test_app_settings_that_do_not_read_are_not_written_over(made, home, app):
    first = made[1][0].id
    settings.change(home, lambda now: {"pinned_runs": (first,)})
    (app / "settings.json").write_text("{", "utf-8")
    found = _put(home, app)
    assert (app / "settings.json").read_text("utf-8") == "{"
    assert first in found["said"]


def test_a_limit_the_app_waits_for_is_not_filled_in(made, home, app):
    """The App writes null after its settings.json was damaged, and cleans up no run until the user sets a limit."""
    first, second = (run.id for run in made[1][:2])
    settings.change(home, lambda now: {"pinned_runs": (first,), "runs_limit_gb": 5})
    waiting = json.dumps({"runs_limit_gb": None, "pinned_runs": [second]})
    (app / "settings.json").write_text(waiting, "utf-8")
    said = _put(home, app)["said"]
    assert (app / "settings.json").read_text("utf-8") == waiting
    assert first in said and "5 GB" in said


def test_a_run_from_before_names_were_noted_gets_the_name_of_its_version_while_that_is_kept(made, home, app):
    kept, (run, _) = made
    shutil.copytree(kept / "manifests", home / "manifests")
    _put(home, app)
    noted = _document(_records(app)[run.id], "made.json")["store_version_name"]
    assert noted == version_name(Store(kept).manifest(run.store_version))
    manifest = home / "manifests" / f"manifest.v{run.store_version}.json"
    manifest.write_text(manifest.read_text("utf-8")[:40], "utf-8")  # it is only asked for a name: converted without
    for gone in (False, True):
        if gone:
            manifest.unlink()
        shutil.rmtree(app / "runs")
        _put(home, app)
        assert _document(_records(app)[run.id], "made.json")["store_version_name"] is None


def test_a_record_has_the_fee_rules_python_shows_unless_they_have_changed_since(made):
    home, (saved, _) = made
    run, notes = Archive(home / "runs").load(saved.id), Archive(home / "runs").notes(saved.id)
    context = service.Context(home=home)
    shown = service.runs_show(service.RunRequest(id=run.id), context).model_dump(mode="json")["fees"]
    assert shown and _document(runs.record(run, notes), "run.json")["fees"] == shown
    run.ledger.meta["rules_key"] = "0123456789ab-r1"
    assert _document(runs.record(run, notes), "run.json")["fees"] is None


def test_the_digest_is_of_every_stock_looked_at_in_the_documented_bytes(made):
    home, _ = made
    risen = {"name": "risen", "expr": {"text": "C > REF(C, 455)"}}  # no answer before a stock has that many days
    form = FORM | {"strategy": FORM["strategy"] | {"filters": [risen]}, "start": "2024-10-01"}
    run = run_form(form, store=Store(home))
    whole = hashlib.sha256()
    flag = {None: -1, False: 0, True: 1}
    verdicts = run.detail.columns[2 : run.detail.columns.index("scored")]
    assert set(run.detail[verdicts[-1]]) == set(flag)
    for row in run.detail.iter_rows(named=True):
        flags = [flag[row[name]] for name in [*verdicts, "scored"]]
        day = (row["date"] - dt.date(1970, 1, 1)).days
        rank = -1 if row["rank"] is None else row["rank"]
        whole.update(struct.pack(f"<i16s{len(flags)}bi", day, row["code"].encode(), *flags, rank))
    about = _document(runs.record(run, {"code_version": "1", "created_at": ""}), "run.json")
    assert about["detail"] == {"rows": run.detail.height, "sha256": whole.hexdigest()}


def test_an_export_of_the_whole_home_takes_its_records_and_saved_strategies_along(made, tmp_path):
    home, found = made
    said = export(home, tmp_path / "app", cache=tmp_path / "cache")
    assert said["runs"]["converted"] == 2
    assert list(said["library"]["strategies"]["copied"]) == [
        path.name for path in sorted((home / "strategies").iterdir())
    ]
    assert set(_records(tmp_path / "app")) == {run.id for run in found}


def test_an_export_of_an_old_version_leaves_them(made, tmp_path):
    home, _ = made
    said = export(home, tmp_path / "app", version=1, cache=tmp_path / "cache")
    assert said["runs"] is said["library"] is None
    assert not (tmp_path / "app" / "runs").exists() and not (tmp_path / "app" / "strategies").exists()
