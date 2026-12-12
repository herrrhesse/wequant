"""Offsets into a text as lines and columns an editor shows, columns in UTF-16 code units (a JS string's index + 1),
and a formula's places carried from its decoded text back to the JSON string literal it was written in."""

from __future__ import annotations

import re
from bisect import bisect_right

BREAK = re.compile(r"\r\n|\r|\n")
TOKEN = 80  # a place longer than this many characters has no token: the editor underlines it, it is not quoted
ASTRAL = re.compile("[\U00010000-\U0010ffff]")


def utf16(text: str) -> int:
    """text's length in UTF-16 code units."""
    return len(text) + len(ASTRAL.findall(text)) if ASTRAL.search(text) else len(text)


class Lines:
    """A text's lines: offsets as (line, column), both from 1, \\r\\n, \\r and \\n each one break."""

    def __init__(self, text: str) -> None:
        self.text = text
        self.starts = [0, *(m.end() for m in BREAK.finditer(text))]
        self.astral = ASTRAL.search(text) is not None

    def at(self, offset: int) -> tuple[int, int]:
        """The line and column of offset."""
        line = bisect_right(self.starts, offset)
        start = self.starts[line - 1]
        return line, (utf16(self.text[start:offset]) if self.astral else offset - start) + 1

    def position(self, start: int, end: int) -> dict:
        """line, col, end_line, end_col (just after the last character) and token of text[start:end]."""
        (line, col), (end_line, end_col) = self.at(start), self.at(end)
        token = self.text[start:end] if 0 < end - start <= TOKEN else None
        return {"line": line, "col": col, "end_line": end_line, "end_col": end_col, "token": token}


def decoded_offsets(text: str, start: int, end: int) -> list[int]:
    """For the string literal text[start:end] (quotes included): the offset in text where each character of its value
    starts, then the closing quote's offset."""
    found, i = [], start + 1
    while i < end - 1:
        found.append(i)
        if text[i] != "\\":
            i += 1
        elif text[i + 1] != "u":
            i += 2
        elif re.fullmatch(r"\\u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}", text[i : i + 12]):
            i += 12  # a surrogate pair: one character
        else:
            i += 6
    return [*found, end - 1]


def formula_offsets(formula: str, position: dict) -> tuple[int, int]:
    """The offsets in formula's text of a place inside it (its lines split at \\n, columns in UTF-16 units)."""
    starts = [0, *(m.end() for m in re.finditer("\n", formula))]

    def offset(line: int, col: int) -> int:
        at = starts[min(line, len(starts)) - 1]
        units = col - 1
        while units > 0 and at < len(formula) and formula[at] != "\n":
            units -= 2 if ord(formula[at]) > 0xFFFF else 1
            at += 1
        return at

    return offset(position["line"], position["col"]), offset(position["end_line"], position["end_col"])
