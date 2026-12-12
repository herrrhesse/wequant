"""S4.9: a place inside a formula's text, carried back through the JSON string's escapes, lands on the same word in the
JSON text."""

import pytest

from wequant.jsontext import decoded_offsets, formula_offsets, parse


@pytest.mark.parametrize(
    ("literal", "place"),
    [
        (r'"A:=1;\nXG: CROS(A, 2);"', (2, 5, 2, 9)),
        (r'"{say \"hi\"} XG: CROS(C,1);"', (1, 16, 1, 20)),
        (r'"{a\\b} XG: CROS(C,1);"', (1, 11, 1, 15)),
        (r'"{\u4e2d} XG: CROS(C,1);"', (1, 9, 1, 13)),
        ('"{中文🚀} XG: CROS(C,1);"', (1, 12, 1, 16)),
        (r'"{\ud83d\ude80} XG: CROS(C,1);"', (1, 10, 1, 14)),
    ],
)
def test_a_word_inside_a_formula_lands_on_the_same_word_in_the_json_text(literal, place):
    text = '{"text": ' + literal + "}"
    parsed = parse(text)
    span = parsed.places[("text",)].value
    line, col, end_line, end_col = place
    start, end = formula_offsets(
        parsed.value["text"], {"line": line, "col": col, "end_line": end_line, "end_col": end_col}
    )
    offsets = decoded_offsets(text, *span)
    assert text[offsets[start] : offsets[end]] == "CROS"


def test_the_end_of_a_formula_is_its_closing_quote():
    text = r'{"text": "XG: C\n>"}'
    span = parse(text).places[("text",)].value
    offsets = decoded_offsets(text, *span)
    assert text[offsets[len("XG: C\n>")]] == '"'
