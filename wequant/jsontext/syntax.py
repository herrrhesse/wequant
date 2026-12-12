"""Strict JSON text (RFC 8259) read with the place of every key and value, and the slips people make when they paste
JSON from a chat named one by one: code fences, full-width punctuation, comments, trailing commas, single quotes,
Python's True and None, line breaks inside strings, duplicate keys.

A slip the reading can step over (it knows what was meant) is kept and the reading goes on, so that all of them are
reported at once; one it cannot ends the reading. Either way the text is refused: nothing is ever fixed silently.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field
from typing import NamedTuple

MAX_CODE = 200_000  # characters
MAX_DEPTH = 200  # nested objects and lists
Path = tuple[str | int, ...]
Span = tuple[int, int]  # offsets into the text, the end just after the last character

TOKEN = re.compile(  # blanks, then one token or nothing (a character only the slow path reads)
    r"[ \t\n\r]*(?:"
    r'(?P<string>"(?:[^"\\\x00-\x1f]|\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))*")'
    r"|(?P<number>-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)(?![0-9A-Za-z_.%])"
    r"|(?P<punct>[{}\[\]:,])"
    r"|(?P<word>(?:true|false|null)(?![\w$]))"
    r")?"
)
FENCE = re.compile(r"[ \t]*```[^\r\n]*")
LOOSE_NUMBER = re.compile(r"[+-]?(?:0[xX][0-9a-fA-F]+|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)%?")
WORD = re.compile(r"[^\W\d][\w$]*")
ESCAPES = {'"': '"', "\\": "\\", "/": "/", "b": "\b", "f": "\f", "n": "\n", "r": "\r", "t": "\t"}
WIDE = {"，": ",", "：": ":", "［": "[", "］": "]", "｛": "{", "｝": "}", "、": ","}
NEXT_KEY = re.compile(r'[ \t]*"[^"\r\n]*"[ \t]*[:：]')  # a line that starts with a key and its colon
WIDE_QUOTES = {"“": "”", "‘": "’"}  # an opening full-width quote and its closing one
SPACES = "\u3000\u00a0\u2002\u2003\u2009\ufeff"  # full-width, no-break and other wide spaces
LITERALS = {  # a word JSON lacks -> (the JSON it means, None when none; the value read on)
    **{w: ("true", True) for w in ("True", "TRUE")},
    **{w: ("false", False) for w in ("False", "FALSE")},
    **{w: ("null", None) for w in ("None", "NULL", "Null", "undefined", "nil")},
    **{w: (None, None) for w in ("NaN", "nan", "Infinity", "inf", "Inf")},
}


@dataclass(frozen=True)
class Slip:
    """A mistake in the text: its code, where it is, the words of its sentence (an offset into the text under "end",
    "opened" or "first") and the text that fixes it (None: no fix to offer)."""

    code: str
    span: Span
    params: dict = field(default_factory=dict)
    replacement: str | None = None


@dataclass(frozen=True)
class Place:
    """Where a value is, and its key when it is an object's member."""

    key: Span | None
    value: Span


@dataclass(frozen=True)
class Parsed:
    """The text read: its value (None when a slip ended the reading), each value's place by its path (keys and list
    indices, as pydantic locates) and the slips, in the text's order."""

    value: object
    places: dict[Path, Place]
    slips: tuple[Slip, ...]


class Token(NamedTuple):
    kind: str  # one of "{}[]:," as itself, "string", "number", "literal", "end", "stop"
    value: object
    span: Span


class _Stop(Exception):
    """A slip the reading cannot step over."""


def parse(text: str) -> Parsed:
    """text read as one JSON value, with every slip found up to the first that ends the reading."""
    if len(text) > MAX_CODE:
        return Parsed(None, {}, (Slip("code_too_long", (0, 0), {"n": len(text), "max": MAX_CODE}),))
    lexer = _Lexer(text)
    tokens = lexer.tokens()
    reader = _Reader(text, tokens, lexer.slips)
    value = reader.read()
    stop = reader.stopped
    slips = [s for s in reader.slips if stop is None or s.span[0] < stop or s is reader.last]
    slips.sort(key=lambda s: s.span)
    return Parsed(None if slips else value, reader.places, tuple(slips))


class _Lexer:
    """The text's tokens; slips it can step over are kept and read as what they mean."""

    def __init__(self, text: str) -> None:
        self.text, self.slips, self.found = text, [], []

    def tokens(self) -> list[Token]:
        text, at = self.text, 1 if self.text.startswith("\ufeff") else 0  # a byte order mark reads as nothing
        while at < len(text):
            match = TOKEN.match(text, at)
            try:
                at = self._token(match) if match.end() > at else self._slow(at)
            except _Stop as stop:
                self.found.append(Token("stop", None, stop.args[0].span))
                self.slips.append(stop.args[0])
                return self.found
        self.found.append(Token("end", None, (len(text), len(text))))
        return self.found

    def _token(self, match: re.Match) -> int:
        kind = match.lastgroup
        if kind is None:  # blanks only
            return match.end()
        span = match.span(kind)
        if kind == "string":
            raw = match.group(kind)
            self._add("string", json.loads(raw) if "\\" in raw else raw[1:-1], span)  # no escape: the text itself
        elif kind == "number":
            value = _number(match.group(kind))
            if value in (float("inf"), float("-inf")):
                self.slips.append(Slip("json_bad_number", span, {"number": match.group(kind), "fixed": None}))
            self._add("number", value, span)
        elif kind == "punct":
            self._add(match.group(kind), None, span)
        else:
            self._add("literal", {"true": True, "false": False, "null": None}[match.group(kind)], span)
        return span[1]

    def _add(self, kind: str, value: object, span: Span) -> None:
        self.found.append(Token(kind, value, span))

    def _slow(self, at: int) -> int:
        """The token or slip at a character the fast pattern does not take; the offset after it."""
        text, char = self.text, self.text[at]
        line_start = max(text.rfind("\n", 0, at), text.rfind("\r", 0, at)) + 1
        if char == "`" and not text[line_start:at].strip() and (fence := FENCE.match(text, line_start)):
            span = (at, len(fence.group().rstrip()) + line_start)
            self.slips.append(Slip("json_code_fence", span, {"fence": text[span[0] : span[1]]}, ""))
            return fence.end()
        if text.startswith("//", at) or text.startswith("/*", at):
            end = _line_end(text, at) if char == "/" and text[at + 1] == "/" else text.find("*/", at + 2)
            end = len(text) if end < 0 else end + (2 if text[at + 1] == "*" else 0)
            self.slips.append(Slip("json_comment", (at, end), {}, ""))
            return end
        if char in WIDE:
            self.slips.append(
                Slip("json_wide_punctuation", (at, at + 1), {"char": char, "ascii": WIDE[char]}, WIDE[char])
            )
            self._add(WIDE[char], None, (at, at + 1))
            return at + 1
        if char in SPACES:
            self.slips.append(Slip("json_wide_space", (at, at + 1), {"char": char}, " "))
            return at + 1
        if char == '"':
            return self._string(at)
        if char in WIDE_QUOTES or char in "”’'":
            return self._quoted(at)
        if (number := LOOSE_NUMBER.match(text, at)) and number.group() not in "+-":
            return self._loose_number(number)
        if char == "-" and (word := WORD.match(text, at + 1)) and word.group() in LITERALS:
            return self._word(word, at)
        if word := WORD.match(text, at):
            return self._word(word, at)
        raise _Stop(Slip("json_unexpected", (at, at + 1), {"char": char, "wanted": None}))

    def _string(self, at: int) -> int:
        """A double-quoted string with raw line breaks, control characters or bad escapes, each a slip."""
        text, value, i = self.text, [], at + 1
        while i < len(text):
            char = text[i]
            if char == '"':
                self._add("string", "".join(value), (at, i + 1))
                return i + 1
            if char == "\\":
                i = self._escape(i, value)
                continue
            if char in "\r\n":
                end = i + 2 if text.startswith("\r\n", i) else i + 1
                if NEXT_KEY.match(text, end):  # the next line starts a member: this string was never closed
                    raise _Stop(Slip("json_unclosed_string", (at, at + 1), {}))
                self.slips.append(Slip("json_raw_newline", (i, end), {}, "\\n"))
                value.append("\n")
                i = end
                continue
            if char < " ":
                fixed = {"\t": "\\t", "\b": "\\b", "\f": "\\f"}.get(char, f"\\u{ord(char):04x}")
                self.slips.append(Slip("json_control_char", (i, i + 1), {"code": ord(char)}, fixed))
            value.append(char)
            i += 1
        raise _Stop(Slip("json_unclosed_string", (at, at + 1), {}))

    def _escape(self, i: int, value: list[str]) -> int:
        """The escape at i appended to value; the offset after it."""
        text = self.text
        nxt = text[i + 1 : i + 2]
        if nxt in ESCAPES:
            value.append(ESCAPES[nxt])
            return i + 2
        if nxt == "u" and re.fullmatch(r"[0-9a-fA-F]{4}", text[i + 2 : i + 6]):
            value.append(chr(int(text[i + 2 : i + 6], 16)))
            return i + 6
        self.slips.append(Slip("json_bad_escape", (i, i + 1 + len(nxt)), {"escape": text[i : i + 2]}))
        value.append(nxt)
        return i + 1 + len(nxt)

    def _quoted(self, at: int) -> int:
        """A string in single or full-width quotes, read to its closing quote on the same line."""
        text, opening = self.text, self.text[at]
        closers = {"“": '”“"', "‘": "’‘'", "'": "'"}.get(opening, opening)
        end = next((i for i in range(at + 1, _line_end(text, at)) if text[i] in closers), None)
        if end is None:
            raise _Stop(Slip("json_unclosed_string", (at, at + 1), {}))
        content = text[at + 1 : end]
        if opening == "'":
            self.slips.append(Slip("json_single_quote", (at, end + 1), {}, json.dumps(content, ensure_ascii=False)))
        else:
            for i in (at, end):
                if text[i] != '"':
                    self.slips.append(Slip("json_wide_punctuation", (i, i + 1), {"char": text[i], "ascii": '"'}, '"'))
        self._add("string", content, (at, end + 1))
        return end + 1

    def _loose_number(self, number: re.Match) -> int:
        """A number JSON writes otherwise (.5, 01, +1, 0x10, 10%), read as what it means."""
        raw, span = number.group(), number.span()
        value = _loose(raw)
        if value is None or (raw != json.dumps(value) and not TOKEN.fullmatch(raw)):
            fixed = None if value is None else json.dumps(value)
            self.slips.append(Slip("json_bad_number", span, {"number": raw, "fixed": fixed}, fixed))
        self._add("number", value, span)
        return span[1]

    def _word(self, word: re.Match, at: int) -> int:
        """A word without quotes: a literal JSON spells otherwise, a key or a text that needs quotes."""
        text, name, end = self.text, word.group(), word.end()
        spelled = ("-" if at < word.start() else "") + name
        if name in LITERALS:
            fixed, value = LITERALS[name]
            self.slips.append(Slip("json_bad_literal", (at, end), {"word": spelled, "fixed": fixed}, fixed))
            self._add("literal", value, (at, end))
            return end
        after = len(text) - len(text[end:].lstrip(" \t"))
        code = "json_unquoted_key" if text[after : after + 1] in (":", "：") else "json_unquoted_text"
        self.slips.append(Slip(code, (at, end), {"word": name}, json.dumps(name, ensure_ascii=False)))
        self._add("string", name, (at, end))
        return end


class _Reader:
    """Values from tokens, with each value's place; slips it can step over are kept."""

    STARTS = ("{", "[", "string", "number", "literal")

    def __init__(self, text: str, tokens: list[Token], slips: list[Slip]) -> None:
        self.text, self.tokens, self.slips, self.at = text, tokens, slips, 0
        self.places: dict[Path, Place] = {}
        self.stopped: int | None = None
        self.last: Slip | None = slips[-1] if tokens[-1].kind == "stop" else None  # the slip that ended the reading

    def read(self) -> object:
        first = self.peek()
        if first.kind == "end":
            if not self.slips:
                self.slips.append(Slip("json_empty", (0, len(self.text)), {}))
            return None
        try:
            value = self.value((), None, 0)
            extra = self.peek()
            if extra.kind not in ("end", "stop"):
                self._stop("json_extra", extra.span, {"end": self.places[()].value[1]})
            return value
        except _Stop:
            return None

    def peek(self) -> Token:
        return self.tokens[self.at]

    def take(self) -> Token:
        token = self.tokens[self.at]
        if token.kind not in ("end", "stop"):
            self.at += 1
        return token

    def value(self, path: Path, key: Span | None, depth: int) -> object:
        token = self.take()
        if token.kind in ("{", "["):
            if depth >= MAX_DEPTH:
                self._stop("json_too_deep", token.span, {"max": MAX_DEPTH})
            found = self.object(token, path, depth) if token.kind == "{" else self.array(token, path, depth)
        elif token.kind in ("string", "number", "literal"):
            found, end = token.value, token.span[1]
        else:
            self._unexpected(token, "value")
        end = self.tokens[self.at - 1].span[1]
        self.places[path] = Place(key, (token.span[0], end))
        return found

    def object(self, opening: Token, path: Path, depth: int) -> dict:
        found: dict[str, object] = {}
        keys: dict[str, Span] = {}
        while True:
            token = self.peek()
            if token.kind == "}":
                self.take()
                return found
            if token.kind != "string":
                self._closing(opening, token, "key")
            self.take()
            name = token.value
            if name in keys:
                self.slips.append(Slip("json_duplicate_key", token.span, {"key": name, "first": keys[name][0]}))
            else:
                keys[name] = token.span
            if self.peek().kind == ":":
                self.take()
            elif self.peek().kind in self.STARTS:
                self.slips.append(Slip("json_missing_colon", token.span, {"key": name}))
            else:
                self._unexpected(self.peek(), "colon")
            found[name] = self.value((*path, name), token.span, depth + 1)
            if not self.separated(opening, "}"):
                return found

    def array(self, opening: Token, path: Path, depth: int) -> list:
        found: list[object] = []
        if self.peek().kind == "]":
            self.take()
            return found
        while True:
            if self.peek().kind not in self.STARTS:
                self._closing(opening, self.peek(), "value")
            found.append(self.value((*path, len(found)), None, depth + 1))
            if not self.separated(opening, "]"):
                return found

    def separated(self, opening: Token, closer: str) -> bool:
        """After a member or item: True when another follows, False once the closer is taken."""
        token = self.peek()
        if token.kind == ",":
            self.take()
            if self.peek().kind == closer:
                self.slips.append(Slip("json_trailing_comma", token.span, {}, ""))
                self.take()
                return False
            return True
        if token.kind == closer:
            self.take()
            return False
        if token.kind in self.STARTS:
            self.slips.append(Slip("json_missing_comma", token.span, {}))
            return True
        self._closing(opening, token, "comma")

    def _closing(self, opening: Token, token: Token, wanted: str) -> None:
        """Stop at a token that is not what an object or list goes on with: its end, the wrong bracket or else."""
        if token.kind == "end":
            closer = "}" if opening.kind == "{" else "]"
            self._stop("json_unclosed", opening.span, {"bracket": opening.kind, "closer": closer})
        if token.kind in ("}", "]"):
            closer = "}" if opening.kind == "{" else "]"
            params = {"bracket": opening.kind, "closer": closer, "found": token.kind, "opened": opening.span[0]}
            self._stop("json_mismatched", token.span, params, closer)
        self._unexpected(token, wanted)

    def _unexpected(self, token: Token, wanted: str) -> None:
        if token.kind == "stop":
            self.stopped = token.span[0]
            raise _Stop()
        if token.kind == "end":
            self._stop("json_unfinished", (len(self.text), len(self.text)), {"wanted": wanted})
        self._stop("json_unexpected", token.span, {"char": self.text[token.span[0] : token.span[1]], "wanted": wanted})

    def _stop(self, code: str, span: Span, params: dict, replacement: str | None = None) -> None:
        self.last = Slip(code, span, params, replacement)
        self.slips.append(self.last)
        self.stopped = span[0]
        raise _Stop()


def _line_end(text: str, at: int) -> int:
    ends = [i for i in (text.find("\n", at), text.find("\r", at)) if i >= 0]
    return min(ends) if ends else len(text)


def _number(raw: str) -> int | float:
    return float(raw) if any(c in raw for c in ".eE") else int(raw)


def _loose(raw: str) -> int | float | None:
    """What a loosely written number means; None when it means nothing."""
    percent = raw.endswith("%")
    body = raw.rstrip("%").lstrip("+")
    try:
        value = int(body, 16) if "x" in body.lower() else float(body)
    except ValueError:
        return None
    if percent:
        return value / 100
    return int(value) if value.is_integer() and not any(c in body for c in ".eE") else value
