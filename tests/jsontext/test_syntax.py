"""S4.9: strategy code is strict JSON; each slip people make pasting JSON from a chat is named at its place (lines from
1, columns in UTF-16 code units from 1, the end column just after the last character), never fixed silently."""

import pytest

from wequant.jsontext import Lines, parse


def slips(text):
    """(code, (line, col, end_line, end_col), replacement) of each slip."""
    lines = Lines(text)
    found = []
    for slip in parse(text).slips:
        at = lines.position(*slip.span)
        found.append((slip.code, (at["line"], at["col"], at["end_line"], at["end_col"]), slip.replacement))
    return found


@pytest.mark.parametrize(
    ("text", "slip"),
    [
        ('```json\n{"top_n": 5}', ("json_code_fence", (1, 1, 1, 8), "")),
        ('{"top_n"： 5}', ("json_wide_punctuation", (1, 9, 1, 10), ":")),
        ('{"top_n": 5，"every": 2}', ("json_wide_punctuation", (1, 12, 1, 13), ",")),
        ('{"top_n":\u30005}', ("json_wide_space", (1, 10, 1, 11), " ")),
        ('{\n  // ten\n  "top_n": 10\n}', ("json_comment", (2, 3, 2, 9), "")),
        ('{"top_n": 10, /* ten */ "every": 2}', ("json_comment", (1, 15, 1, 24), "")),
        ('{"top_n": 10,\n}', ("json_trailing_comma", (1, 13, 1, 14), "")),
        ("{'top_n': 10}", ("json_single_quote", (1, 2, 1, 9), '"top_n"')),
        ("{top_n: 10}", ("json_unquoted_key", (1, 2, 1, 7), '"top_n"')),
        ('{"period": week}', ("json_unquoted_text", (1, 12, 1, 16), '"week"')),
        ('{"enabled": True}', ("json_bad_literal", (1, 13, 1, 17), "true")),
        ('{"top_n": None}', ("json_bad_literal", (1, 11, 1, 15), "null")),
        ('{"band": NaN}', ("json_bad_literal", (1, 10, 1, 13), None)),
        ('{"top_n": 10 "every": 2}', ("json_missing_comma", (1, 14, 1, 21), None)),
        ('{"top_n" 10}', ("json_missing_colon", (1, 2, 1, 9), None)),
        ('{"text": "A:=1;\nXG: A;"}', ("json_raw_newline", (1, 16, 2, 1), "\\n")),
        ('{"text": "A\t"}', ("json_control_char", (1, 12, 1, 13), "\\t")),
        ('{"text": "C:\\d"}', ("json_bad_escape", (1, 13, 1, 15), None)),
        ('{"band": .5}', ("json_bad_number", (1, 10, 1, 12), "0.5")),
        ('{"stop_loss": 10%}', ("json_bad_number", (1, 15, 1, 18), "0.1")),
        ('{"top_n": 007}', ("json_bad_number", (1, 11, 1, 14), "7")),
        ('{"name": "a}', ("json_unclosed_string", (1, 10, 1, 11), None)),
        ('{"period": "week,\n  "top_n": 5}', ("json_unclosed_string", (1, 12, 1, 13), None)),
        ('{"filters": [\n  {"name": "a"}', ("json_unclosed", (1, 13, 1, 14), None)),
        ('{"filters": [1, 2}', ("json_mismatched", (1, 18, 1, 19), "]")),
        ('{"top_n": 10} {"every": 2}', ("json_extra", (1, 15, 1, 16), None)),
        ('{"top_n": ¥10}', ("json_unexpected", (1, 11, 1, 12), None)),
        ('{"top_n":', ("json_unfinished", (1, 10, 1, 10), None)),
        ('{"top_n": 10, "top_n": 20}', ("json_duplicate_key", (1, 15, 1, 22), None)),
        ("", ("json_empty", (1, 1, 1, 1), None)),
        ("  \n ", ("json_empty", (1, 1, 2, 2), None)),
    ],
)
def test_each_slip_is_named_at_its_place_with_the_text_that_fixes_it(text, slip):
    assert slips(text) == [slip]


def test_a_chat_s_code_block_is_refused_at_both_fences():
    text = '```json\n{"top_n": 5}\n```'
    assert [(code, place) for code, place, _ in slips(text)] == [
        ("json_code_fence", (1, 1, 1, 8)),
        ("json_code_fence", (3, 1, 3, 4)),
    ]


def test_slips_the_reading_steps_over_are_all_named_at_once():
    text = '{\n  "top_n"： 10，\n  “every”: 2,\n}'
    assert [(code, place[:2]) for code, place, _ in slips(text)] == [
        ("json_wide_punctuation", (2, 10)),
        ("json_wide_punctuation", (2, 14)),
        ("json_wide_punctuation", (3, 3)),
        ("json_wide_punctuation", (3, 9)),
        ("json_trailing_comma", (3, 13)),
    ]


def test_a_slip_that_ends_the_reading_is_the_last_one_named():
    text = '{"a": [1, 2}，"b"： 3}'
    assert [code for code, _, _ in slips(text)] == ["json_mismatched"]


def test_text_with_slips_has_no_value():
    assert parse('{"top_n": 10,}').value is None


def test_clean_text_reads_as_json_with_no_slips():
    parsed = parse('\ufeff{"top_n": 10, "filters": [{"name": "a", "enabled": false}], "band": 0.5e-1}')
    assert (parsed.value, parsed.slips) == (
        {"top_n": 10, "filters": [{"name": "a", "enabled": False}], "band": 0.05},
        (),
    )


def test_every_value_has_its_place_and_a_member_its_key_s():
    text = '{\n  "filters": [\n    {"name": "放量", "expr": ["GT", "volume", 5]}\n  ]\n}'
    parsed, lines = parse(text), Lines(text)

    def at(path, part):
        place = parsed.places[path]
        return text[slice(*getattr(place, part))]

    assert at(("filters", 0, "name"), "key") == '"name"'
    assert at(("filters", 0, "name"), "value") == '"放量"'
    assert at(("filters", 0, "expr", 2), "value") == "5"
    assert parsed.places[("filters", 0)].key is None
    assert lines.position(*parsed.places[("filters", 0, "expr")].value)["col"] == 28


def test_columns_count_utf16_code_units_so_an_emoji_counts_two():
    text = '{"name": "🚀 动量", "top_m": 3}'
    place = parse(text).places[("top_m",)].key
    assert Lines(text).position(*place) == {"line": 1, "col": 19, "end_line": 1, "end_col": 26, "token": '"top_m"'}


@pytest.mark.parametrize("newline", ["\n", "\r\n", "\r"])
def test_each_kind_of_line_break_starts_a_line(newline):
    text = newline.join(["{", '  "top_n": 10,', '  "x": 1', "}"])
    place = parse(text).places[("x",)].key
    assert Lines(text).at(place[0]) == (3, 3)


def test_the_text_is_refused_beyond_its_largest_size():
    assert [code for code, _, _ in slips(" " * 200_001)] == ["code_too_long"]


def test_nesting_deeper_than_the_limit_is_refused():
    assert [code for code, _, _ in slips("[" * 201 + "]" * 201)] == ["json_too_deep"]
