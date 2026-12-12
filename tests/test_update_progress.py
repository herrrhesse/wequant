"""How far an update is: shares by expected seconds, rows told page by page, the seconds left. Synthetic data only."""

import pytest

from tests.update_fake import AFTER_CLOSE, D4, D5, Market, rows, seed_store
from wequant.data.pace import Shares, seconds_left
from wequant.data.sources.baostock import BaoStock
from wequant.data.update import Progress, update


@pytest.fixture
def store(tmp_path):
    return seed_store(tmp_path / "home")


@pytest.fixture
def one_row_pages(monkeypatch):
    """BaoStock pages of one row: the fake's two stocks a day come in two pages."""
    monkeypatch.setattr("wequant.data.sources.baostock.PAGE_ROWS", 1)
    monkeypatch.setattr("tests.baostock_fake.PAGE_ROWS", 1)


def steps_of(store, days, now) -> list:
    steps = []
    update(store, BaoStock(client=Market(days={day: rows(day) for day in days})), now, progress=steps.append)
    return steps


def test_stages_share_the_whole_by_their_expected_seconds_from_where_it_starts():
    shares = Shares({"a": 1.0, "b": 3.0}, start=0.2)
    assert (shares.at("a", 1.0), shares.at("b", 0.5)) == (pytest.approx(0.4), pytest.approx(0.7))


@pytest.mark.parametrize("done, elapsed, left", [(0.5, 10.0, None), (0.01, 60.0, None), (0.25, 60.0, 180)])
def test_the_seconds_left_follow_the_pace_once_enough_is_done_and_has_passed(done, elapsed, left):
    assert seconds_left(done, elapsed) == left


def test_progress_never_goes_back_when_the_work_ahead_is_planned_anew():
    told, clock = [], iter([0.0, 30.0, 40.0])
    progress = Progress(told.append, clock=lambda: next(clock))
    progress.plan({"update_snapshot": 3.0, "update_factors": 1.0})
    progress("update_snapshot", 1.0)  # 0.75 after 30 s
    progress.plan({"update_factors": 9.0, "update_indexes": 1.0})  # more factors than guessed: spread from 0.75
    progress("update_factors", 0.0)
    assert [(s.fraction, s.params["eta_seconds"]) for s in told] == [(0.75, 10), (0.75, 13)]


def test_a_query_tells_the_rows_read_after_each_page(one_row_pages):
    pages = []
    BaoStock(client=Market(days={D4: rows(D4)})).query(
        "query_daily_history_k_AStock", on_page=pages.append, date="2024-01-05"
    )
    assert pages == [1, 2]


def test_each_page_of_a_day_moves_the_snapshot_stage(store, one_row_pages):
    steps = [s for s in steps_of(store, [D4, D5], AFTER_CLOSE[D5]) if s.stage == "update_snapshot"]
    assert [(s.params["day_n"], s.params["day_rows"]) for s in steps] == [(1, 0), (1, 1), (1, 2), (1, 2)] + [
        (2, 0),
        (2, 1),
        (2, 2),
        (2, 2),
    ]


def test_the_first_day_is_expected_to_have_as_many_rows_as_the_last_stored_day_has_bars(store):
    first = next(s for s in steps_of(store, [D4, D5], AFTER_CLOSE[D5]) if s.stage == "update_snapshot")
    assert (first.params["day_total"], first.params["rows_total"]) == (2, 4)  # the seed's two stocks, two days


def test_an_update_s_share_done_never_goes_back_and_ends_at_one(store):
    fractions = [s.fraction for s in steps_of(store, [D4, D5], AFTER_CLOSE[D5])]
    assert fractions == sorted(fractions) and fractions[-1] == 1.0


def test_the_snapshot_stage_ends_at_the_share_its_expected_seconds_give_it(store, monkeypatch):
    monkeypatch.setattr("wequant.data.update.SECONDS_PER_DAY", 60.0)
    monkeypatch.setattr("wequant.data.update.FACTORS_PER_DAY", 0)
    times = {"update_indexes": 20.0, "update_merge": 0.0, "update_commit": 0.0}
    monkeypatch.setattr("wequant.data.update.EXPECTED", times)
    steps = steps_of(store, [D4], AFTER_CLOSE[D4])
    assert [s.fraction for s in steps if s.stage == "update_snapshot"][-1] == pytest.approx(0.75)  # 60 of 80 s
