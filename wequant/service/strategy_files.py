"""Strategy files (S4.10): strategies exported as one plain JSON file, a file's strategies previewed with their checks,
then the ones picked imported, all or none."""

from __future__ import annotations

import datetime as dt
from pathlib import Path

from pydantic import Field

from wequant.data.files import atomic_write
from wequant.service.base import Check, Context, ErrorDetail, Model, not_found
from wequant.service.code_read import CodeIssue
from wequant.service.details import usage
from wequant.service.outputs import SavedRef
from wequant.service.specs import Name
from wequant.service.strategies import Hash, Mode, saved_as
from wequant.service.strategy_file_read import Held, Kind, StrategyFile, check, read_file
from wequant.service.transfer import Exported, target
from wequant.storage.files import strategy_file, strategy_file_name
from wequant.strategy import SpecError
from wequant.strategy.library import Library, NotSaved, strategy_hash
from wequant.strategy.summary import sentence, summary

MAX_BYTES = 2 * 1024 * 1024  # a file's text, in UTF-8
MAX_STRATEGIES = 500
SHOWN = 5  # issues an item shows
SHANGHAI = dt.timezone(dt.timedelta(hours=8))


class ExportStrategyRequest(Model):
    """Saved strategies as one file: one strategy as itself, several (or with history) as an array of wrappers."""

    ids: list[str] = Field(min_length=1, max_length=MAX_STRATEGIES)
    """Saved strategy ids; one written twice is written once."""
    history: bool = False
    """Every saved version, not only the current one."""
    path: str | None = None
    """Where to write it; null: <home>/exports/<name>.json for one strategy, 策略-<date>.json for several."""


class StrategyFileText(Model):
    """A strategy file's text, as the file has it."""

    text: str
    file_name: str
    """Its name: a strategy the file leaves unnamed is named after it."""


class ImportItem(Model):
    """One strategy the file holds."""

    n: int
    """From 1, in the file's order; what an import picks."""
    name: str
    """The name it would be saved under: wanted_name, with " (2)" when a saved strategy or one before it has it."""
    wanted_name: str
    """The name the file gives it, or the one its file name gives."""
    mode: Mode
    versions: int
    """Its versions, history included."""
    ok: bool
    """No error in any version: it can be imported."""
    errors: int
    warnings: int
    issues: list[CodeIssue]
    """The first few, errors first, placed in the file's text."""
    strategy_hash: Hash | None
    """Of its current version; null when that has an error."""
    summary: str | None
    saved_as: list[SavedRef]
    """Saved versions with the same content."""
    source: str | None
    """The text of its current strategy object (the whole file for a file of one strategy); null when it is none."""


class ImportPreview(Check):
    """The strategies a file holds, each checked; ok when the file reads and every one can be imported."""

    kind: Kind | None
    """strategy (one), list (an array) or legacy (a round 2 .wqstrategy); null when the file has none."""
    issues: list[CodeIssue]
    """The file's own: its syntax, or nothing to import."""
    items: list[ImportItem]


class ImportPick(Model):
    """A strategy of the file to import."""

    n: int
    name: Name | None = None
    """null: its suggested name."""
    mode: Mode | None = None
    """null: the mode the file gives it."""


class StrategyImportRequest(StrategyFileText):
    """The file's strategies to save: all of them or none."""

    picks: list[ImportPick] | None = Field(default=None, min_length=1)
    """null: every strategy, under its suggested name and mode."""


class ImportedStrategy(Model):
    n: int
    id: str
    name: str
    mode: Mode
    versions: int


class StrategiesImported(Model):
    """The strategies saved, in the picks' order."""

    strategies: list[ImportedStrategy]


def strategy_export(request: ExportStrategyRequest, context: Context = Context()) -> Exported:
    """Write saved strategies to one plain JSON file."""
    library, ids = context.library(), list(dict.fromkeys(request.ids))
    names = []
    for k, id in enumerate(ids):
        try:
            names.append(library.entry(id).name)
        except (NotSaved, SpecError) as error:
            raise not_found("unknown_strategy", str(error), ["ids", k]) from None
    data = strategy_file(library, ids, request.history)
    path = target(context, request.path, strategy_file_name(names, request.history, _today(context)))
    atomic_write(path, data)
    return Exported(path=str(path), bytes=len(data))


def strategy_import_preview(request: StrategyFileText, context: Context = Context()) -> ImportPreview:
    """The strategies a file holds, each checked as code-check checks a text; nothing is saved."""
    found = _read(request, context)
    taken = {entry.name for entry in context.library().entries()}
    items = []
    for held in found.held:
        name = _free(held.wanted, taken)
        taken.add(name)
        items.append(_item(found, held, name, context.library()))
    ok = not found.issues and all(item.ok for item in items)
    return ImportPreview(ok=ok, kind=found.kind, issues=found.issues, items=items)


def strategy_import(request: StrategyImportRequest, context: Context = Context()) -> StrategiesImported:
    """Save the strategies picked, each under a new id; USAGE and nothing saved when any has an error."""
    found = _read(request, context)
    if found.issues:
        first = found.issues[0]
        message = f"the file has {len(found.issues)} error(s), nothing was imported; the first: {first.text}"
        raise usage([ErrorDetail(code="file_has_errors", message=message, loc=["text"], position=first.position)])
    picks = request.picks or [ImportPick(n=held.n) for held in found.held]
    chosen = _chosen(found, picks)
    library = context.library()
    taken, made, saved = {entry.name for entry in library.entries()}, [], []
    try:
        for pick, held in zip(picks, chosen, strict=True):
            name = _free(pick.name or held.wanted, taken)
            taken.add(name)
            made.append(library.new_id())
            saved.append(_save(library, found, held, made[-1], name, pick.mode or held.mode, pick.n))
    except BaseException:  # a write that failed half way: the strategies this import made go again
        for id in made:
            library.discard(id)
        raise
    return StrategiesImported(strategies=saved)


def _read(request: StrategyFileText, context: Context) -> StrategyFile:
    """The file's strategies, checked; USAGE when it is over the limits."""
    size = len(request.text.encode("utf-8"))
    if size > MAX_BYTES:
        message = f"the file has {size / 1024 / 1024:.1f} MB of text; at most {MAX_BYTES // 1024 // 1024} MB"
        raise usage([ErrorDetail(code="file_too_large", message=message, loc=["text"])])
    found = read_file(request.text, Path(request.file_name).stem or "策略")
    if len(found.held) > MAX_STRATEGIES:
        message = f"the file has {len(found.held)} strategies; at most {MAX_STRATEGIES}"
        raise usage([ErrorDetail(code="too_many_strategies", message=message, loc=["text"])])
    for held in found.held:
        check(found, held, context)
    return found


def _item(found: StrategyFile, held: Held, name: str, library: Library) -> ImportItem:
    current = held.readings[-1].strategy if held.ok else None
    found_hash = strategy_hash(current) if current is not None else None
    return ImportItem(
        n=held.n,
        name=name,
        wanted_name=held.wanted,
        mode=held.mode,
        versions=len(held.versions),
        ok=held.ok,
        errors=sum(f.level == "error" for f in held.issues),
        warnings=sum(f.level == "warning" for f in held.issues),
        issues=held.issues[:SHOWN],
        strategy_hash=found_hash,
        summary=current and sentence(summary(current)),
        saved_as=saved_as(library, found_hash) if found_hash else [],
        source=found.source(held),
    )


def _chosen(found: StrategyFile, picks: list[ImportPick]) -> list[Held]:
    """The strategies picked; USAGE naming each pick that is not in the file, picked twice or has an error."""
    problems, seen = [], set()
    for k, pick in enumerate(picks):
        if not 1 <= pick.n <= len(found.held):
            message = f"no strategy {pick.n} in the file, which has {len(found.held)}"
            problems.append(ErrorDetail(code="unknown_pick", message=message, loc=["picks", k, "n"]))
        elif pick.n in seen:
            message = f"strategy {pick.n} is picked twice"
            problems.append(ErrorDetail(code="pick_twice", message=message, loc=["picks", k, "n"]))
        elif not (held := found.held[pick.n - 1]).ok:
            errors = [f for f in held.issues if f.level == "error"]
            message = (
                f"strategy {pick.n} ({held.wanted}) has {len(errors)} error(s), nothing was imported;"
                f" the first: {errors[0].text}"
            )
            detail = ErrorDetail(code="pick_has_errors", message=message, loc=["picks", k], position=errors[0].position)
            problems.append(detail)
        seen.add(pick.n)
    if problems:
        raise usage(problems)
    return [found.held[pick.n - 1] for pick in picks]


def _save(
    library: Library, found: StrategyFile, held: Held, id: str, name: str, mode: Mode, n: int
) -> ImportedStrategy:
    """held's versions saved in order as the new strategy id named name."""
    for written, reading in zip(held.versions, held.readings, strict=True):
        code = found.code(held, written) if mode == "code" else None
        entry, _ = library.save(reading.strategy, id, name, written.note, code)
    return ImportedStrategy(n=n, id=id, name=name, mode=mode, versions=len(entry.versions))


def _free(wanted: str, taken: set[str]) -> str:
    """wanted, or wanted (2), (3)… while taken."""
    found, n = wanted, 1
    while found in taken:
        n += 1
        found = f"{wanted} ({n})"
    return found


def _today(context: Context) -> dt.date:
    now = dt.datetime.fromisoformat(context.clock()) if context.clock else dt.datetime.now(dt.UTC)
    return now.astimezone(SHANGHAI).date()
