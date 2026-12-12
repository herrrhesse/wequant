"""Saved strategies (D16): each id's versions as write-once files <n>.json, indexed by its meta.json.

The version files are the truth. An index that disagrees with them is rebuilt in memory and written back only by save
or archive, which hold the id's lock. A strategy written as code (S4.9) keeps the user's text of each version, byte for
byte, in <n>.code.json beside it; its <n>.json is the canonical form as for any other, and what it hashes.
"""

from __future__ import annotations

import datetime as dt
import json
import re
import secrets
import shutil
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path

from wequant.canonical import digest, document
from wequant.data.files import atomic_write, read_bytes, read_text, utc_now
from wequant.data.store import exclusive
from wequant.strategy.errors import SpecError
from wequant.strategy.form import identity
from wequant.strategy.strategy import STRATEGY_VERSION, Strategy

FORMAT = 1  # bump when a version file or meta.json changes meaning
MODES = ("form", "code")  # how a strategy is edited: the form, or its JSON text (S4.9); never both for one id
ID = re.compile(r"[a-z0-9][a-z0-9-]{0,39}")
_VERSION_FILE = re.compile(r"[1-9][0-9]*\.json")


class NotSaved(LookupError):
    """No such saved strategy (code unknown_strategy) or version (unknown_version)."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


@dataclass(frozen=True)
class Version:
    """One saved version's index entry."""

    n: int
    strategy_hash: str
    saved_at: str  # UTC ISO 8601 to the second, with offset
    strategy_version: int | None  # STRATEGY_VERSION when saved; None: unknown, rebuilt from its file
    note: str | None


@dataclass(frozen=True)
class Entry:
    """A saved strategy's index; rebuilt counts the version entries that disagreed with the files."""

    id: str
    name: str
    created_at: str
    archived: bool
    versions: tuple[Version, ...]  # by n, never empty
    rebuilt: int = 0

    @property
    def current(self) -> Version:
        return self.versions[-1]

    def version(self, n: int | None = None) -> Version:
        """Version n (None: the current one); NotSaved if there is none."""
        if n is None:
            return self.current
        for version in self.versions:
            if version.n == n:
                return version
        raise NotSaved(
            "unknown_version", f"strategy {self.id} has no version {n}; it has {[v.n for v in self.versions]}"
        )


READ_TEXTS = {  # the English text of each read warning, filled from its params
    "strategy_version_changed": lambda p: (
        f"saved under STRATEGY_VERSION {p['saved']}, read under {p['current']}: its meaning may differ"
    ),
    "meta_rebuilt": lambda p: (
        f"meta.json disagreed with the version files on {p['versions']} versions; the files were read instead"
    ),
    "formula_recompiled": lambda p: (
        f"its formulas compile to other trees than when saved: the strategy now hashes {p['now']}, not {p['saved']}"
    ),
}


def read_warnings(entry: Entry, version: Version, strategy: Strategy | None = None) -> dict[str, tuple[str, dict]]:
    """code -> (text, params) of what reading this version, read as strategy, cannot vouch for."""
    found = {}
    if version.strategy_version not in (None, STRATEGY_VERSION):
        found["strategy_version_changed"] = {"saved": version.strategy_version, "current": STRATEGY_VERSION}
    if entry.rebuilt:
        found["meta_rebuilt"] = {"versions": entry.rebuilt}
    if strategy is not None and (now := strategy_hash(strategy)) != version.strategy_hash:
        found["formula_recompiled"] = {"saved": version.strategy_hash, "now": now}
    return {code: (READ_TEXTS[code](params), params) for code, params in found.items()}


def strategy_hash(strategy: Strategy) -> str:
    """digest(identity(strategy.form)): what saved versions and runs are matched by; a formula's tree counts, not its
    text (S4.1)."""
    return digest(identity(strategy.form))


def check_id(id: str) -> str:
    """id, or bad_ref unless it is a strategy id."""
    if not ID.fullmatch(id):
        raise SpecError(
            "bad_ref", ("id",), f"{id!r} is not a strategy id: a-z, 0-9 and -, 1 to 40, not starting with -"
        )
    return id


class Library:
    """The saved strategies under root ($WEQUANT_HOME/strategies)."""

    def __init__(self, root: Path, clock: Callable[[], str] | None = None) -> None:
        """clock stamps what save writes (tests, the demo home)."""
        self.root = Path(root)
        self.clock = clock or utc_now

    def entries(self) -> list[Entry]:
        """Every saved strategy, archived ones included, by id."""
        paths = sorted(self.root.iterdir()) if self.root.is_dir() else []
        return [entry for p in paths if ID.fullmatch(p.name) and (entry := self._read(p.name)) is not None]

    def entry(self, id: str) -> Entry:
        """The saved strategy id; NotSaved if there is none."""
        entry = self._read(check_id(id))
        if entry is None:
            raise NotSaved("unknown_strategy", f"no saved strategy {id!r}")
        return entry

    def load(self, id: str, n: int | None = None) -> tuple[Entry, Version, Strategy]:
        """Version n of id (None: the current one) with its strategy, its formulas compiled anew from their text;
        hash_mismatch if its file was changed (read_warnings tells a formula that now compiles to another tree)."""
        entry = self.entry(id)
        version = entry.version(n)
        form = json.loads(read_text(self._file(id, version.n)))
        if digest(identity(form)) != version.strategy_hash:
            message = f"{id}@{version.n} was changed after it was saved: its hash is no longer {version.strategy_hash}"
            raise SpecError("hash_mismatch", (), message)
        return entry, version, Strategy.from_form(form)

    def code(self, id: str, n: int) -> str | None:
        """The text version n of id was written as, byte for byte; None for a version saved from the form."""
        path = self._code_file(id, n)
        return read_bytes(path).decode("utf-8") if path.exists() else None

    def mode(self, id: str, n: int) -> str:
        """ "code" when version n of id was written as code, else "form"."""
        return "code" if self._code_file(id, n).exists() else "form"

    def saved_as(self, strategy_hash: str) -> list[tuple[str, int]]:
        """Every (id, n) saved with this content, archived strategies included."""
        return [(e.id, v.n) for e in self.entries() for v in e.versions if v.strategy_hash == strategy_hash]

    def save(
        self,
        strategy: Strategy,
        id: str | None = None,
        name: str | None = None,
        note: str | None = None,
        code: str | None = None,
    ) -> tuple[Entry, bool]:
        """strategy as the next version of id (None: a new id); no new version (False) when it equals the current one,
        formulas' text included: a version whose text alone differs has the hash of the one before (S4.1).

        code is the text a strategy written as code was saved from (S4.9), kept as written: a version whose code alone
        differs (blanks, the keys' order) is a new version with the same hash. A strategy's versions are all code or all
        form: mode_mismatch otherwise. name None keeps the name (the id for a new strategy); note is kept with a new
        version only.
        """
        id = check_id(id) if id is not None else self.new_id()
        (self.root / id).mkdir(parents=True, exist_ok=True)
        with exclusive(self.root / id / ".lock"):
            entry = self._read(id) or Entry(id, id, self.clock(), False, ())
            if entry.versions and (self.mode(id, entry.current.n) == "code") != (code is not None):
                raise SpecError("mode_mismatch", ("id",), _MISMATCH[code is not None].format(id=id))
            created = not entry.versions or read_text(self._file(id, entry.current.n)) != strategy.key + "\n"
            created = created or self.code(id, entry.current.n) != code
            if created:
                n = entry.current.n + 1 if entry.versions else 1
                path = self._file(id, n)
                if path.exists():
                    raise FileExistsError(f"{path} exists: something wrote it without holding {id}/.lock")
                if code is not None:
                    atomic_write(self._code_file(id, n), code.encode("utf-8"))
                atomic_write(path, strategy.key.encode() + b"\n")
                version = Version(n, strategy_hash(strategy), self.clock(), STRATEGY_VERSION, note)
                entry = replace(entry, versions=(*entry.versions, version))
            entry = replace(entry, name=name or entry.name, rebuilt=0)
            self._write(entry)
            return entry, created

    def discard(self, id: str) -> None:
        """Delete id and every version of it: only for a strategy an import made and could not finish."""
        shutil.rmtree(self.root / id, ignore_errors=True)

    def archive(self, id: str, restore: bool = False) -> Entry:
        """id with its archived flag set (or cleared when restore); the files are kept."""
        self.entry(id)  # NotSaved before a lock file is made for nothing
        with exclusive(self.root / id / ".lock"):
            entry = replace(self.entry(id), archived=not restore, rebuilt=0)
            self._write(entry)
            return entry

    def _read(self, id: str) -> Entry | None:
        """id's index, rebuilt where it disagrees with the version files; None without any version file."""
        directory = self.root / id
        files = {int(p.stem): p for p in directory.glob("*.json") if _VERSION_FILE.fullmatch(p.name)}
        if not files:
            return None
        meta = _meta(directory / "meta.json")
        indexed = {v["n"]: Version(**v) for v in meta["versions"]} if meta else {}
        versions = tuple(indexed[n] if n in indexed else _rebuilt(n, files[n]) for n in sorted(files))
        rebuilt = len(files.keys() ^ indexed.keys())
        if meta is None:
            return Entry(id, id, versions[0].saved_at, False, versions, rebuilt)
        return Entry(id, meta["name"], meta["created_at"], meta["archived"], versions, rebuilt)

    def _write(self, entry: Entry) -> None:
        versions = [vars(v) for v in entry.versions]
        meta = {"id": entry.id, "name": entry.name, "created_at": entry.created_at, "archived": entry.archived}
        atomic_write(self.root / entry.id / "meta.json", document({**meta, "format": FORMAT, "versions": versions}))

    def _file(self, id: str, n: int) -> Path:
        return self.root / id / f"{n}.json"

    def _code_file(self, id: str, n: int) -> Path:
        return self.root / id / f"{n}.code.json"

    def new_id(self) -> str:
        """An id no strategy has."""
        while (self.root / (id := f"s-{secrets.token_hex(4)}")).exists():
            pass
        return id


_MISMATCH = {  # written as code -> why it cannot be saved under a strategy of the other mode
    True: "{id} is a strategy saved from the form: code is saved as a new strategy",
    False: "{id} is a strategy written as code: it is saved from the code window only",
}


def _meta(path: Path) -> dict | None:
    """The index at path; None if it was never written."""
    if not path.exists():
        return None
    meta = json.loads(read_text(path))
    if meta.get("format") != FORMAT:
        raise ValueError(f"{path} has format {meta.get('format')}; this code reads format {FORMAT}")
    return meta


def _rebuilt(n: int, path: Path) -> Version:
    """The index entry of a version file meta.json does not list: saved_at its mtime, version and note unknown."""
    mtime = dt.datetime.fromtimestamp(path.stat().st_mtime, dt.UTC).isoformat(timespec="seconds")
    return Version(n, digest(identity(json.loads(read_text(path)))), mtime, None, None)
