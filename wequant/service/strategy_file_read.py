"""What a strategy file holds (S4.10): one strategy, an array of strategies and wrappers {name, strategy, mode, note,
history}, or a round 2 .wqstrategy. Every version is checked as strategy code-check checks a text (without the trial),
its issues placed in the file's text."""

from __future__ import annotations

import difflib
import json
from dataclasses import dataclass, field
from typing import Literal

from wequant.service.base import Context, TextPosition
from wequant.service.code import checked
from wequant.service.code_read import CodeIssue, Reading, in_order, issue, read_code, read_syntax
from wequant.service.code_texts import value_words
from wequant.service.strategies import Mode

Kind = Literal["strategy", "list", "legacy"]
WRAPPER = ("name", "mode", "note", "strategy", "history")  # a wrapper's keys, in the order an export writes them
OLD = ("note", "strategy")  # a history entry's keys


@dataclass
class Written:
    """One version where the file writes its strategy object; a round 2 file may carry the text it was saved as."""

    loc: tuple
    note: str | None = None
    code: str | None = None


@dataclass
class Held:
    """One strategy the file holds: its versions oldest first (none when it is no strategy), the name the file gives
    it, its mode and its wrapper's problems; whole when the file is this strategy alone, its text the code."""

    n: int
    wanted: str
    mode: Mode
    versions: list[Written]
    problems: list[CodeIssue] = field(default_factory=list)
    whole: bool = False
    readings: list[Reading] = field(default_factory=list)
    issues: list[CodeIssue] = field(default_factory=list)
    """Every problem and every version's issue, placed in the file, errors first."""

    @property
    def ok(self) -> bool:
        return bool(self.versions) and not any(found.level == "error" for found in self.issues)


@dataclass
class StrategyFile:
    """A file's text read: its kind, the strategies it holds and its own issues (syntax, nothing to import)."""

    text: str
    reading: Reading
    kind: Kind | None = None
    held: list[Held] = field(default_factory=list)
    issues: list[CodeIssue] = field(default_factory=list)

    def source(self, held: Held) -> str | None:
        """The text of held's current strategy object: the whole file for a strategy alone."""
        if not held.versions:
            return None
        return self.text if held.whole else self.text[slice(*self.reading.parsed.places[held.versions[-1].loc].value)]

    def code(self, held: Held, written: Written) -> str:
        """The text a version imported as code keeps: the file's for a strategy alone, a round 2 file's own, else its
        object indented by 2."""
        if held.whole:
            return self.text
        if written.code is not None:
            return written.code
        return json.dumps(_value(self.reading.parsed.value, written.loc), ensure_ascii=False, indent=2)


def read_file(text: str, stem: str) -> StrategyFile:
    """The strategies text holds, unchecked; stem names those the file leaves unnamed."""
    reading = read_syntax(text)
    found = StrategyFile(text, reading, issues=list(reading.issues))
    if reading.errors:
        return found
    value = reading.parsed.value
    if isinstance(value, dict) and "format" in value:
        found.kind, found.held = "legacy", [_legacy(reading, value, stem)]
    elif isinstance(value, dict):
        alone = Held(1, stem, "code", [Written(())], whole=True)
        found.kind, found.held = "strategy", [_wrapper(reading, value, (), 1, stem) if _wraps(value) else alone]
    elif isinstance(value, list) and value:
        found.kind, found.held = "list", [_item(reading, item, n + 1, stem) for n, item in enumerate(value)]
    else:
        found.issues.append(issue("error", "file", "no_strategies", {}, position=reading.at(())))
    return found


def check(found: StrategyFile, held: Held, context: Context) -> Held:
    """held with each version checked and every issue placed in the file."""
    places = found.reading.parsed.places
    for k, written in enumerate(held.versions):
        start, end = (0, len(found.text)) if held.whole else places[written.loc].value
        reading = checked(found.text[start:end], context)
        held.readings.append(reading)
        held.issues += [_moved(found.reading, start, f) for f in reading.issues]
        if written.code is not None and not _reads_as(written.code, reading):
            at = (*written.loc[:-1], "code")
            where = {"loc": at, "position": found.reading.at(at, "value")}
            held.issues.append(issue("error", "file", "code_differs", {"version": k + 1}, **where))
    held.issues = sorted(held.problems + held.issues, key=in_order)
    return held


def _item(reading: Reading, item: object, n: int, stem: str) -> Held:
    """The array's nth item: a wrapper, a strategy object, else no strategy."""
    wanted = f"{stem} #{n}"
    if not isinstance(item, dict):
        where = {"loc": (n - 1,), "position": reading.at((n - 1,))}
        params = {"n": n, "value": value_words(item)}
        return Held(n, wanted, "code", [], [issue("error", "file", "not_a_strategy", params, **where)])
    return (
        _wrapper(reading, item, (n - 1,), n, wanted) if _wraps(item) else Held(n, wanted, "code", [Written((n - 1,))])
    )


def _wrapper(reading: Reading, value: dict, loc: tuple, n: int, default: str) -> Held:
    """A wrapper {name, strategy, mode, note, history}: its versions, history first; each key written wrong a problem."""
    problems = _unknown(reading, value, loc, WRAPPER)
    name, mode, note = value.get("name"), value.get("mode", "code"), value.get("note")
    if "name" in value and not (isinstance(name, str) and name.strip()):
        problems.append(_bad(reading, (*loc, "name"), "name", "要是不空的文字"))
    if mode not in ("form", "code"):
        problems.append(_bad(reading, (*loc, "mode"), "mode", "只能是 form 或 code"))
    if note is not None and not isinstance(note, str):
        problems.append(_bad(reading, (*loc, "note"), "note", "要是文字"))
    history = value.get("history", [])
    if not isinstance(history, list):
        problems.append(_bad(reading, (*loc, "history"), "history", '要是数组：[{"note": …, "strategy": { }}, …]'))
    versions = []
    for k, old in enumerate(history if isinstance(history, list) else []):
        at = (*loc, "history", k)
        if not (isinstance(old, dict) and isinstance(old.get("strategy"), dict)):
            problems.append(_bad(reading, at, f"history 第 {k + 1} 项", '要写成 {"note": …, "strategy": { }}'))
            continue
        problems += _unknown(reading, old, at, OLD)
        versions.append(Written((*at, "strategy"), _text(old.get("note"))))
    versions.append(Written((*loc, "strategy"), _text(note)))
    wanted = name.strip() if isinstance(name, str) and name.strip() else default
    return Held(n, wanted, mode if mode in ("form", "code") else "code", versions, problems)


def _legacy(reading: Reading, value: dict, stem: str) -> Held:
    """A round 2 .wqstrategy {format, id, name, versions: [{note, strategy, code?}]}: written as code when its versions
    carry their text."""
    versions, problems = [], []
    found = value.get("versions")
    for k, old in enumerate(found if isinstance(found, list) else []):
        if not (isinstance(old, dict) and isinstance(old.get("strategy"), dict)):
            problems.append(
                _bad(reading, ("versions", k), f"versions 第 {k + 1} 项", "旧策略文件的版本要有 strategy 对象")
            )
            continue
        code = old.get("code") if isinstance(old.get("code"), str) else None
        versions.append(Written(("versions", k, "strategy"), _text(old.get("note")), code))
    if not versions and not problems:
        problems.append(_bad(reading, ("versions",), "versions", "旧策略文件里没有版本"))
    name = value.get("name")
    wanted = name if isinstance(name, str) and name.strip() else stem
    return Held(1, wanted, "code" if versions and versions[-1].code is not None else "form", versions, problems)


def _unknown(reading: Reading, value: dict, loc: tuple, keys: tuple) -> list[CodeIssue]:
    """The keys of value outside keys, each with the closest one."""
    found = []
    for key in value:
        if key not in keys:
            close = difflib.get_close_matches(key, keys, 1, 0.6)
            advice = f"不认识，是不是想写 {close[0]}？" if close else f"不认识；这里能写的是 {'、'.join(keys)}"
            found.append(_bad(reading, (*loc, key), key, advice, "key"))
    return found


def _bad(reading: Reading, loc: tuple, key: str, advice: str, part: str = "value") -> CodeIssue:
    params = {"key": key, "advice": advice}
    return issue("error", "file", "bad_wrapper", params, loc=loc, position=reading.at(loc, part))


def _wraps(value: dict) -> bool:
    """A wrapper has a strategy object; a strategy has no strategy field."""
    return isinstance(value.get("strategy"), dict)


def _reads_as(code: str, reading: Reading) -> bool:
    """A round 2 file's code text reads as the strategy its version holds."""
    strategy = read_code(code).strategy
    return strategy is not None and reading.strategy is not None and strategy.key == reading.strategy.key


def _moved(file: Reading, start: int, found: CodeIssue) -> CodeIssue:
    """found, read in the text from offset start of the file, placed in the file."""
    if found.position is None or start == 0:
        return found
    line, col = file.lines.at(start)
    p = found.position
    moved = TextPosition(
        line=p.line + line - 1,
        col=p.col + col - 1 if p.line == 1 else p.col,
        end_line=p.end_line + line - 1,
        end_col=p.end_col + col - 1 if p.end_line == 1 else p.end_col,
        token=p.token,
    )
    return found.model_copy(update={"position": moved})


def _value(value: object, loc: tuple) -> object:
    for part in loc:
        value = value[part]
    return value


def _text(value: object) -> str | None:
    return value if isinstance(value, str) and value else None
