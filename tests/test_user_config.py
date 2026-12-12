"""The user's settings file: concurrent changes and a Windows that refuses to replace a file a reader has open."""

import os
import threading
import time

import pytest

from wequant import user_config
from wequant.data import files
from wequant.data.files import FileInUse


def test_concurrent_changes_each_keep_every_other_change():
    def added(settings, n):
        time.sleep(0.001)  # read, then a pause before the write: without one step for both, changes would be lost
        return settings | {"seen": [*settings.get("seen", []), n]}

    def add(n):
        user_config.change(lambda settings: added(settings, n))

    threads = [threading.Thread(target=add, args=(n,)) for n in range(40)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()

    assert sorted(user_config.load()["seen"]) == list(range(40))


def test_a_replace_refused_a_few_times_is_tried_again_until_it_goes_through(monkeypatch):
    refusals, replace = iter([PermissionError("in use")] * 3), os.replace

    def refused_then_real(source, target):
        if (error := next(refusals, None)) is not None:
            raise error
        replace(source, target)

    monkeypatch.setattr(files.os, "replace", refused_then_real)
    monkeypatch.setattr(files.time, "sleep", lambda seconds: None)

    user_config.update(home="/data")

    assert user_config.load() == {"home": "/data"}


def test_a_replace_refused_on_every_try_fails_and_leaves_the_settings_as_they_were(monkeypatch):
    user_config.update(home="/before")

    def refused(source, target):
        raise PermissionError("in use")

    with monkeypatch.context() as patched, pytest.raises(FileInUse):
        patched.setattr(files.os, "replace", refused)
        patched.setattr(files.time, "sleep", lambda seconds: None)
        user_config.update(home="/after")
    assert user_config.load() == {"home": "/before"}
    assert [p.name for p in user_config.path().parent.iterdir()] == ["config.json"]


def test_a_change_whose_read_stays_refused_writes_nothing(monkeypatch):
    user_config.update(home="/before", setup={"step": 2})

    def locked(path):
        raise FileInUse(path)

    with monkeypatch.context() as patched, pytest.raises(FileInUse):
        patched.setattr(user_config, "read_text", locked)
        user_config.update(setup=None)
    assert user_config.load() == {"home": "/before", "setup": {"step": 2}}
