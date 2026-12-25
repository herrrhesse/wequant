"""The App data format in Python (docs/app-format.md): the same bytes crates/wq-store writes, the same commit order,
locks and cleanup, and a reader for tests and measurements. numpy only; nothing here imports Rust."""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import os
import re
import secrets
import struct
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

import numpy as np

MAGIC = b"WQSTORE\0"
HEADER_FORMAT = 1  # the .bin header's format version
MANIFEST_FORMAT = 2  # manifest.json's; 2: marks (candidate, reliable), ruled_out and last_id
# A version's format, as wq-store's VERSION_FORMAT: versions/<id>.json and everything it lists (meta/securities repeats
# it). Any change to what a version holds takes the next number. 2: meta/securities gained list_days_bound; 3: the grid
# gained preclose_source; 4: meta/securities gained delisting; 5: the version file gained scope; 6: it gained name. No
# migration: formats 4 and 5 were the desktop App's before its release.
VERSION_FORMAT = 6
HEADER = 64
ENTRY = 32
KIND_GRID, KIND_TABLE = 1, 2
_HEADER = struct.Struct("<8sHBBIQQqQ16x")
DTYPES = {  # name: (header code, numpy dtype)
    "i8": (1, np.dtype("<i1")),
    "i16": (2, np.dtype("<i2")),
    "i32": (3, np.dtype("<i4")),
    "i64": (4, np.dtype("<i8")),
    "f64": (5, np.dtype("<f8")),
    "u32": (6, np.dtype("<u4")),
    "s16": (7, np.dtype("S16")),
}
NA_I32 = int(np.iinfo(np.int32).min)
NA_I64 = int(np.iinfo(np.int64).min)
EPOCH = np.datetime64("1970-01-01", "D")


@dataclass(frozen=True)
class Field:
    name: str
    dtype: str
    fill: float  # an int, or nan
    derived: bool = False


FIELDS = (
    Field("open", "i32", NA_I32),
    Field("high", "i32", NA_I32),
    Field("low", "i32", NA_I32),
    Field("close", "i32", NA_I32),
    Field("preclose", "i32", NA_I32),
    Field("preclose_source", "i8", -1),
    Field("volume", "i64", NA_I64),
    Field("amount", "f64", np.nan),
    Field("turn", "f64", np.nan),
    Field("tradestatus", "i8", -1),
    Field("st", "i8", -1),
    Field("status", "i8", 0, True),
    Field("list_days", "i16", 0, True),
    Field("delisting", "i16", 0, True),
    Field("limit_state", "i8", 0, True),
    Field("limit_up", "i32", NA_I32, True),
    Field("limit_down", "i32", NA_I32, True),
)
FIELD = {f.name: f for f in FIELDS}
TABLES = {
    "axis/calendar": (("date", "i32"),),
    "axis/codes": (("code", "s16"),),
    "meta/factors": (("col", "u32"), ("ex_date", "i32"), ("factor", "f64")),
    "meta/members": (("index", "s16"), ("code", "s16"), ("start", "i32"), ("end", "i32")),
    "meta/index_bars": (
        ("code", "s16"),
        ("date", "i32"),
        ("open", "i32"),
        ("high", "i32"),
        ("low", "i32"),
        ("close", "i32"),
        ("volume", "i64"),
        ("amount", "f64"),
    ),
}
SECURITIES, ISSUES = "meta/securities", "issues"
SECURITY_KEYS = (
    "code",
    "exchange",
    "board",
    "first_date",
    "last_date",
    "list_date",
    "delist_date",
    "name",
    "source",
    "delisting_days",
    "list_days_bound",
    "delisting",
)
DATA_DIRS = ("axis", "grid", "meta", "issues")


class Locked(RuntimeError):
    """Another writer holds the data directory's write lock."""


# ------------------------------------------------------------ bytes


def days(dates: np.ndarray) -> np.ndarray:
    """datetime64[D] as int32 days since 1970-01-01."""
    return (np.asarray(dates, dtype="datetime64[D]") - EPOCH).astype(np.int32)


def iso(day: int) -> str:
    return str(EPOCH + np.timedelta64(int(day), "D"))


def header(kind: int, dtype: int, rows: int, cols: int, start: int, payload: int) -> bytes:
    return _HEADER.pack(MAGIC, HEADER_FORMAT, kind, dtype, 0, rows, cols, start, payload)


def unpack_header(data: bytes) -> dict:
    magic, version, kind, dtype, _, rows, cols, start, payload = _HEADER.unpack_from(data)
    if magic != MAGIC or version != HEADER_FORMAT:
        raise ValueError(f"not a format {HEADER_FORMAT} file: magic {magic!r}, version {version}")
    return {"kind": kind, "dtype": dtype, "rows": rows, "cols": cols, "start": start, "payload": payload}


def grid_bytes(block: np.ndarray, dtype: str, start_day: int) -> bytes:
    """A grid block: block is (days, codes); stored column by column."""
    code, numpy_dtype = DTYPES[dtype]
    data = np.asarray(block, dtype=numpy_dtype).tobytes(order="F")
    rows, cols = block.shape
    return header(KIND_GRID, code, rows, cols, int(start_day), len(data)) + data


def _align8(n: int) -> int:
    return -(-n // 8) * 8


def table_bytes(role: str, columns: dict[str, np.ndarray]) -> bytes:
    """A table file of role, its columns in the role's order."""
    spec = TABLES[role]
    if tuple(columns) != tuple(name for name, _ in spec):
        raise ValueError(f"{role} has columns {tuple(columns)}, not {spec}")
    return columns_bytes(spec, columns)


def columns_bytes(spec: tuple[tuple[str, str], ...], columns: dict[str, np.ndarray]) -> bytes:
    """A table of the columns that spec names, each with its type."""
    rows = len(next(iter(columns.values())))
    at, offsets = HEADER + ENTRY * len(spec), []
    for _, dtype in spec:
        offsets.append(at)
        at = _align8(at + rows * DTYPES[dtype][1].itemsize)
    out = bytearray(at)
    out[:HEADER] = header(KIND_TABLE, 0, rows, len(spec), 0, at - HEADER)
    for i, ((name, dtype), offset) in enumerate(zip(spec, offsets)):
        values = np.asarray(columns[name], dtype=DTYPES[dtype][1])
        if len(values) != rows:
            raise ValueError(f"{name} has {len(values)} values, the table {rows} rows")
        entry = HEADER + i * ENTRY
        out[entry : entry + 16] = name.encode("ascii").ljust(16, b"\0")
        out[entry + 16] = DTYPES[dtype][0]
        out[entry + 24 : entry + 32] = struct.pack("<Q", offset)
        data = values.tobytes()
        out[offset : offset + len(data)] = data
    return bytes(out)


def codes_s16(codes) -> np.ndarray:
    out = np.asarray([c.encode("ascii") for c in codes], dtype="S16")
    if any(len(c) == 0 or len(c) > 16 for c in codes):
        raise ValueError("a code is empty or longer than 16 characters")
    return out


def year_ranges(calendar: np.ndarray) -> list[tuple[int, int, int]]:
    """(year, first row, end row) of each calendar year, in order."""
    years = (EPOCH + calendar.astype("timedelta64[D]")).astype("datetime64[Y]").astype(int) + 1970
    breaks = np.flatnonzero(np.diff(years)) + 1
    starts, ends = np.concatenate(([0], breaks)), np.concatenate((breaks, [len(calendar)]))
    return [(int(years[a]), int(a), int(b)) for a, b in zip(starts, ends) if b > a]


def _is_fill(block: np.ndarray, fill: float) -> np.ndarray:
    return np.isnan(block) if isinstance(fill, float) and np.isnan(fill) else block == fill


def width(block: np.ndarray, fill: float) -> int:
    """1 + the last column holding a value other than fill; 0 when none does."""
    used = np.flatnonzero(~_is_fill(block, fill).all(axis=0))
    return int(used[-1]) + 1 if used.size else 0


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ------------------------------------------------------------ files and locks


def _sync_dir(path: Path) -> None:
    if os.name != "nt":  # Windows cannot open folders for fsync and needs none
        fd = os.open(path, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def write_atomic(root: Path, path: Path, data: bytes) -> None:
    """Write to tmp/, fsync, rename over path, fsync path's folder."""
    tmp_dir = root / "tmp"
    tmp_dir.mkdir(parents=True, exist_ok=True)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = tmp_dir / f"{os.getpid()}-py-{secrets.token_hex(6)}.tmp"
    try:
        with open(tmp, "wb") as out:
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)
    _sync_dir(path.parent)


if os.name == "nt":
    import msvcrt

    _SPAN = 2**31 - 1  # overlaps the whole-file lock std::fs::File::lock takes on Windows

    def _try_lock(fd: int) -> bool:
        os.lseek(fd, 0, os.SEEK_SET)
        try:
            msvcrt.locking(fd, msvcrt.LK_NBLCK, _SPAN)
            return True
        except OSError:
            return False

    def _unlock(fd: int) -> None:
        os.lseek(fd, 0, os.SEEK_SET)
        msvcrt.locking(fd, msvcrt.LK_UNLCK, _SPAN)

else:
    import fcntl

    def _try_lock(fd: int) -> bool:  # flock, as std::fs::File::lock on Linux
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return True
        except OSError:
            return False

    def _unlock(fd: int) -> None:
        fcntl.flock(fd, fcntl.LOCK_UN)


@contextmanager
def exclusive(path: Path) -> Iterator[bool]:
    """Try the exclusive lock of path without waiting; yields whether it was taken."""
    path.parent.mkdir(parents=True, exist_ok=True)
    fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o644)
    try:
        taken = _try_lock(fd)
        try:
            yield taken
        finally:
            if taken:
                _unlock(fd)
    finally:
        os.close(fd)


# ------------------------------------------------------------ reading


def read_manifest(root: Path) -> dict | None:
    path = Path(root) / "manifest.json"
    if not path.exists():
        return None
    return _checked(path, json.loads(path.read_text("utf-8")), "manifest", MANIFEST_FORMAT)


def read_version(root: Path, version: int) -> dict:
    path = Path(root) / "versions" / f"{version}.json"
    return _checked(path, json.loads(path.read_text("utf-8")), "version file", VERSION_FORMAT)


def _checked(path: Path, doc: dict, what: str, expected: int) -> dict:
    """doc, refused by its format number when that is not expected (as wq-store's parse_format)."""
    found = doc.get("format")
    if found != expected:
        raise ValueError(f"{path}: {what} of format {found}, this reader reads format {expected}")
    return doc


def version_files(doc: dict) -> list[str]:
    return [e["path"] for e in doc["files"].values()] + [b["path"] for g in doc["grid"].values() for b in g["blocks"]]


def read_table(root: Path, doc: dict, role: str) -> dict[str, np.ndarray]:
    data = (Path(root) / doc["files"][role]["path"]).read_bytes()
    head = unpack_header(data)
    out = {}
    for i in range(head["cols"]):
        entry = data[HEADER + i * ENTRY : HEADER + (i + 1) * ENTRY]
        name = entry[:16].rstrip(b"\0").decode("ascii")
        dtype = next(np.dtype(d) for code, d in DTYPES.values() if code == entry[16])
        (offset,) = struct.unpack("<Q", entry[24:32])
        out[name] = np.frombuffer(data, dtype=dtype, count=head["rows"], offset=offset)
    return out


def read_codes(root: Path, doc: dict) -> list[str]:
    return [c.decode("ascii") for c in read_table(root, doc, "axis/codes")["code"]]


def read_grid(root: Path, doc: dict, name: str, rows: slice | None = None) -> np.ndarray:
    """The field over the calendar (or rows of it) for every code of the axis, (days, codes)."""
    field = FIELD[name]
    total, n = doc["calendar"]["days"], doc["codes"]
    rows = rows or slice(0, total)
    out = np.full((rows.stop - rows.start, n), field.fill, dtype=DTYPES[field.dtype][1])
    at = 0
    for block in doc["grid"][name]["blocks"]:
        r, c = block["rows"], block["cols"]
        lo, hi = max(rows.start, at), min(rows.stop, at + r)
        if lo < hi and c:
            data = np.memmap(Path(root) / block["path"], DTYPES[field.dtype][1], "r", HEADER, (c, r))
            out[lo - rows.start : hi - rows.start, :c] = data[:, lo - at : hi - at].T
        at += r
    return out


# ------------------------------------------------------------ version names


_NAME = re.compile(r"([0-9]{8})\.([1-9][0-9]*)")


def name_parts(name: str) -> tuple[str, int] | None:
    """A version name's day and number, as wq-store's name::parts; None when it is not YYYYMMDD.N."""
    found = _NAME.fullmatch(name)
    if found is None or int(found[2]) >= 2**32:
        return None
    try:
        dt.date.fromisoformat(found[1])
    except ValueError:
        return None
    return found[1], int(found[2])


def names(root: Path) -> list[str]:
    """The names of the versions on disk: the kept ones and those a reader still holds."""
    found = []
    for version in version_ids(root):
        try:
            found.append(read_version(root, version)["name"])
        except (OSError, ValueError):  # a version no longer kept: the clean-up reads every kept one
            pass
    return found


def new_name(day: str, taken: list[str], wanted: str | None = None, given: dict[str, int] | None = None) -> str:
    """wanted, the name the version has where it comes from, unless a version here has it or may have had it; else its
    day's (day's, without one) next number: one past the highest that taken, or given (a manifest's names), gives the
    day."""
    given = given or {}
    if wanted is not None:
        parts = name_parts(wanted)
        if parts is None:
            raise ValueError(f"{wanted!r} is no version name (YYYYMMDD.N)")
        if wanted not in taken and parts[1] > given.get(parts[0], 0):
            return wanted
        day = parts[0]
    numbers = [parts[1] for parts in map(name_parts, taken) if parts is not None and parts[0] == day]
    return f"{day}.{max([given.get(day, 0), *numbers]) + 1}"


def _remembered(root: Path, before: dict | None, after: dict) -> dict:
    """What a manifest says of versions gone, once after's current version, made from before's, is written (wq-store's
    Manifest::followed_by and roles::forget): the times the user went back that a kept version goes on from, and the
    highest number each day's names were given. A key without any is left out."""
    before, version, kept = before or {}, after["current"], set(_kept(after))
    rollbacks = []
    for rollback in before.get("rollbacks", []):
        versions = set(rollback["versions"])
        versions |= {version} if before["current"] in versions else set()
        if versions & kept:
            rollbacks.append(rollback | {"versions": sorted(versions & kept)})
    given = dict(before.get("names", {}))
    for day, number in filter(None, map(name_parts, names(root))):
        given[day] = max(number, given.get(day, 0))
    oldest = min(name_parts(read_version(root, v)["name"])[0] for v in kept)
    given = {day: given[day] for day in sorted(given) if day >= oldest}
    return ({"rollbacks": rollbacks} if rollbacks else {}) | {"names": given}


# ------------------------------------------------------------ writing


def in_use(root: Path) -> None:
    """Take away the mark of a copy (crates/wq-store's relocate), under the write lock: what is written from now on is
    never copied over."""
    (root / "relocating.json").unlink(missing_ok=True)


class Writer:
    """The single writer of an App data directory, as crates/wq-store's Writer: holds the write lock until commit or
    close, cleans up what an interrupted commit left, keeps the versions the manifest's roles name (current, previous,
    each marked one: candidate, reliable) only and carries the marks over. Moving the roles on (crates/wq-store's
    roles), rolling back and marking are wq-store's: the App moves them on when it next opens the directory."""

    def __init__(self, root: Path) -> None:
        self.root = Path(root)
        self.root.mkdir(parents=True, exist_ok=True)
        self._fd = os.open(self.root / ".lock", os.O_RDWR | os.O_CREAT, 0o644)
        if not _try_lock(self._fd):
            os.close(self._fd)
            raise Locked(f"{self.root / '.lock'} is held by another writer")
        try:  # a directory it cannot read (another format) is left as it is, unlocked
            self.manifest = read_manifest(self.root)
            self.base = read_version(self.root, self.manifest["current"]) if self.manifest else None
            in_use(self.root)
            collect(self.root, self.manifest)
        except BaseException:
            self.close()
            raise
        self.files: dict[str, dict] = {}
        self.grid: dict[str, dict] = {}
        self.calendar: np.ndarray | None = None
        self.codes: list[str] | None = None

    def __enter__(self) -> Writer:
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    def close(self) -> None:
        if self._fd is not None:
            _unlock(self._fd)
            os.close(self._fd)
            self._fd = None

    def base_codes(self) -> list[str]:
        return read_codes(self.root, self.base) if self.base else []

    def _store(self, rel: str, data: bytes) -> None:
        path = self.root / rel
        if not (path.exists() and path.stat().st_size == len(data)):
            write_atomic(self.root, path, data)

    def _put_file(self, role: str, data: bytes, rows: int | None) -> None:
        digest = sha256(data)
        rel = (
            f"issues/{digest}.jsonl" if role == ISSUES else f"{role}.{digest}.{'json' if role == SECURITIES else 'bin'}"
        )
        self._store(rel, data)
        self.files[role] = {"path": rel, "sha256": digest, "bytes": len(data)} | (
            {} if rows is None else {"rows": rows}
        )

    def put_table(self, role: str, columns: dict[str, np.ndarray]) -> None:
        self._put_file(role, table_bytes(role, columns), len(next(iter(columns.values()))))

    def put_calendar(self, calendar: np.ndarray) -> None:
        calendar = np.asarray(calendar, dtype=np.int32)
        if (np.diff(calendar) <= 0).any():
            raise ValueError("the calendar is not strictly ascending")
        self.put_table("axis/calendar", {"date": calendar})
        self.calendar = calendar

    def put_codes(self, codes: list[str]) -> None:
        old = self.base_codes()
        if codes[: len(old)] != old:
            raise ValueError("the code axis only grows: the base version's codes come first, in their columns")
        if len(set(codes)) != len(codes):
            raise ValueError("a code is twice on the axis")
        self.put_table("axis/codes", {"code": codes_s16(codes)})
        self.codes = list(codes)

    def put_securities(self, securities: list[dict | None]) -> None:
        if len(securities) != len(self.codes):
            raise ValueError(f"{len(securities)} securities for {len(self.codes)} codes")
        entries = [None if s is None else {k: s[k] for k in SECURITY_KEYS} for s in securities]
        doc = {"format": VERSION_FORMAT, "securities": entries}
        self._put_file(SECURITIES, json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode("utf-8"), None)

    def put_issues(self, lines: list[dict]) -> None:
        text = "".join(json.dumps(line, ensure_ascii=False, separators=(",", ":")) + "\n" for line in lines)
        self._put_file(ISSUES, text.encode("utf-8"), None)

    def put_field(self, name: str, grid: np.ndarray) -> None:
        """grid is (calendar days, axis codes) in the field's type; stored as one block per year, trimmed."""
        field = FIELD[name]
        if grid.shape != (len(self.calendar), len(self.codes)):
            raise ValueError(f"{name} is {grid.shape}, the calendar and axis {(len(self.calendar), len(self.codes))}")
        if grid.dtype != DTYPES[field.dtype][1]:
            raise ValueError(f"{name} is {grid.dtype}, not {field.dtype}")
        blocks = []
        for year, a, b in year_ranges(self.calendar):
            part = grid[a:b]
            part = part[:, : width(part, field.fill)]
            data = grid_bytes(part, field.dtype, int(self.calendar[a]))
            digest = sha256(data)
            rel = f"grid/{name}/{year}.{digest}.bin"
            self._store(rel, data)
            blocks.append(
                {
                    "year": year,
                    "start": iso(self.calendar[a]),
                    "rows": b - a,
                    "cols": part.shape[1],
                    "path": rel,
                    "sha256": digest,
                    "bytes": len(data),
                }
            )
        self.grid[name] = {"dtype": field.dtype, "blocks": blocks}

    def commit(
        self,
        reason: str,
        params: dict | None = None,
        source=None,
        derived=None,
        created_at: str | None = None,
        scope: dict | None = None,
        name: str | None = None,
    ) -> int:
        """Write versions/<id>.json, then manifest.json; drop the version no role keeps any more. scope is the version's
        scope key, as a WeQuant manifest's; None writes none (every stock from the first day). name is the name the version
        has where it comes from, kept unless a version here has it (new_name); None: named as wq-store names its own."""
        missing = [r for r in [*TABLES, SECURITIES, ISSUES] if r not in self.files] + [
            f.name for f in FIELDS if f.name not in self.grid
        ]
        if missing:
            raise ValueError(f"the version lacks {missing}")
        found = [*version_ids(self.root), *_kept(self.manifest), self.manifest["last_id"] if self.manifest else 0]
        version = max(found) + 1  # never a dropped version's id
        current = self.manifest["current"] if self.manifest else None
        created_at = created_at or dt.datetime.now(dt.UTC).isoformat(timespec="seconds")
        day = (iso(self.calendar[-1]) if len(self.calendar) else created_at[:10]).replace("-", "")
        doc = {
            "format": VERSION_FORMAT,
            "id": version,
            "name": new_name(day, names(self.root), name, (self.manifest or {}).get("names")),
            "parent": current,
            "created_at": created_at,
            "reason": {"code": reason, "params": params or {}},
            "source": source,
            "derived": derived,
            **({"scope": scope} if scope is not None else {}),
            "calendar": {
                "days": len(self.calendar),
                "first": iso(self.calendar[0]) if len(self.calendar) else None,
                "last": iso(self.calendar[-1]) if len(self.calendar) else None,
            },
            "codes": len(self.codes),
            "files": dict(sorted(self.files.items())),
            "grid": dict(sorted(self.grid.items())),
        }
        text = json.dumps(doc, indent=1, ensure_ascii=False).encode("utf-8") + b"\n"
        write_atomic(self.root, self.root / "versions" / f"{version}.json", text)
        marks = self.manifest["marks"] if self.manifest else {}
        manifest = {
            "format": MANIFEST_FORMAT,
            "current": version,
            "previous": current,
            "marks": marks,
            "ruled_out": self.manifest["ruled_out"] if self.manifest else [],
            "last_id": version,
        }
        manifest |= _remembered(self.root, self.manifest, manifest)
        write_atomic(self.root, self.root / "manifest.json", json.dumps(manifest, indent=1).encode("utf-8") + b"\n")
        self.manifest = manifest
        try:
            collect(self.root, manifest)
        except (OSError, ValueError):  # committed: what the clean-up could not remove, the next writer does
            pass
        return version


def _kept(manifest: dict | None) -> list[int]:
    """The versions the manifest's roles keep: current, previous and every marked one (a role this code does not know
    included)."""
    if manifest is None:
        return []
    found = [manifest["current"], manifest["previous"], *(m["version"] for m in manifest["marks"].values())]
    return sorted({v for v in found if v is not None})


def version_ids(root: Path) -> list[int]:
    return _ids(Path(root) / "versions", ".json")


def _ids(folder: Path, extension: str) -> list[int]:
    """The ids of the files <id><extension> in folder, named as WeQuant names them (7.json, not 07.json)."""
    found = (p.name.removesuffix(extension) for p in folder.glob(f"*{extension}")) if folder.is_dir() else ()
    return sorted(int(v) for v in found if re.fullmatch(r"0|[1-9][0-9]*", v))


DATA_FILE = re.compile(  # a data file as WeQuant names it, relative to the root (wq-store's clean::is_data_file)
    r"(axis/[^/]+\.[0-9a-f]{64}\.bin|grid/[^/]+/[^/]+\.[0-9a-f]{64}\.bin"
    r"|meta/[^/]+\.[0-9a-f]{64}\.(bin|json)|issues/[0-9a-f]{64}\.jsonl)"
)
TEMPORARY = re.compile(r"[0-9]+-(py-[0-9a-f]+|[0-9]+-[0-9]+)\.tmp")


def in_place(root: Path) -> None:
    """ValueError when manifest.json or a folder WeQuant writes to is a link, or when there are versions but no
    manifest.json to say which to keep: nothing may be written or cleaned up then (wq-store's clean::in_place)."""
    root = Path(root)
    for name in ["manifest.json", "versions", "checks", "readers", "tmp", *DATA_DIRS]:
        if (root / name).is_symlink() or os.path.isjunction(root / name):
            raise ValueError(f"{root / name} is a link: the data can be read, not written or cleaned up")
    if not (root / "manifest.json").exists() and version_ids(root):
        raise ValueError(f"{root} holds versions but no manifest.json to say which to keep")


@contextmanager
def writing(root: Path) -> Iterator[None]:
    """The write lock of an App data directory that is there already; ValueError for any other folder."""
    if read_manifest(root) is None:
        raise ValueError(f"{root} has no manifest.json")
    with exclusive(Path(root) / ".lock") as taken:
        if not taken:
            raise Locked(f"{Path(root) / '.lock'} is held by another writer")
        in_place(root)
        in_use(root)
        yield


def collect(root: Path, manifest: dict | None) -> dict:
    """Garbage collection under the write lock, as wq-store's: versions no role keeps go once no reader holds them
    (readers/<id>.lock), then data files no remaining version references, then tmp/, then check records (checks/<id>.json)
    of versions gone. Only files named as WeQuant names them go, and none when in_place refuses or a version that stays
    does not read."""
    root = Path(root)
    in_place(root)
    kept = _kept(manifest)
    referenced = {p for v in kept for p in version_files(read_version(root, v))}
    removed = {"versions": [], "files": [], "held": []}
    with _dropping(root, [v for v in version_ids(root) if v not in kept]) as (dropping, held):
        for version in held:
            removed["held"].append(version)
            referenced |= set(version_files(read_version(root, version)))
        for version in dropping:  # the version files first; one that cannot be deleted keeps its files
            files = _files_of(root, version)
            try:
                (root / "versions" / f"{version}.json").unlink(missing_ok=True)
                removed["versions"].append(version)
            except OSError:
                referenced |= files
        for folder in DATA_DIRS:
            for path in sorted((root / folder).rglob("*")) if (root / folder).is_dir() else []:
                rel = path.relative_to(root).as_posix()
                linked = path.parent.is_symlink() or os.path.isjunction(path.parent)
                if path.is_file() and not linked and DATA_FILE.fullmatch(rel) and rel not in referenced:
                    try:
                        path.unlink()
                        removed["files"].append(rel)
                    except OSError:  # Windows: still mapped by a reader; the next clean-up tries again
                        pass
        for path in (root / "tmp").glob("*") if (root / "tmp").is_dir() else []:
            if TEMPORARY.fullmatch(path.name):
                path.unlink(missing_ok=True)
    for version in removed["versions"]:
        (root / "readers" / f"{version}.lock").unlink(missing_ok=True)
    for version in _ids(root / "checks", ".json"):
        if version not in kept and version not in removed["held"]:
            try:
                (root / "checks" / f"{version}.json").unlink()
            except OSError:
                pass
    return removed


def _files_of(root: Path, version: int) -> set[str]:
    try:
        return set(version_files(read_version(root, version)))
    except (OSError, ValueError):
        return set()


@contextmanager
def _dropping(root: Path, versions: list[int]) -> Iterator[tuple[list[int], list[int]]]:
    """Hold the reader-lock files of the versions no reader holds; yields those and the held ones."""
    fds, dropping, held = [], [], []
    try:
        for version in versions:
            path = root / "readers" / f"{version}.lock"
            path.parent.mkdir(parents=True, exist_ok=True)
            fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o644)
            if _try_lock(fd):
                fds.append(fd)
                dropping.append(version)
            else:
                os.close(fd)
                held.append(version)
        yield dropping, held
    finally:
        for fd in fds:
            _unlock(fd)
            os.close(fd)
