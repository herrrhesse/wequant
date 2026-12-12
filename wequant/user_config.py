"""The user's settings outside any data root (round 3, F-30): which data root to use, and how far the first-run setup
has got; one JSON file in wequant.paths.config_dir()."""

from __future__ import annotations

import json
import threading
from collections.abc import Callable
from pathlib import Path

from wequant import paths
from wequant.data.files import FileInUse, atomic_write, read_text

FILE = "config.json"
_CHANGING = threading.Lock()  # one read-change-write at a time, so that concurrent requests never lose a change


def path() -> Path:
    return paths.config_dir() / FILE


def load() -> dict:
    """The settings; {} when there are none (or the file is unreadable: they are only remembered choices)."""
    try:
        return _read()
    except OSError:
        return {}


def change(changed: Callable[[dict], dict]) -> dict:
    """The settings changed(settings) written atomically, read and written in one step; a value None removes the key.

    A replace Windows refuses while a reader has the file open is tried again (FileInUse after the last try, the file
    unchanged), and the settings are never written from a read that failed.
    """
    with _CHANGING:
        settings = {key: value for key, value in changed(_read()).items() if value is not None}
        atomic_write(path(), (json.dumps(settings, ensure_ascii=False, indent=1) + "\n").encode())
        return settings


def update(**changes) -> dict:
    """The settings with changes written atomically; a change to None removes the key."""
    return change(lambda settings: {**settings, **changes})


def configured_home() -> Path | None:
    """The data root the user chose last, if any."""
    home = load().get("home")
    return Path(home) if isinstance(home, str) and home else None


def _read() -> dict:
    """The settings file's object; {} when it is missing or not a JSON object, FileInUse while it stays locked."""
    try:
        found = json.loads(read_text(path()))
    except FileInUse:
        raise
    except (FileNotFoundError, NotADirectoryError, ValueError):
        return {}
    return found if isinstance(found, dict) else {}
