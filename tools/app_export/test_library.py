"""Saved strategies and stock pools taken along to the App (tools.app_export.library): what is copied, what stays as the
App has it, and what is told."""

from __future__ import annotations

import json
import os

import pytest

from tools.app_export import appfmt, library
from wequant.pools.book import PoolBook
from wequant.strategy import Strategy
from wequant.strategy.library import Library

FORM = {"factors": [{"name": "price", "expr": "close"}], "top_n": 3}


@pytest.fixture
def home(tmp_path):
    """A home with a strategy of two versions, one written as code, and a stock pool."""
    saved = Library(tmp_path / "home" / "strategies")
    for top_n in (3, 4):
        saved.save(Strategy.from_form(FORM | {"top_n": top_n}), "low", "低价")
    saved.save(Strategy.from_form(FORM), "typed", "手写", code=json.dumps(FORM, indent=1))
    PoolBook(tmp_path / "home").save("我的", ["600000.SH"])
    return tmp_path / "home"


@pytest.fixture
def app(tmp_path):
    root = tmp_path / "app"
    root.mkdir()
    (root / "manifest.json").write_text(json.dumps({"format": appfmt.MANIFEST_FORMAT}), "utf-8")
    return root


def _put(home, app, wq=None):
    with appfmt.writing(app):
        return library.put(home, app, wq)


def _files(root):
    """Every file of the strategies and pools under root, with its bytes and its time."""
    found = [path for folder in library.KINDS for path in (root / folder).rglob("*") if path.is_file()]
    return {path.relative_to(root).as_posix(): (path.read_bytes(), path.stat().st_mtime_ns) for path in found}


def _pool(home):
    return next((home / "pools").iterdir())


def test_each_is_copied_as_it_is_with_its_time_one_that_is_damaged_too(home, app):
    pool = _pool(home).stem
    (home / "strategies" / "low" / "1.json").write_bytes(b"\xff not JSON")
    (home / "pools" / "p-00000001.json").write_bytes(b"{")
    for path in (home / "strategies").glob("*/*.json"):
        os.utime(path, ns=(10**18, 10**18))
    given = _files(home)
    for being_written in ("strategies/low/.2.json.77.tmp", "pools/.p-00000002.json.77.tmp"):
        (home / being_written).write_bytes(b"{")
    found = _put(home, app)
    assert _files(app) == {name: file for name, file in given.items() if not name.endswith(".lock")}
    assert found["strategies"]["copied"] == {"low": "低价", "typed": "手写"}
    assert found["pools"]["copied"] == {"p-00000001": None, pool: "我的"}


def test_one_the_app_has_whole_stays_as_the_app_has_it_since(home, app):
    _put(home, app)
    there = Library(app / "strategies")
    there.save(Strategy.from_form(FORM | {"top_n": 9}), "low", "低价改")
    before = _files(app)
    found = _put(home, app)
    assert _files(app) == before
    names = {"low": "低价", "typed": "手写"}
    assert found["strategies"] == {"copied": {}, "there": names, "differ": {}, "closed": {}}
    assert found["pools"]["there"] == {_pool(home).stem: "我的"}


def test_one_that_differs_from_the_apps_stays_behind_and_is_told_by_its_name(home, app):
    _put(home, app)
    Library(home / "strategies").save(Strategy.from_form(FORM | {"top_n": 5}), "low", "低价")
    Library(app / "strategies").save(Strategy.from_form(FORM | {"top_n": 6}), "low", "低价")
    pool = _pool(home).stem
    PoolBook(app).save("我的", ["600010.SH"], pool)
    before = _files(app)
    found = _put(home, app)
    assert _files(app) == before
    assert (found["strategies"]["differ"], found["pools"]["differ"]) == ({"low": "低价"}, {pool: "我的"})
    assert f"策略“低价”（low）、股票池“我的”（{pool}）" in found["said"]


@pytest.mark.parametrize("written", [1, 2])
def test_a_copy_that_was_cut_short_is_finished_the_next_time(home, app, monkeypatch, written):
    left = iter(range(written))

    def until_the_disk_is_full(root, path, data, write=appfmt.write_atomic):
        if next(left, None) is None:
            raise OSError("no space left")
        write(root, path, data)

    monkeypatch.setattr(appfmt, "write_atomic", until_the_disk_is_full)
    assert _put(home, app)["strategies"]["closed"] == {"low": None, "typed": None}
    monkeypatch.undo()
    assert _put(home, app)["strategies"]["copied"] == {"low": "低价", "typed": "手写"}
    assert _files(app) == {name: file for name, file in _files(home).items() if not name.endswith(".lock")}


@pytest.mark.skipif(os.name == "nt" or os.geteuid() == 0, reason="the system lets this user read every file")
def test_one_that_may_not_be_read_is_told_and_the_others_are_copied(home, app):
    closed = home / "strategies" / "low" / "2.json"
    closed.chmod(0)
    found = _put(home, app)
    closed.chmod(0o600)
    assert (found["strategies"]["copied"], found["strategies"]["closed"]) == ({"typed": "手写"}, {"low": None})
    assert not (app / "strategies" / "low").exists() and "策略（low）" in found["said"]
    (home / "pools").chmod(0)
    found = _put(home, app)
    (home / "pools").chmod(0o700)
    assert "股票池（整个文件夹）" in found["said"] and found["strategies"]["there"]


@pytest.mark.skipif(os.name == "nt", reason="needs symbolic links")
def test_nothing_is_written_outside_the_app_directory(home, app, tmp_path):
    (tmp_path / "elsewhere").mkdir()
    (app / "strategies").symlink_to(tmp_path / "elsewhere")
    found = _put(home, app)
    assert list(found["strategies"]["closed"]) == ["low", "typed"] and list((tmp_path / "elsewhere").iterdir()) == []
    assert len(found["pools"]["copied"]) == 1


def test_what_the_app_does_not_read_of_the_copies_is_told_in_its_words(home, app, monkeypatch):
    refused = {"message": "", "detail": [{"hint": "这个数太大"}]}
    rows = [{"n": 1}, {"n": 2}, {"n": 3}]
    pool = _pool(home).name
    answers = {
        ("strategy_versions", "low", None): {"rows": rows, "unreadable": [{"n": 3, "hint": "第 3 版的文件读不出来"}]},
        ("strategy_show", "low", 1): {"id": "low"},
        ("strategy_show", "low", 2): refused,
        ("strategy_show", "low", 3): refused,
        ("strategy_versions", "typed", None): {"message": "none reads", "detail": [{"hint": None}]},
        ("pools_list", None, None): {
            "unreadable": [{"file": pool, "hint": "坏了"}, {"file": "p-1.json", "hint": "旧的"}]
        },
    }
    monkeypatch.setattr(
        library, "_ask", lambda wq, root, operation, id=None, n=None: answers[operation, id, n] if root == app else None
    )
    found = _put(home, app, "wq")
    assert found["unreadable"] == [
        "策略“低价”（low）第 2 版：这个数太大",
        "策略“低价”（low）第 3 版：第 3 版的文件读不出来",
        "策略“手写”（typed）：打不开（none reads）",
        f"股票池“我的”（{pool.removesuffix('.json')}）：坏了",
    ]
    assert "没有核对" not in found["said"]


def test_without_the_apps_program_the_copies_are_made_and_said_to_be_unchecked(home, app, tmp_path):
    for wq in (None, tmp_path / "none"):
        found = _put(home, app, wq)
        assert len(found["strategies"]["copied"]) == 2 and "没有核对" in found["said"]
        for path in (app / "strategies").rglob("*.json"):
            path.unlink()
