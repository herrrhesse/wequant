"""Fixtures for wq-core's expressions and formulas: forms, formula texts and trees, hand-picked and drawn from a fixed
seed, with what wequant.expr and wequant.formula answer for each, and the Python text rules the answers quote by (repr,
re's \\s and \\d, difflib). The Rust tests compare every answer exactly. Nothing in them is market data. They are
generated, not committed (D20): run uv run python -m tools.fixtures core before cargo test.

A Python value is a flat list of tokens in pre-order, so a form of any depth reads without nesting: None, a bool and a
str are themselves, an int is {"int": digits}, a float {"float": repr}, a list {"list": n} then its n items, a dict
{"dict": n} then n keys each followed by its value.
"""

from __future__ import annotations

import json
import random
import re
import sys
import unicodedata
from pathlib import Path

from wequant.expr import ExprError, LookAheadError, from_form
from wequant.expr.lookback import fields, lookback, periods
from wequant.expr.vocab import DESCRIPTIVE, FAMILIES, FIELDS, FUTURE, OPERATORS, PERIODS, PLANNED
from wequant.formula import FormulaError, compile_formula, format_formula
from wequant.formula.names import (
    DRAWING,
    FAMILY_FUNCTIONS,
    FIELD_NAMES,
    FUNCTIONS,
    FUTURE_NAMES,
    INDICATORS,
    INTERNAL,
    NO_DATA,
    PERIOD_FUNCTIONS,
    UNSUPPORTED,
    known,
)
from wequant.service.formula_vocab import EXAMPLES

SEED = 20261213
ROLES = (None, "condition", "factor", "universe", "formula", "sell", "keep")


def write(out: Path) -> list[Path]:
    """The fixture files under out (made if missing)."""
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(SEED)
    documents = {
        "python_text.json": _python_text(rng),
        "forms.json": [_form_case(form) for form in _forms(rng)],
        "formulas.json": [_formula_case(*case) for case in _formulas(rng)],
        "difflib.json": _difflib(rng),
    }
    documents["format.json"] = _format_cases(documents["forms.json"], documents["formulas.json"])
    from tools.diff.strategy_fixtures import documents as strategy_documents  # it reads this module's helpers

    documents |= strategy_documents(random.Random(SEED))
    written = []
    for name, document in documents.items():
        path = out / name
        path.write_text(json.dumps(document, ensure_ascii=False, indent=0) + "\n", encoding="utf-8")
        written.append(path)
    return written


def encode(value: object) -> list:
    """A Python value as its tokens."""
    tokens, todo = [], [value]
    while todo:
        value = todo.pop()
        if value is None or isinstance(value, bool | str):
            tokens.append(value)
        elif isinstance(value, int):
            tokens.append({"int": str(value)})
        elif isinstance(value, float):
            tokens.append({"float": repr(value)})
        elif isinstance(value, list | tuple):
            tokens.append({"list": len(value)})
            todo.extend(reversed(value))
        elif isinstance(value, dict):
            tokens.append({"dict": len(value)})
            todo.extend(item for pair in reversed(value.items()) for item in reversed(pair))
        else:
            raise TypeError(f"no JSON for {value!r}")
    return tokens


# ------------------------------------------------------------ Python's text rules


def _ranges(pred) -> list[list[int]]:
    found, start = [], None
    for cp in range(0x110000):
        if pred(chr(cp)):
            start = cp if start is None else start
        elif start is not None:
            found.append([start, cp - 1])
            start = None
    return found + ([[start, 0x10FFFF]] if start is not None else [])


def _python_text(rng: random.Random) -> dict:
    alphabet = "aZ09 '\"\\\t\n\r\x00\x07\x1c\x7f\x85\xa0\xad؀ 　﻿퟿\U0001f600\U000e0001中文"
    strings = ["", "'", '"', "'\"", "it's", 'say "hi"'] + [
        "".join(rng.choice(alphabet + chr(rng.randrange(0x30000))) for _ in range(rng.randrange(1, 12)))
        for _ in range(500)
    ]
    strings = [s for s in strings if not any(0xD800 <= ord(c) <= 0xDFFF for c in s)]
    return {
        "unicode": unicodedata.unidata_version,
        "not_printable": _ranges(lambda c: not c.isprintable()),
        "spaces": _ranges(lambda c: re.fullmatch(r"\s", c) is not None),
        "digits": _ranges(lambda c: re.fullmatch(r"\d", c) is not None),
        "repr": [[s, repr(s)] for s in strings],
    }


# ------------------------------------------------------------ forms


def _form_case(form: object) -> dict:
    case: dict = {"form": encode(form)}
    try:
        expr = from_form(form)
    except ExprError as error:
        case["error"] = {
            "code": error.code,
            "message": str(error),
            "arg": error.arg,
            "path": list(error.path),
            "look_ahead": isinstance(error, LookAheadError),
        }
        return case
    reach = lookback(expr)
    case["expr"] = {
        "key": expr.key,
        "kind": expr.kind,
        "size": expr.size,
        "depth": expr.depth,
        "repr": repr(expr),
        "form": encode(expr.form),
        "lookback": None if reach is None else str(reach),
        "periods": list(periods(expr)),
        "fields": sorted(fields(expr)),
    }
    return case


def _nested(depth: int, op: str = "ABS", leaf: object = "close") -> object:
    for _ in range(depth):
        leaf = [op, leaf]
    return leaf


def _forms(rng: random.Random) -> list[object]:
    """Hand-picked forms for each rule of tree.py, then random ones."""
    picked: list[object] = [
        "close", "adj_close", "board@main", "member@000300.SH", "member@399300.SZ", "exchange@XX", "status", "turn",
        "ZIG", "nope", "", "@", "board@", 5, 2.5, None, True, {}, {"a": [1, 2.5, None, True, "x\x01"]}, [], [1, "close"],
        ["CODES"], ["CODES", "600000.SH", "000001.SZ", "600000.SH"], ["CODES", "600000.sh"], ["CODES", 600000],
        ["CODES", ["x"]], ["MA", "close", 20], ["MA", "close", 0], ["MA", "close", -1], ["MA", "close", 2.0],
        ["MA", "close", True], ["MA", "close", 2**62], ["MA", "close", 2**62 + 1], ["MA", "close", 10**30],
        ["MA", "close", -(10**30)], ["MA", "close", {"a": 1}], ["MA", 5, 5], ["MA", "close"], ["MA", "close", 5, 5],
        ["SMA", "close", 5, 0], ["SMA", "close", 5, 6], ["SMA", "close", 5, 5], ["SMA", "close", 5, 1.0],
        ["SMA", "close", 5, 10**30], ["STD", "close", 1], ["STD", "close", 2], ["REF", "close", 0],
        ["ADD", "close", float("nan")], ["ADD", "close", float("inf")], ["ADD", "close", -0.0], ["ADD", "close", None],
        ["ADD", 1, 2], ["ADD", None, None], ["ADD", "close", 10**400], ["ADD", "close", 10**20], ["ADD", "close", 1e-7],
        ["ADD", "close", 1e16], ["ADD", "close", 0.1], ["GT", "close", "open"], ["NOT", "close"],
        ["NOT", ["MA", "close", 5]], ["NOT", "st"], ["AND", "st", "close"], ["IF", "st", None, None],
        ["IF", "st", "limit_up", 1], ["IF", "st", "limit_up", "limit_down"], ["IF", "st", "close", 1],
        ["REF", "st", 1], ["VALUEWHEN", "st", "limit_up"], ["CROSS", "close", 1], ["CROSS", "close", None],
        ["WEEK", "close"], ["WEEK", ["MA", "adj_close", 5]], ["WEEK", "st"], ["WEEK", ["CODES", "600000.SH"]],
        ["WEEK", ["MONTH", "close"]], ["WEEK", ["CS_RANK", "close"]], ["MONTH", ["ADD", "close", ["REF", "factor", 1]]],
        ["WEEK", 1], ["WEEK", "close", "open"], ["NOSUCH", "close"], ["NOSUCH", "badfield"], ["ZIG", "close"],
        ["CS_RANK", "close"], ["COUNT", "st", 0], ["COUNT", "close", 5], ["EVERY", "st", 0], ["HHV", "close", 0],
        ["CORR", "close", "open", 2], ["SLOPE", "close", 1], ["BETWEEN", "close", 1, 2], ["LN", "close"],
        ["MAX", "close", 1], ["DIV", "volume", 100.0], ["SUB", 0.0, "close"],
        _nested(255), _nested(256), _nested(257), _nested(300, "NOT", "st"),
        ["ADD", _nested(255), 1], ["ADD", 1, ["MA", _nested(250), 5]], ["MA", "close", ["MA", "close", 5]],
        ["MA", ["ZIG"], "x"], ["ADD", ["MA", "close", -1], "bad"],
    ]  # fmt: skip
    wide = "close"
    for _ in range(14):
        wide = ["ADD", wide, wide]  # 2^15 - 1 nodes expanded: too_large on the way
    picked += [wide]
    return picked + [_random_form(rng, rng.randrange(1, 7)) for _ in range(3000)]


def _random_form(rng: random.Random, depth: int) -> object:
    roll = rng.random()
    if depth <= 0 or roll < 0.15:
        return _random_field(rng)
    if roll < 0.18:
        return rng.choice([5, 2.5, None, True, {"k": 1}, [], [3], -0.0, 10**25, float("nan")])
    if roll < 0.22:
        return [
            "CODES",
            *rng.sample(["600000.SH", "000001.SZ", "830799.BJ", "600000", 7, "300750.SZ"], rng.randrange(4)),
        ]
    if roll < 0.27:
        return [rng.choice([*PERIODS, *PERIODS, "WEEKLY"]), _random_form(rng, depth - 1)]
    if roll < 0.30:
        return [rng.choice(["NOSUCH", *sorted(FUTURE)[:3], "add"]), _random_form(rng, depth - 1)]
    name = rng.choice(list(OPERATORS))
    args = [_random_arg(rng, role, depth) for role in OPERATORS[name].roles]
    if rng.random() < 0.05:
        args = args[:-1] if rng.random() < 0.5 else [*args, 1]
    return [name, *args]


def _random_arg(rng: random.Random, role: str, depth: int) -> object:
    if role in ("s", "c", "x") and rng.random() < 0.85:
        return _random_form(rng, depth - 1) if role != "x" or rng.random() < 0.7 else rng.choice([1.5, 0, -2, None])
    if role.startswith("n") or role == "w":
        return rng.choice([0, 1, 2, 3, 5, 20, 250, -1, 2.0, 2**62, 2**63, "close", None, True])
    return rng.choice([1.5, None, "close", ["NOT", "st"], True])


def _random_field(rng: random.Random) -> str:
    families = [f"{f}@{p}" for f, spec in FAMILIES.items() for p in spec.params]
    others = [*DESCRIPTIVE, *PLANNED, "board@xx", "nope", "ZIG", "CLOSE"]
    return rng.choice([*FIELDS, *FIELDS, *families, *others])


# ------------------------------------------------------------ formulas


def _formula_case(text: str, period: str, role: str | None) -> dict:
    case: dict = {"text": text, "period": period, "role": role}
    try:
        compiled = compile_formula(text, period, role)
    except RecursionError:
        case["recursion"] = True
        return case
    except (FormulaError, ExprError) as error:
        span = getattr(error, "span", None)
        case["error"] = {
            "located": isinstance(error, FormulaError),
            "code": error.code,
            "message": str(error),
            "span": None if span is None else [span.line, span.col, span.end_line, span.end_col],
            "token": getattr(error, "token", None),
        }
        return case
    case["compiled"] = {
        "key": compiled.expr.key,
        "kind": compiled.expr.kind,
        "output": compiled.output,
        "direct": list(compiled.direct),
        "variables": [
            {
                "name": v.name,
                "line": v.line,
                "kind": v.kind,
                "value": encode(v.value),
                "output": v.output,
                "used": v.used,
                "key": None if v.expr is None else v.expr.key,
            }
            for v in compiled.variables
        ],  # fmt: skip
        "warnings": [
            {
                "code": w.code,
                "message": str(w),
                "span": [w.span.line, w.span.col, w.span.end_line, w.span.end_col],
                "token": w.token,
            }
            for w in compiled.warnings
        ],  # fmt: skip
    }
    return case


def _formulas(rng: random.Random) -> list[tuple[str, str, str | None]]:
    """Hand-picked texts for each rule of syntax.py and compile.py, the vocab's examples, deep texts, random ones."""
    picked = [
        "C>1", "C", "c > ma(c, 5)", "NOT C", "NOT NOT C>1", "-C", "--C", "+C", "-5", "C>-5", "1+2", "1>2", "1/0", "1/-0",
        "C/0", "1e999", "C>1e999", "MA(C,1e300)", "MA(C,-1e30)", "MA(C,2.5)", "MA(C,1e999-1e999)", "MA(C,N)",
        "N:=5; MA(C,N)", "N:=C; MA(C,N)", "MA(C,'x')", "'abc'", "X: 5", "A:=1e999; B:=-0; C>A", "A:=-0; C>A",
        "NONAME0:=C; C>1; NONAME0", "A:=C; A:=O; A", "C:=O; C>1", "A:C>1; B:C<1", "A:=C;", ";", "", "   ", "{only}",
        "{open", "C>1 {comment} AND O>1", "C>1;\nO>1", "C>1\nO>1", "A:=C;\n  B:A>1;\n\n  B AND C>2",
        "C＞１", "C＞1；O＜2", "（C+O）／2", "C<>O", "C!=O", "C>O && O>H || L<C", "C>O AND", "(C>O", "C>O)", "C>O,",
        "XG: C>O, COLORRED, LINETHICK2, NODRAW", "XG: C>O, COLOR中文", "XG: C>O, LINETHICKX", "XG: C>O, 5", "XG: C>O,",
        "C>O, COLORRED", "C @ O", "C > 'x", "C > \"abc\"", "A:='abc'; C>1", "C > O; 'x'", "'x' + C", "C + 'x'",
        "1 + 'x'", "'x' > 1", "MEMBER('000300.SH')", "MEMBER('999999.SH')", "MEMBER(C)", "MEMBER()", "BOARD('star')",
        "EXCHANGE('BJ') AND C>1", "CODES('600000.SH', '000001.SZ')", "CODES('600000.SH', C)", "CODES()",
        "CODES('60000')", "WEEK(C)>MA(C,5)", "WEEK(MA(C,5))", "WEEK(ST)", "WEEK(WEEK(C))", "WEEK(C, O)", "WEEK()",
        "WEEK(CS_RANK(C))", "MONTH(C) > REF(MONTH(C), 1)", "STATUS", "TURN", "SUSPENDED>0", "ZIG(C,5)", "ZIG",
        "FINANCE(1)", "FINANCE", "MONTH", "DRAWTEXT(C>1, L, 'x')", "SQRT(C)", "MACD", "MACD(C)", "ADD(C, 1)", "ADD",
        "MA", "MA(C)", "MA(C, 5, 6)", "EXPMA(C, 12)", "IFF(C>O, C, O)", "CLOSEE > 1", "CLSE", "AMOUNTT", "X1 > 1",
        "AB", "A:=C; A(5)", "B:=A; A:=C; B", "SMA(C, 5, 6)", "SMA(C, 5, 2)", "REF(C, -1)", "COUNT(C, 5)",
        "COUNT(C>1, 0)", "EVERY(C>1, 3)", "CROSS(C, MA(C, 5))", "CROSS(MA(C,5), 10)", "BARSLAST(C>O)",
        "VALUEWHEN(C>O, C)", "IF(C>O, 1, 0)", "IF(C>O, C>1, O>1)", "IF(1, C, O)", "MAX(C, 1) > MIN(O, 2)",
        "ABS(C - O) / O > 0.05", "LN(C)", "BETWEEN(C, 1, 2)", "CS_RANK(C) > 0.5", "TS_RANK(C, 20)", "CORR(C, O, 20)",
        "C > 10 AND O > 10", "MA(C, 5) > 10", "REF(H, 1) < 3", "IF(ST, C, O) > 2", "VALUEWHEN(ST, C) >= 1.5",
        "C = 1", "C <> 2", "RAW_CLOSE > 10", "VOL > 1000", "V > 1", "RAW_VOLUME > 1", "AMO > 1", "LIST_DAYS > 60",
        "DELISTING", "LIMIT_UP", "FACTOR > 1", "ADJ_CLOSE > 1", "１２ > C", "C > ٣", "C > 1.", "C > .5", "C > 1.e2",
        "C > 1e", "C > 1e+", "C > 1E-2", "C > 1.5.2", "C　>\x1c1", "{\U0001f600} C > 1 @", "{\U0001f600\n} C @",
        "A := C; {😀😀}\nB := ?", "a:=c;A", "and := 1", "C > 1 and o > 1 or not h > 2", "NOT(C>1)", "NOT 1",
        "C > O > H", "-(C)", "-(1)", "- - 1", "C * -1", "C - -O", "(C)", "((((C))))", "C+", "*C", "C>", "MA(C,",
        "MA(C,5", "MA(C 5)", "MA(,5)", "A:", "A:=", ":=C", "A B", "C>1 C>2", "1 2",
    ]  # fmt: skip
    cases = [(text, "day", None) for text in picked]
    cases += [(text, period, role) for text in ("C>1", "C", "MA(C,5)", "ST", "VOL>1", "C>1 AND ST", "CS_RANK(C)")
              for period in ("week", "month") for role in (None, "condition")]  # fmt: skip
    cases += [(text, "day", role) for text in ("C>1", "C", "MA(C,5)") for role in ROLES]
    cases += [(text, period, role) for _, _, text, period, role, _ in EXAMPLES]
    cases += _deep_formulas()
    cases += _close_names()
    cases += [_random_formula(rng) for _ in range(4000)]
    cases += [_typed_formula(rng) for _ in range(3000)]
    return cases


def _deep_formulas() -> list[tuple[str, str, None]]:
    """Texts nesting near the limits: the tree's 256 levels, Python's recursion (about 494 here), the App's 500."""
    texts = []
    for depth in (100, 255, 256, 257, 300, 450, 600, 1000, 5000):
        texts += ["(" * depth + "C" + ")" * depth, "ABS(" * depth + "C" + ")" * depth, "-" * depth + "C"]
        texts += ["+".join(["C"] * depth), "+".join(["1"] * depth) + "+C", "C" + ">(C" * depth + ")" * depth]
        texts += ["NOT " * depth + "C>1", "C+" * depth + "ZZZ", "+".join(["C"] * depth) + ")"]
    texts += ["A:=" + "+".join(["C"] * 200) + "; B:=A+A; B"]
    texts += ["A:=C+C;B:=A+A;C1:=B+B;D:=C1+C1;E:=D+D;F:=E+E;G:=F+F;H1:=G+G;I:=H1+H1;J:=I+I;K:=J+J;L1:=K+K;M:=L1+L1;M"]
    return [(text, "day", None) for text in texts if len(text) <= 20_000]


def _close_names() -> list[tuple[str, str, None]]:
    """Unknown names at the edges of the suggestion (get_close_matches, cutoff 0.75), each after the names it is
    compared with. Autojunk counts only for a name of 200 characters or more, so the long ones define one as long."""
    c = "C" * 250
    pairs = [
        ("WXYQ", ["WXYZ"]),  # 2×3/8 = 0.75: the cutoff, suggested
        ("WXY", ["WXYZQ"]),  # 0.75 by real_quick_ratio, quick_ratio and ratio alike
        ("WXYZS", ["WXYZQR"]),  # 2×4/11 ≈ 0.727: under it, none
        ("WXYQ", ["WXYA", "WXYB"]),  # equal ratios: the greater name, wherever it is defined
        ("WXYQ", ["WXYB", "WXYA"]),
        ("WXYQ", ["AWXYQ", "WXYA"]),  # the higher ratio, though the smaller name
        (c, ["D" + c]),  # autojunk leaves C out: none (0.998 without it)
        (c, ["C" + c]),  # a match grows forward from the start over left-out characters: suggested
        ("C" * 199, ["D" + "C" * 199]),  # 199 characters: no autojunk, suggested
        ("C" * 200, ["D" + "C" * 200]),  # 200: none
        ("CLOSE" * 50, ["D" + "CLOSE" * 50]),  # every character 50 times: none
        ("X" * 200 + "CLOSE", ["Q" + "X" * 200 + "R" + "CLOSE"]),  # CLOSE alone matches: none
        ("X" * 200 + "CLOSE", ["Q" + "X" * 200 + "CLOSE"]),  # the match grows back over the X: suggested
        ("C" * 197 + "ZZZ", ["D" + "C" * 197 + "ZZZ"]),  # Z 3 times in 200 is kept: suggested
        ("C" * 196 + "ZZZZ", ["D" + "C" * 196 + "ZZZZ"]),  # 4 times is left out: none
    ]
    return [("".join(f"{name}:=C; " for name in names) + f"{word}>1", "day", None) for word, names in pairs]


_PIECES = [*FIELD_NAMES, *FUNCTIONS, "A", "B", "N", "XG", "zz", "Clse", "CLOSEE", "MAA", "EMAA", "VOLL", "中文"]
_FUNCS = [*FUNCTIONS, *FAMILY_FUNCTIONS, *PERIOD_FUNCTIONS, "CODES", "ABS", "MA", "REF", "IF"]
_ODD = [*sorted(FUTURE_NAMES), *NO_DATA, *DRAWING[:4], *UNSUPPORTED[:4], *INDICATORS[:4], *INTERNAL[:3], "NOSUCH"]


def _random_formula(rng: random.Random) -> tuple[str, str, str | None]:
    lines = []
    for i in range(rng.choice([1, 1, 2, 3, 4])):
        expr = _random_expr(rng, rng.randrange(1, 5))
        shape = rng.random()
        name = rng.choice(["A", "B", "N", "XG", "C", f"V{i}", "NONAME0", "MA"])
        if shape < 0.4:
            lines.append(f"{name}:={expr}")
        elif shape < 0.6:
            lines.append(f"{name}:{expr}" + rng.choice(["", ", COLORRED", ", NODRAW, LINETHICK3", ", 5"]))
        else:
            lines.append(expr)
    text = rng.choice([";", ";\n", "; ", "\n"]).join(lines) + rng.choice(["", ";", " {end}", "\n"])
    if rng.random() < 0.1:
        text = text.translate(str.maketrans("();,:=<>+-*/", "（）；，：＝＜＞＋－＊／"))
    if rng.random() < 0.15:
        text = text.lower()
    if rng.random() < 0.1 and text:
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(["@", "{", "'", "😀", "　", ")", "(", "", "?", "\n"]) + text[at + 1 :]
    period = rng.choice(["day"] * 6 + ["week", "month"])
    return text, period, rng.choice(ROLES)


def _random_expr(rng: random.Random, depth: int) -> str:
    roll = rng.random()
    if depth <= 0 or roll < 0.25:
        return rng.choice([rng.choice(_PIECES), str(rng.choice([0, 1, 2, 5, 20, 0.5, 1e-7, 1e16, 2.5])), "'x'",
                           "'600000.SH'", rng.choice(_ODD)])  # fmt: skip
    if roll < 0.35:
        return rng.choice(["NOT ", "-", "+"]) + _random_expr(rng, depth - 1)
    if roll < 0.6:
        op = rng.choice(["+", "-", "*", "/", ">", ">=", "<", "<=", "=", "<>", " AND ", " OR ", "&&", "||"])
        return _random_expr(rng, depth - 1) + op + _random_expr(rng, depth - 1)
    if roll < 0.7:
        return "(" + _random_expr(rng, depth - 1) + ")"
    name = rng.choice(_FUNCS + _ODD[:5])
    arity = rng.choice([0, 1, 1, 2, 2, 2, 3])
    args = [_random_expr(rng, depth - 1) if rng.random() < 0.8 else rng.choice(["5", "'000300.SH'", "'main'"])
            for _ in range(arity)]  # fmt: skip
    return f"{name}({', '.join(args)})"


def _typed_formula(rng: random.Random) -> tuple[str, str, str | None]:
    """A formula whose calls have their operators' arities and kinds, so most compile: variables, constants (named or
    folded), every function, and the warnings."""
    lines, names = [], {"num": [], "bool": [], "const": []}
    for i in range(rng.choice([0, 1, 1, 2, 3])):
        kind = rng.choice(["num", "bool", "const"])
        name = rng.choice(["A", "B", "N", "M", "X", "C", "MA"]) + str(i)
        text = str(rng.choice([1, 2, 5, 10, 20])) if kind == "const" else _typed(rng, kind, 3, names)
        lines.append(f"{name}:={text}")
        names[kind].append(name)
    kind = rng.choice(["num", "bool", "bool"])
    output = _typed(rng, kind, rng.randrange(1, 5), names)
    lines.append(rng.choice(["", "XG:", "OUT: "]) + output)
    period = rng.choice(["day"] * 5 + ["week", "month"])
    return ";\n".join(lines), period, rng.choice(ROLES)


_TYPED_FIELDS = {kind: [n for n, e in FIELD_NAMES.items() if e.kind == kind] for kind in ("num", "bool")}


def _typed(rng: random.Random, kind: str, depth: int, names: dict) -> str:
    """An expression of kind (num or bool) from the vocabulary."""
    if depth <= 0 or rng.random() < 0.2:
        pool = _TYPED_FIELDS[kind] + names[kind] * 3
        if kind == "num" and rng.random() < 0.3:
            return str(rng.choice([0, 1, 2.5, 10, 100, 1e-7, 1e16, -3])) if rng.random() < 0.5 else "1+2*3"
        if kind == "bool" and rng.random() < 0.2:
            return rng.choice(["MEMBER('000300.SH')", "BOARD('main')", "EXCHANGE('SZ')", "CODES('600000.SH')"])
        return rng.choice(pool)
    if kind == "bool" and rng.random() < 0.5:
        op = rng.choice([">", ">=", "<", "<=", "=", "<>", " AND ", " OR "])
        side = "bool" if op.strip() in ("AND", "OR") else "num"
        return f"({_typed(rng, side, depth - 1, names)}{op}{_typed(rng, side, depth - 1, names)})"
    if kind == "num" and rng.random() < 0.3:
        op = rng.choice(["+", "-", "*", "/"])
        return f"{_typed(rng, 'num', depth - 1, names)}{op}{_typed(rng, 'num', depth - 1, names)}"
    if rng.random() < 0.05:
        return f"{rng.choice(['WEEK', 'MONTH'])}({_typed(rng, kind, depth - 1, names)})"
    if rng.random() < 0.05:
        return ("NOT " if kind == "bool" else "-") + _typed(rng, kind, depth - 1, names)
    calls = [f for f, op in FUNCTIONS.items() if OPERATORS[op].result in (kind, "same")]
    name = rng.choice(calls)
    args = []
    for role in OPERATORS[FUNCTIONS[name]].roles:
        if role.startswith("n") or role == "w":
            args.append(rng.choice(["5", "20", "1", "0", "2", "N0", "M1"] + names["const"] * 3))
        else:
            args.append(_typed(rng, "bool" if role == "c" else kind if role == "x" else "num", depth - 1, names))
    return f"{name}({', '.join(args)})"


# ------------------------------------------------------------ trees as text, difflib


def _format_cases(forms: list[dict], formulas: list[dict]) -> list[dict]:
    """format_formula of every valid form and every compiled formula's tree."""
    keys = [c["expr"]["key"] for c in forms if "expr" in c] + [
        c["compiled"]["key"] for c in formulas if "compiled" in c
    ]
    keys += [
        json.dumps(form)
        for form in (["ADD", "close", None], ["MA", ["ADD", "close", None], 5], ["SUB", 0.0, "close"],
                     ["SUB", 0.0, 1.0], ["MUL", ["ADD", "close", 1.0], ["SUB", "close", 1.0]], ["ADD", "close", 1e15],
                     ["ADD", "close", 123456789012345.0], ["ADD", "close", -2.0], ["GT", "close", 1e-7],
                     ["NOT", ["NOT", "st"]], ["SUB", "close", ["SUB", "open", "high"]], ["CODES", "000001.SZ"])
    ]  # fmt: skip
    cases, seen = [], set()
    for key in keys:
        if key in seen:
            continue
        seen.add(key)
        try:
            expr = from_form(json.loads(key))
        except ExprError:
            continue
        try:
            text, period = format_formula(expr)
        except ValueError as error:
            cases.append({"form": encode(json.loads(key)), "error": str(error)})
            continue
        cases.append({"form": encode(json.loads(key)), "text": text, "period": period})
    return cases


def _difflib(rng: random.Random) -> list[dict]:
    import difflib

    names = known()
    letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789中"
    words = ["CLSE", "CLOSEE", "MAA", "EXPAM", "VOLL", "AMOUT", "LIMITUP", "MEMBR", "CROS", "AND", "X", "ABS"]
    words += ["".join(rng.choice(letters) for _ in range(rng.randrange(1, 12))) for _ in range(300)]
    for _ in range(200):
        word = list(rng.choice(names))
        for _ in range(rng.randrange(1, 3)):
            if not word:
                break
            at = rng.randrange(len(word))
            word[at : at + 1] = rng.choice([[], [rng.choice(letters)], [word[at], word[at]]])
        words.append("".join(word) or "Q")
    long = ["A" * 150 + "B" * 60, "AB" * 120, "".join(rng.choice("ABC") for _ in range(300))]
    cases = [{"word": w, "possibilities": names, "cutoff": 0.75} for w in words]
    cases += [
        {"word": w, "possibilities": [*long, "A" * 210, "ABC" * 70], "cutoff": c} for w in long for c in (0.5, 0.9)
    ]
    cases += [{"word": w, "possibilities": names, "cutoff": 0.6} for w in words[:100]]
    for case in cases:
        found = difflib.get_close_matches(case["word"], case["possibilities"], n=1, cutoff=case["cutoff"])
        case["match"] = found[0] if found else None
    return cases


if __name__ == "__main__":
    for path in write(Path(sys.argv[1])):
        print(path)
