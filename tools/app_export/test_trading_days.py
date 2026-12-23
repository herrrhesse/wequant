"""The App's trading calendar (tools.app_export.trading_days): what is written of the home's, when the one there stays, and
which folders the command writes into."""

from __future__ import annotations

import json

import polars as pl
import pytest

from tools import demo_home
from tools.app_export import appfmt, trading_days
from tools.app_export.export import export
from wequant.data.raw import BaoStockRaw

EARLIER, FETCHED, LATER = (f"2024-01-0{day}T01:00:00+00:00" for day in (1, 2, 3))
ROWS = [
    ("2024-01-05", "1", EARLIER),
    ("2024-01-04", "0", FETCHED),
    ("2024-01-03", "1", EARLIER),
    ("2024-01-06", "0", FETCHED),
]


@pytest.fixture
def home(tmp_path):
    """A home with nothing but a published calendar, its rows in no order and of two requests."""
    path = BaoStockRaw.at(tmp_path / "home").trade_dates
    path.parent.mkdir(parents=True)
    pl.DataFrame(ROWS, schema=["calendar_date", "is_trading_day", "_fetched_at"], orient="row").write_parquet(path)
    return tmp_path / "home"


@pytest.fixture
def app(tmp_path):
    """What tells an App data directory: its manifest."""
    root = tmp_path / "app"
    root.mkdir()
    (root / "manifest.json").write_text(json.dumps({"format": appfmt.MANIFEST_FORMAT}), "utf-8")
    return root


def _write(home, app):
    return trading_days.main(["--home", str(home), "--app", str(app)])


def _calendar(app):
    return json.loads((app / "trading_days.json").read_text("utf-8"))


def test_the_calendar_holds_the_trading_days_in_order_and_the_last_day_covered(home, app):
    assert _write(home, app) == 0
    days = {"until": "2024-01-06", "days": ["2024-01-03", "2024-01-05"]}
    assert _calendar(app) == {"format": 1, "source": "baostock", "fetched_at": FETCHED} | days


@pytest.mark.parametrize(
    ("there", "stays"),
    [
        (json.dumps({"fetched_at": LATER}), True),
        (json.dumps({"fetched_at": "2024-01-02T09:30:00+08:00"}), True),  # half an hour later, in another zone
        (json.dumps({"fetched_at": "2024-01-02T08:30:00+08:00"}), False),  # half an hour earlier
        (json.dumps({"fetched_at": "2024-01-03T12:00:00"}), True),  # no zone: this computer's
        (json.dumps({"fetched_at": EARLIER}), False),
        ("{", False),
        ("[]", False),
        (json.dumps({"fetched_at": 5}), False),
    ],
)
def test_a_calendar_fetched_later_stays_and_any_other_is_replaced(home, app, capsys, there, stays):
    (app / "trading_days.json").write_text(there, "utf-8")
    _write(home, app)
    assert ((app / "trading_days.json").read_text("utf-8") == there) == stays
    assert ("kept" if stays else "wrote") in capsys.readouterr().out


def test_a_home_without_a_calendar_leaves_the_one_there(tmp_path, app):
    (app / "trading_days.json").write_text("mine", "utf-8")
    _write(tmp_path, app)
    assert (app / "trading_days.json").read_text("utf-8") == "mine"


@pytest.mark.parametrize("manifest", [None, "{", json.dumps({"version": 1, "tables": {}})])
def test_only_an_app_data_directory_gets_one(home, tmp_path, manifest):
    """Not an empty folder, one of other files or the Python version's data."""
    other = tmp_path / "other"
    other.mkdir()
    if manifest is not None:
        (other / "manifest.json").write_text(manifest, "utf-8")
    before = sorted(p.name for p in other.iterdir())
    with pytest.raises(SystemExit):
        _write(home, other)
    assert sorted(p.name for p in other.iterdir()) == before


def test_another_writer_s_directory_is_left_as_it_is(home, app):
    with appfmt.exclusive(app / ".lock") as taken:
        assert taken
        with pytest.raises(appfmt.Locked):
            _write(home, app)
    assert not (app / "trading_days.json").exists()


def test_an_export_takes_the_calendar_with_it_and_one_that_does_not_read_stops_it_first(tmp_path):
    root = tmp_path / "demo"
    demo_home.build(root)
    path = BaoStockRaw.at(root).trade_dates
    path.parent.mkdir(parents=True)
    pl.DataFrame(ROWS, schema=["calendar_date", "is_trading_day", "_fetched_at"], orient="row").write_parquet(path)
    app = tmp_path / "exported"
    made = export(root, app, cache=tmp_path / "cache")
    assert (made["trading_days"], _calendar(app)["until"]) == (
        "wrote trading_days.json: 2 trading days, up to 2024-01-06",
        "2024-01-06",
    )

    path.write_bytes(path.read_bytes()[:20])
    before = {p: p.read_bytes() for p in app.rglob("*") if p.is_file()}
    with pytest.raises(pl.exceptions.ComputeError):
        export(root, app, cache=tmp_path / "cache")
    assert {p: p.read_bytes() for p in app.rglob("*") if p.is_file()} == before
