"""The static layers of strategy code-check (S4.9): syntax, structure, formulas and rules, each issue placed in the text.

A strategy written as JSON text is read as strict JSON (wequant.jsontext), then as StrategySpec, its formulas compiled
each on its own, then by the core as a form is. Formulas are compiled even when the structure has errors; any other
error leaves the layers after it unchecked. strategy save reads code through here, without data.
"""

from __future__ import annotations

import difflib
import json
import re
from collections.abc import Iterator
from dataclasses import dataclass, field
from typing import Literal, get_args

from pydantic import ValidationError

from wequant.expr import ExprError
from wequant.expr.vocab import field_names
from wequant.formula import PERIODS, FormulaError, compile_formula
from wequant.jsontext import Lines, Parsed, Slip, decoded_offsets, formula_offsets, parse
from wequant.service.base import ErrorDetail, Model, TextPosition
from wequant.service.code_texts import (
    EXPRESSIONS,
    TYPE_WORDS,
    WRAPPERS,
    choices,
    choices_text,
    field_words,
    keys_at,
    names_at,
    place,
    value_words,
)
from wequant.service.details import OWN, PYDANTIC, usage
from wequant.service.hints import hint
from wequant.service.labels import ERROR_CODES, code_issue_text
from wequant.service.outputs import Params
from wequant.service.specs import StrategySpec
from wequant.strategy import SpecError, SpecErrors, Strategy

Layer = Literal["syntax", "structure", "rules", "formulas", "sanity", "trial"]  # as the page lists them
LAYERS: tuple[Layer, ...] = get_args(Layer)
IssueLayer = Literal["file", Layer]  # file: a strategy file's own shape, around its strategies (S4.10)
ROLES = {  # an expression's place -> the role its formula is compiled for
    "universe": "universe",
    "filters[].expr": "condition",
    "filters[].conditions[].expr": "condition",
    "factors[].expr": None,
    "formula": None,
    "sell.sell_when.expr": "sell",
    "sell.keep_when.expr": "keep",
}
RANGES = {  # a pydantic range error -> the rule in words, over its ctx
    "greater_than": "要大于 {gt}",
    "greater_than_equal": "至少为 {ge}",
    "less_than": "要小于 {lt}",
    "less_than_equal": "不能超过 {le}",
    "too_short": "至少要有 {min_length} 项",
    "too_long": "最多 {max_length} 项",
    "string_too_long": "最多 {max_length} 个字符",
}
WANTED = {  # what the reading wanted where it stopped -> in words
    "value": "一个值：数字、双引号括起来的文字、true、false、null、对象或列表",
    "key": "双引号括起来的字段名",
    "colon": "字段名后面的冒号 :",
    "comma": "逗号 , 或者结束的括号",
    None: "这个字符 JSON 不认：请删掉，或者写进双引号里",
}
SUGGESTION = re.compile(r"did you mean (\S+?)\?")  # a formula error's closest name
FORMULA_LIKE = re.compile(r"[()+\-*/<>=!&|,]|\b[A-Z][A-Z0-9_]*\b")  # brackets, operators, CLOSE or C: TDX


class CodeIssue(Model):
    """One issue, placed in the text."""

    level: Literal["error", "warning"]
    """An error keeps the code from being saved; a warning does not."""
    layer: IssueLayer
    code: str
    """labels.code_issues, else labels.error_codes or labels.formula_warnings."""
    text: str
    """Chinese: what is wrong and how to fix it, names and numbers filled in."""
    fix: str | None
    """One Chinese line of the change replacement makes; null: no simple change."""
    replacement: str | None
    """JSON text, escaped as needed, to put in place of the text at position; null: no automatic fix."""
    loc: list[str | int]
    """The JSON path, pydantic style; empty for the syntax and the strategy as a whole."""
    path: list[int]
    """Inside an expression written as a JSON list, as ErrorDetail.path."""
    position: TextPosition | None
    """Where in the text, columns in UTF-16 code units; null: the strategy as a whole."""
    formula_position: TextPosition | None
    """For a formula's issue: where inside the formula's text, as formula check gives it."""
    params: Params
    """The names and numbers of text."""


class LayerState(Model):
    """How one layer went."""

    layer: Layer
    state: Literal["ok", "errors", "warnings", "skipped"]
    """skipped: not checked, for an error before it (or trial false, or no data for the trial)."""


@dataclass
class Reading:
    """A text read through the layers: its issues, how each layer went and its strategy once no layer has an error."""

    text: str
    lines: Lines
    parsed: Parsed
    issues: list[CodeIssue] = field(default_factory=list)
    states: dict[str, str] = field(default_factory=dict)
    strategy: Strategy | None = None

    def add(self, layer: Layer, issues: list[CodeIssue]) -> None:
        self.issues += issues
        levels = {found.level for found in issues}
        self.states[layer] = "errors" if "error" in levels else "warnings" if levels else "ok"

    @property
    def errors(self) -> int:
        return sum(found.level == "error" for found in self.issues)

    def position(self, start: int, end: int) -> TextPosition:
        return TextPosition(**self.lines.position(start, end))

    def at(self, loc: tuple, part: Literal["whole", "key", "value"] = "whole") -> TextPosition | None:
        """Where loc is written: its key and value, its key or its value. For a loc not written, the key of the nearest
        ancestor written (the opening bracket of a list item); the outermost brace when none is."""
        for end in range(len(loc), 0, -1):
            found = self.parsed.places.get(tuple(loc[:end]))
            if found is None:
                continue
            if end < len(loc) or (part == "key" and found.key is None):
                return self.position(*found.key) if found.key else self.opening(loc[:end])
            start = found.key[0] if found.key and part != "value" else found.value[0]
            return self.position(start, found.key[1] if part == "key" else found.value[1])
        return self.opening(())

    def opening(self, loc: tuple) -> TextPosition | None:
        """The opening bracket of the object or list at loc, else of the nearest one written around it."""
        for end in range(len(loc), -1, -1):
            if (found := self.parsed.places.get(tuple(loc[:end]))) is not None:
                return self.position(found.value[0], found.value[0] + 1)
        return None


def read_syntax(text: str) -> Reading:
    """text through the syntax layer alone: its JSON value, and where each part of it is written."""
    reading = Reading(text, Lines(text), parse(text))
    reading.add("syntax", [_slip(reading, slip) for slip in reading.parsed.slips])
    return reading


def read_code(text: str) -> Reading:
    """text through the static layers syntax, structure, formulas and rules; its strategy when none has an error."""
    reading = read_syntax(text)
    if reading.errors:
        return reading
    value = reading.parsed.value
    spec, issues = _structure(reading, value)
    reading.add("structure", issues)
    formulas = _formulas(reading, value) if isinstance(value, dict) else []
    reading.add("formulas", formulas)
    if spec is None:
        return reading
    reported = {tuple(found.loc) for found in formulas if found.level == "error"}
    reading.strategy, rules, complete = _rules(reading, spec, reported)
    reading.add("rules", rules)
    if not rules and not complete:
        reading.states["rules"] = "skipped"
    if reading.errors:
        reading.strategy = None
    return reading


def code_strategy(text: str) -> Strategy:
    """The strategy text is written as (strategy save); USAGE code_has_errors at code otherwise."""
    reading = read_code(text)
    if reading.strategy is None:
        first = next(found for found in sorted(reading.issues, key=in_order) if found.level == "error")
        message = f"the code has {reading.errors} error(s), the first: {first.code} {first.text}"
        raise usage([ErrorDetail(code="code_has_errors", message=message, loc=["code"])])
    return reading.strategy


def issue(level: str, layer: IssueLayer, code: str, params: dict, **given) -> CodeIssue:
    """An issue; its text is the code's sentence over params unless given."""
    return CodeIssue(
        level=level,
        layer=layer,
        code=code,
        text=given.get("text") or code_issue_text(code, params),
        fix=given.get("fix"),
        replacement=given.get("replacement"),
        loc=list(given.get("loc", ())),
        path=list(given.get("path", ())),
        position=given.get("position"),
        formula_position=given.get("formula_position"),
        params=params,
    )


def _slip(reading: Reading, slip: Slip) -> CodeIssue:
    """A syntax slip as an error at its place, its offsets said as line numbers."""
    params, at = dict(slip.params), reading.lines.at
    for offset, line in (("end", "line"), ("opened", "line"), ("first", "first_line")):
        if offset in params:
            params[line] = at(params.pop(offset))[0]
    if slip.code in ("json_bad_literal", "json_bad_number", "json_unexpected"):
        params["advice"] = _advice(slip)
    if slip.code == "json_unfinished":
        params["wanted"] = WANTED[params["wanted"]]
    fix = None if slip.replacement is None else "删掉" if slip.replacement == "" else f"改成 {slip.replacement}"
    position = reading.position(*slip.span) if slip.code != "code_too_long" else None
    return issue("error", "syntax", slip.code, params, position=position, replacement=slip.replacement, fix=fix)


def _advice(slip: Slip) -> str:
    """How to write what the slip wrote."""
    fixed, params = slip.params.get("fixed"), slip.params
    if slip.code == "json_unexpected":
        return WANTED[params["wanted"]]
    if fixed is None:
        return (
            "JSON 没有 NaN 和无穷大：请写一个数，或者删掉这一项"
            if slip.code == "json_bad_literal"
            else ("请写成普通的十进制数，例如 0.5")
        )
    return f"比例要写成小数，写成 {fixed}" if str(params.get("number", "")).endswith("%") else f"写成 {fixed}"


def _structure(reading: Reading, value: object) -> tuple[StrategySpec | None, list[CodeIssue]]:
    """The value as StrategySpec, its fields, types, choices and ranges checked strictly (no value is ever coerced);
    else its errors."""
    if not isinstance(value, dict):
        params = {"value": value_words(value)}
        whole = reading.position(*reading.parsed.places[()].value)
        return None, [issue("error", "structure", "not_an_object", params, position=whole)]
    try:
        return StrategySpec.model_validate(value), []
    except ValidationError as error:
        return None, [_field_issue(reading, value, e) for e in error.errors()]


def _field_issue(reading: Reading, value: dict, error: dict) -> CodeIssue:
    """One pydantic error as an issue: an unknown key at the key, a missing one at its object, else at the value."""
    kind, loc, given = error["type"], tuple(error["loc"]), error.get("input")
    if kind == "extra_forbidden":
        return _unknown(reading, value, loc)
    code = PYDANTIC.get(kind, kind if kind in OWN else "wrong_type")
    words = hint({"code": code, "loc": list(loc), "message": error["msg"]})
    params = {"value": given} if given is None or isinstance(given, str | int | float) else {}
    where = {"loc": loc, "position": reading.at(loc, "value")}
    if kind == "missing":
        text = f"{_owner(loc)}缺少必填的 {field_words(loc)}"
        return issue(
            "error", "structure", code, {"key": loc[-1]}, text=text, loc=loc, position=reading.opening(loc[:-1])
        )
    if code == "not_a_choice":
        return _choice(loc, given, words, params, where)
    if kind in RANGES:
        rule = RANGES[kind].format(**error.get("ctx", {}))
        text = words or f"{field_words(loc)}{rule}，这里写的是 {_shown(given)}"
        return issue("error", "structure", code, params, text=text, **where)
    if kind in TYPE_WORDS:
        text = words or f"{field_words(loc)}要写成{TYPE_WORDS[kind]}，这里写的是{value_words(given)}"
        fixed = _converted(kind, given)
        fix = fixed and f"把 {_shown(given)} 改成 {fixed}"
        return issue("error", "structure", code, params, text=text, fix=fix, replacement=fixed, **where)
    text = words or f"{field_words(loc)}：{ERROR_CODES.get(code, ('', error['msg']))[1]}"
    return issue("error", "structure", code, params, text=text, **where)


def _unknown(reading: Reading, value: dict, loc: tuple) -> CodeIssue:
    """An unknown key at the key: the key that level has closest to it, or the one its Chinese name names."""
    key, parent, where = loc[-1], loc[:-1], {"loc": loc, "position": reading.at(loc, "key")}
    if not parent and key in WRAPPERS:
        return issue("error", "structure", "unknown_key", {"key": key}, text=WRAPPERS[key], **where)
    keys = keys_at(parent, _value_at(value, parent))
    named = names_at(parent, keys).get(key)
    close = named or next(iter(difflib.get_close_matches(key, keys, 1, 0.6)), None)
    params = {"key": key, "close": close}
    if close is None:
        text = f"不认识的字段 {key}：这一层能写的字段是 {'、'.join(keys)}"
        return issue("error", "structure", "unknown_key", params, text=text, **where)
    text = f"字段名要写英文：{key} 写成 {close}" if named else f"不认识的字段 {key}，是不是想写 {close}？"
    fix, replacement = f"把 {key} 改成 {close}", json.dumps(close)
    return issue("error", "structure", "unknown_key", params, text=text, fix=fix, replacement=replacement, **where)


def _choice(loc: tuple, given: object, words: str | None, params: dict, where: dict) -> CodeIssue:
    """A value outside its field's choices, with the closest choice."""
    options = list(choices(loc))
    close = difflib.get_close_matches(given, options, 1, 0.6) if isinstance(given, str) else []
    named = {name: code for code, (name, _) in choices(loc).items()}.get(given)
    better = named or (close[0] if close else None)
    text = words or f"{field_words(loc)}只能是 {choices_text(loc)}，这里写的是{value_words(given)}"
    if better is None:
        return issue("error", "structure", "not_a_choice", params, text=text, **where)
    fix, replacement = f"把 {_shown(given)} 改成 {json.dumps(better, ensure_ascii=False)}", json.dumps(better)
    params |= {"close": better}
    return issue("error", "structure", "not_a_choice", params, text=text, fix=fix, replacement=replacement, **where)


def _formulas(reading: Reading, value: dict) -> list[CodeIssue]:
    """Each formula object's text compiled on its own, its errors and warnings placed in the JSON text."""
    found = []
    for loc, form, role in formula_objects(value):
        text, period = form.get("text"), form.get("period", "day")
        if not isinstance(text, str) or period not in PERIODS or (*loc, "text") not in reading.parsed.places:
            continue  # the structure says why
        try:
            compiled = compile_formula(text, period, role)
        except FormulaError as error:
            found.append(_formula_issue(reading, loc, text, error, "error"))
        except ExprError as error:
            words = hint({"code": error.code, "loc": ["text"], "message": str(error)})
            text_words = words or ERROR_CODES.get(error.code, ("", str(error)))[1]
            found.append(issue("error", "formulas", error.code, {}, text=text_words, loc=loc, position=reading.at(loc)))
        else:
            found += [_formula_issue(reading, loc, text, w, "warning") for w in compiled.warnings]
    return found


def formula_objects(value: dict) -> Iterator[tuple[tuple, dict, str | None]]:
    """Each formula object in a strategy's JSON value: its loc, the object and the role its formula is compiled for."""

    def walk(node: object, loc: tuple) -> Iterator[tuple[tuple, dict, str | None]]:
        where = place(loc)
        if where in EXPRESSIONS and isinstance(node, dict):
            yield loc, node, ROLES[where]
        elif isinstance(node, dict):
            for key, item in node.items():
                yield from walk(item, (*loc, key))
        elif isinstance(node, list) and where in ("filters", "filters[].conditions", "factors"):
            for i, item in enumerate(node):
                yield from walk(item, (*loc, i))

    return walk(value, ())


def _formula_issue(reading: Reading, loc: tuple, formula: str, error: FormulaError, level: str) -> CodeIssue:
    """A formula's error or warning, its place inside the formula carried back through the string's escapes."""
    words = hint({"code": error.code, "loc": ["text"], "message": str(error)})
    words = words or ERROR_CODES.get(error.code, ("", str(error)))[1]
    literal, inner = reading.parsed.places[(*loc, "text")].value, error.position
    params = {"token": error.token} if error.token else {}
    meant = SUGGESTION.search(str(error))
    if meant and error.token:
        params["close"] = meant.group(1)
    if inner is None:
        return issue(level, "formulas", error.code, params, text=words, loc=loc, position=reading.position(*literal))
    offsets = decoded_offsets(reading.text, *literal)
    start, end = formula_offsets(formula, inner)
    span = (offsets[start], offsets[max(end, start)])
    if span[1] == span[0]:  # a place between characters (the formula's end): its next character
        span = (span[0], span[0] + 1)
    return issue(
        level,
        "formulas",
        error.code,
        params,
        text=words,
        loc=loc,
        position=reading.position(*span),
        formula_position=TextPosition(**inner),
        fix=meant and f"把 {error.token} 改成 {meant.group(1)}",
        replacement=meant and reading.text[span[0] : span[1]] == error.token and meant.group(1) or None,
    )


def _rules(reading: Reading, spec: StrategySpec, reported: set[tuple]) -> tuple[Strategy | None, list[CodeIssue], bool]:
    """The core's strategy, read as a form's is; else its errors other than the formulas', and whether its rules across
    fields ran."""
    try:
        return Strategy.from_form(spec.model_dump(mode="json")), [], True
    except (SpecError, SpecErrors) as error:
        errors = error.errors if isinstance(error, SpecErrors) else [error]
        complete = getattr(error, "complete", True)
        return None, [_rule_issue(reading, e) for e in errors if tuple(e.loc) not in reported], complete


def _rule_issue(reading: Reading, error: SpecError) -> CodeIssue:
    """A core error at the field (and the place in its expression) it is about; a field name's at its string."""
    written = _written(reading.parsed.value, (*error.loc, *error.path))
    position = reading.at((*error.loc, *error.path), "value" if error.path or isinstance(written, str) else "whole")
    where = {"loc": error.loc, "path": error.path, "position": position}
    if error.code == "unknown_field" and isinstance(written, str):
        return _unknown_field(written, bool(error.path), where)
    words = hint({"code": error.code, "loc": list(error.loc), "message": error.message})
    text = words or ERROR_CODES.get(error.code, ("", error.message))[1]
    return issue("error", "rules", error.code, {}, text=text, **where)


def _unknown_field(name: str, in_tree: bool, where: dict) -> CodeIssue:
    """A string that names no field: a formula written as a plain string, else the field closest to it."""
    if not in_tree and FORMULA_LIKE.search(name.partition("@")[0]):
        fixed = json.dumps({"text": name}, ensure_ascii=False)
        text = f"{name} 是公式，不是字段名：公式要写成公式对象 {fixed}"
        params = {"field": name, "formula": fixed}
        return issue(
            "error", "rules", "unknown_field", params, text=text, fix=f"改成 {fixed}", replacement=fixed, **where
        )
    names = {known.lower(): known for known in field_names()}
    close = next((names[m] for m in difflib.get_close_matches(name.lower(), names, 1, 0.6)), None)
    params = {"field": name, "close": close}
    if close is None:
        text = f'没有字段 {name}：这里的字符串只能是字段名，例如 close；公式要写成 {{"text": "…"}}'
        return issue("error", "rules", "unknown_field", params, text=text, **where)
    text, fix = f"没有字段 {name}，是不是想写 {close}？", f"把 {name} 改成 {close}"
    return issue("error", "rules", "unknown_field", params, text=text, fix=fix, replacement=json.dumps(close), **where)


def _written(value: object, loc: tuple) -> object:
    """What the JSON value has at loc; None where it has nothing."""
    try:
        return _value_at(value, loc)
    except (KeyError, IndexError, TypeError):
        return None


def _owner(loc: tuple) -> str:
    """The object a missing key belongs to, in words: 第 2 个筛选条件, 第 1 个因子."""
    if len(loc) >= 2 and isinstance(loc[-2], int):
        words = {"filters": "个筛选条件", "conditions": "个组里的条件", "factors": "个因子"}.get(loc[-3], "项")
        return f"第 {loc[-2] + 1} {words}"
    return "" if len(loc) < 2 else f"{field_words(loc[:-1])} "


def _converted(kind: str, given: object) -> str | None:
    """The JSON a value of the wrong type was probably meant as: "5" for 5, 5.0 for 5, "true" for true."""
    if isinstance(given, str):
        text = given.strip()
        if kind in ("int_type", "int_from_float") and text.lstrip("-").isdigit():
            return str(int(text))
        if kind == "float_type" and re.fullmatch(r"-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?", text):
            return text
        if kind == "bool_type" and text.lower() in ("true", "false"):
            return text.lower()
    if kind in ("int_type", "int_from_float") and isinstance(given, float) and given.is_integer():
        return str(int(given))
    return None


def _shown(value: object) -> str:
    return json.dumps(value, ensure_ascii=False) if not isinstance(value, dict | list) else value_words(value)


def _value_at(value: object, loc: tuple) -> object:
    for part in loc:
        value = value[part]
    return value


def in_order(found: CodeIssue) -> tuple:
    """Errors first, then warnings; each in the text's order, those without a position last."""
    at = found.position
    return (found.level != "error", at is None, (at.line, at.col) if at else (0, 0))
