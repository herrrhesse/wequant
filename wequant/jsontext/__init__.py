"""Strategy code (S4.9): strict JSON text read with the place of every key and value, and the slips people make pasting
it from a chat named one by one; places as the lines and UTF-16 columns an editor shows."""

from wequant.jsontext.places import Lines, decoded_offsets, formula_offsets, utf16
from wequant.jsontext.syntax import MAX_CODE, Parsed, Place, Slip, parse

__all__ = ["MAX_CODE", "Lines", "Parsed", "Place", "Slip", "decoded_offsets", "formula_offsets", "parse", "utf16"]
