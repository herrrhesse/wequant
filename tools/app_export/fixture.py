"""What the generators of the Rust crates' fixtures share: the fixed values their exports record, so that the same code
writes the same bytes on every system and at every commit, the files of an export a fixture keeps, and the digest a
matrix is compared by."""

from __future__ import annotations

import hashlib
import shutil
from pathlib import Path

import numpy as np

REPO = Path(__file__).resolve().parents[2]
STAMP = "2026-01-01T00:00:00+00:00"  # the version's created_at
STAMPED = "fixture"  # every code_version the version file records
KEPT = ("manifest.json", "versions", "axis", "grid", "meta", "issues", "trading_days.json")  # not .lock, tmp, readers


def keep(app: Path, into: Path) -> None:
    """Copy what a fixture keeps of the data exported to app into a new directory."""
    into.mkdir(parents=True)
    for name in KEPT:
        source = app / name
        if source.is_dir():
            shutil.copytree(source, into / name)
        elif source.exists():
            shutil.copy2(source, into / name)


def digest(values, dtype: str) -> str:
    """sha256 of the cells, column by column, as little-endian float64 ("<f8") or int64 ("<i8")."""
    return hashlib.sha256(np.asarray(values).astype(dtype).ravel(order="F").tobytes()).hexdigest()
