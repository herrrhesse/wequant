"""tools.fixtures: a set is replaced whole or not at all, the service set is the same bytes on every run, and CI's
cache holds every registered set under a key of everything a generator imports."""

import re

import pytest

from tools.fixtures import FIXTURES, REPO, replace

CI = REPO / ".github" / "workflows" / "ci.yml"


def _write(files: dict[str, str]):
    def write(into):
        for name, text in files.items():
            (into / name).write_text(text, encoding="utf-8")

    return write


def test_a_set_is_replaced_whole(tmp_path):
    target = tmp_path / "fixtures"
    replace(target, _write({"a.json": "1", "stale.json": "2"}))
    replace(target, _write({"a.json": "3"}))
    assert {p.name: p.read_text() for p in target.iterdir()} == {"a.json": "3"}
    assert [p.name for p in tmp_path.iterdir()] == ["fixtures"]


def test_a_writer_that_fails_leaves_the_old_set(tmp_path):
    target = tmp_path / "fixtures"
    replace(target, _write({"a.json": "1"}))

    def broken(into):
        (into / "a.json").write_text("half", encoding="utf-8")
        raise RuntimeError("the writer broke")

    with pytest.raises(RuntimeError, match="the writer broke"):
        replace(target, broken)
    assert {p.name: p.read_text() for p in target.iterdir()} == {"a.json": "1"}
    assert [p.name for p in tmp_path.iterdir()] == ["fixtures"]


def test_the_service_set_is_the_same_bytes_twice(tmp_path):
    from tools.diff.service_types import write_fixture

    first, second = write_fixture(tmp_path / "a"), write_fixture(tmp_path / "b")
    assert [p.read_bytes() for p in first] == [p.read_bytes() for p in second]


def _cache() -> tuple[list[str], list[str]]:
    """The paths and the hashFiles patterns of the fixtures' cache step in CI."""
    text = CI.read_text(encoding="utf-8")
    step = text[text.index("id: fixtures") :]
    paths = re.search(r"path: \|\n((?:\s+\S+\n)+?)\s+key:", step).group(1).split()
    patterns = re.findall(r"'([^']+)'", re.search(r"key: .*hashFiles\(([^)]*)\)", step).group(1))
    return paths, patterns


def _covered(path: str, patterns: list[str]) -> bool:
    def fits(pattern: str) -> bool:
        return path == pattern or (pattern.endswith("/**") and path.startswith(pattern[:-2]))

    return any(map(fits, patterns)) and not any(fits(p[1:]) for p in patterns if p.startswith("!"))


def test_ci_caches_every_set_under_a_key_of_all_its_generators_import():
    """Whole folders, not files by name: a module a generator imports was once left out of the list."""
    paths, patterns = _cache()
    registered = sorted(f.directory for f in FIXTURES.values())
    assert sorted(paths) == registered, f"ci.yml caches {sorted(paths)}; tools.fixtures registers {registered}"
    for name, fixture in FIXTURES.items():
        assert (REPO / fixture.script()).is_file(), name
        assert _covered(fixture.script(), patterns), f"{fixture.script()} ({name}) is not in the cache key"
    left_out = {"!tools/desktop/**", "!tools/tests/**"}
    assert set(patterns) == {"uv.lock", "tools/**", "tests/**/*.py", "wequant/**"} | left_out


def test_nothing_in_the_cache_key_imports_what_the_key_leaves_out():
    imports = re.compile(r"^\s*(from tools import .*\b|(from|import) tools\.)(desktop|tests)\b", re.MULTILINE)
    left_out = (REPO / "tools" / "desktop", REPO / "tools" / "tests")
    files = [p for folder in ("tools", "tests", "wequant") for p in (REPO / folder).rglob("*.py")]
    found = [p for p in files if p.parent not in left_out and imports.search(p.read_text(encoding="utf-8"))]
    assert found == []
