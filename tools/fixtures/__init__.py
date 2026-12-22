"""The test fixtures the Rust crates read, generated rather than committed (D20 keeps data files out of the
repository): one entry per fixture set, the directory its tests read and the function that writes it.

Run: uv run python -m tools.fixtures [NAME...]   (no NAME: every one)
Each set is written into a new directory beside its own, which then takes the old one's place: a writer that fails
leaves the old files as they were. CI (.github/workflows/ci.yml, job rust) caches the directories under a key of the
generators and the Python version, and runs this only when the key changes; tools/tests/test_fixtures.py holds the
cache's paths and key to this registry.
"""

from __future__ import annotations

import importlib
import os
import shutil
import tempfile
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


@dataclass(frozen=True)
class Fixture:
    directory: str  # the directory the tests read, from the repository's root
    writer: str  # "module:function": the function writes the set into the directory it is given

    def write(self, into: Path) -> None:
        module, function = self.writer.split(":")
        getattr(importlib.import_module(module), function)(into)

    def script(self) -> str:
        """The writer's source file, from the repository's root (part of CI's cache key)."""
        return self.writer.split(":")[0].replace(".", "/") + ".py"


FIXTURES = {
    "account": Fixture("crates/wq-core/tests/account-fixtures", "tools.diff.account_fixtures:write"),
    "core": Fixture("crates/wq-core/tests/fixtures", "tools.diff.core_fixtures:write"),
    "derive": Fixture("crates/wq-data/tests/fixtures", "tools.diff.derive_fixtures:write"),
    "evaluate": Fixture("crates/wq-core/tests/evaluate-fixtures", "tools.diff.evaluate_fixtures:write"),
    "frames": Fixture("crates/wq-core/tests/frames-fixtures", "tools.diff.frames_fixtures:write"),
    "kernels": Fixture("crates/wq-kernels/tests/fixtures", "tools.diff.kernel_fixtures:write"),
    "library": Fixture("crates/wq-service/tests/library-fixtures", "tools.diff.library_fixtures:write"),
    "merge": Fixture("crates/wq-data/tests/merge-fixtures", "tools.diff.merge_fixtures:write"),
    "panel": Fixture("crates/wq-core/tests/panel-fixtures", "tools.diff.panel_fixtures:write"),
    "rules": Fixture("crates/wq-rules/tests/fixtures", "tools.diff.rules_fixtures:write"),
    "section": Fixture("crates/wq-core/tests/section-fixtures", "tools.diff.section_fixtures:write"),
    "service": Fixture("crates/wq-service/tests/fixtures", "tools.diff.service_types:write_fixture"),
    "store": Fixture("crates/wq-store/tests/fixtures/demo-small", "tools.app_export.fixture:build"),
}


def replace(directory: Path, write: Callable[[Path], object]) -> None:
    """Write a set with write into a new directory beside directory, then put it in directory's place. If write fails,
    the new directory goes and directory stays as it was."""
    directory.parent.mkdir(parents=True, exist_ok=True)
    fresh = Path(tempfile.mkdtemp(prefix=f".{directory.name}-new-", dir=directory.parent))
    try:
        write(fresh)
    except BaseException:
        shutil.rmtree(fresh, ignore_errors=True)
        raise
    old = directory.with_name(f".{directory.name}-old-{os.getpid()}")
    if directory.exists():
        directory.rename(old)  # two renames: Windows will not rename a directory onto another
    try:
        fresh.rename(directory)
    except BaseException:
        if old.exists():
            old.rename(directory)
        shutil.rmtree(fresh, ignore_errors=True)
        raise
    shutil.rmtree(old, ignore_errors=True)
