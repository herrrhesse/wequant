"""data update: the daily update's result and its failures, against a fake BaoStock. Synthetic data only."""

import datetime as dt
import sys
from types import SimpleNamespace

import pytest

from tests.baostock_raw_fake import D1
from tests.update_fake import AFTER_CLOSE, D4, D5, Market, joining_market, rows, seed_store
from wequant.data.build import build
from wequant.data.raw import BaoStockRaw
from wequant.data.scope import Scope
from wequant.data.sources.baostock import BaoStock
from wequant.data.store import Store, exclusive
from wequant.service import Context, Exit, ServiceError, UpdateRequest, data_update


@pytest.fixture
def home(tmp_path):
    return seed_store(tmp_path / "home").home


def updated(home, monkeypatch, market) -> object:
    monkeypatch.setattr("wequant.data.sources.baostock.import_baostock", lambda: market)
    return data_update(UpdateRequest(), Context(home, clock=lambda: AFTER_CLOSE[D4].isoformat()))


def failure(home, monkeypatch, market) -> ServiceError:
    with pytest.raises(ServiceError) as caught:
        updated(home, monkeypatch, market)
    assert Store(home).versions() == [1]  # the store is as it was
    return caught.value


def test_the_result_names_the_new_version_and_says_what_came_in(home, monkeypatch):
    result = updated(home, monkeypatch, Market(days={D4: rows(D4)}))
    assert (result.ok, result.status, result.data_version, result.previous_version, result.days) == (
        True,
        "updated",
        2,
        1,
        [D4],
    )
    assert result.text == "更新完成：新增 1 个交易日，数据到 2024-01-05"


def by_index(tmp_path):
    """A data root built by CSI 300 from D1 to D3; the index lists 600003.SH instead of 600001.SH from D5."""
    store = Store(tmp_path / "by_index")
    closed = dt.datetime(2024, 1, 4, 10, 0, tzinfo=dt.UTC)  # 18:00 in Shanghai: D3 has closed
    build(store, BaoStock(client=joining_market()), 1, closed, start=D1, scope=Scope(indexes=("000300.SH",)))
    return store.home


def steps_of(home, monkeypatch, day) -> tuple[object, list]:
    steps = []
    monkeypatch.setattr("wequant.data.sources.baostock.import_baostock", joining_market)
    context = Context(home, clock=lambda: AFTER_CLOSE[day].isoformat(), progress=steps.append)
    return data_update(UpdateRequest(), context), steps


def test_an_update_and_the_join_of_a_new_member_after_it_move_one_bar_forward_to_its_end(tmp_path, monkeypatch):
    result, steps = steps_of(by_index(tmp_path), monkeypatch, D5)
    fractions = [step.fraction for step in steps]
    assert result.joined == 1 and fractions == sorted(fractions) and fractions[-1] == 1.0
    assert [s.params["code"] for s in steps if s.stage == "update_join"] == ["600003.SH"]


def test_an_update_without_a_new_member_has_no_join_stage_and_ends_at_one(tmp_path, monkeypatch):
    result, steps = steps_of(by_index(tmp_path), monkeypatch, D4)
    assert result.joined == 0 and steps[-1].fraction == 1.0
    assert "update_join" not in {step.stage for step in steps}


def test_a_missing_baostock_package_is_source_missing_with_a_chinese_hint_not_an_internal_error(home, monkeypatch):
    monkeypatch.setitem(sys.modules, "baostock", None)  # as if the package were not installed
    with pytest.raises(ServiceError) as caught:
        data_update(UpdateRequest(), Context(home, clock=lambda: AFTER_CLOSE[D4].isoformat()))
    error = caught.value
    assert (error.exit, [d.code for d in error.detail]) == (Exit.UNREACHABLE, ["source_missing"])
    assert "uv sync --extra server" in error.detail[0].hint and Store(home).versions() == [1]


def test_a_lost_connection_is_unreachable(home, monkeypatch):
    error = failure(home, monkeypatch, Market(days={D4: rows(D4)}, fail_on="query_daily_history_k_AStock"))
    assert (error.exit, [d.code for d in error.detail]) == (Exit.UNREACHABLE, ["source_unreachable"])


def test_a_refused_login_is_unreachable(home, monkeypatch):
    refused = Market()
    refused.login = lambda: SimpleNamespace(error_code="10001001", error_msg="用户未登录")
    assert failure(home, monkeypatch, refused).exit == Exit.UNREACHABLE


def test_another_baostock_session_makes_it_wait(home, monkeypatch):
    raw = BaoStockRaw.at(home)
    raw.root.mkdir(parents=True)
    with exclusive(raw.root / ".lock"):
        error = failure(home, monkeypatch, Market(days={D4: rows(D4)}))
    assert (error.exit, [d.code for d in error.detail]) == (Exit.LOCKED, ["store_busy"])
