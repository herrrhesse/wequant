"""tools.diff.derive_fixtures: the same bytes on every run."""

from pathlib import Path

from tools.diff.derive_fixtures import write


def _files(root: Path) -> dict[str, bytes]:
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in sorted(root.rglob("*")) if p.is_file()}


def test_the_set_is_the_same_bytes_twice(tmp_path):
    write(tmp_path / "a")
    write(tmp_path / "b")
    first, second = _files(tmp_path / "a"), _files(tmp_path / "b")
    assert first and first == second
