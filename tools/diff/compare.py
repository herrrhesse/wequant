"""Two JSON values compared as the differential tests need: object keys in any order, floats by their bits (NaN equal
to NaN), and int, float and bool never taken for one another."""

from __future__ import annotations

import math
import struct


def differences(python, rust, at: str = "$") -> list[str]:
    """Where rust differs from python, one line per difference, located by its JSON path."""
    if type(python) is not type(rust):
        return [f"{at}: {_kind(python)} {_short(python)} != {_kind(rust)} {_short(rust)}"]
    if isinstance(python, dict):
        found = [f"{at}.{k}: only in Python" for k in python.keys() - rust.keys()]
        found += [f"{at}.{k}: only in Rust" for k in rust.keys() - python.keys()]
        for key in sorted(python.keys() & rust.keys()):
            found += differences(python[key], rust[key], f"{at}.{key}")
        return sorted(found)
    if isinstance(python, list):
        found = [] if len(python) == len(rust) else [f"{at}: {len(python)} items != {len(rust)} items"]
        for i, (a, b) in enumerate(zip(python, rust, strict=False)):
            found += differences(a, b, f"{at}[{i}]")
        return found
    if isinstance(python, float):
        return [] if _same_float(python, rust) else [f"{at}: {python!r} != {rust!r} (bits differ)"]
    return [] if python == rust else [f"{at}: {_short(python)} != {_short(rust)}"]


def _same_float(a: float, b: float) -> bool:
    return (math.isnan(a) and math.isnan(b)) or struct.pack("<d", a) == struct.pack("<d", b)


def _kind(value) -> str:
    return type(value).__name__


def _short(value) -> str:
    text = repr(value)
    return text if len(text) <= 80 else text[:77] + "..."
