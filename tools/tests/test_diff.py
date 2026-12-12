"""The differential test framework: what counts as the same answer, and a deliberate difference reported."""

import json
import struct
import sys

import pytest

from tools.diff.__main__ import compare, main, python_answer, schema_subset
from tools.diff.compare import differences

ONE_ULP_MORE = struct.unpack("<d", struct.pack("<q", struct.unpack("<q", struct.pack("<d", 0.1))[0] + 1))[0]


def test_the_order_of_object_keys_does_not_matter():
    assert differences({"a": 1, "b": [1.5, None]}, {"b": [1.5, None], "a": 1}) == []


def test_a_float_one_bit_apart_is_reported_where_it_is():
    assert differences({"x": [0.0, 0.1]}, {"x": [0.0, ONE_ULP_MORE]}) == [
        f"$.x[1]: 0.1 != {ONE_ULP_MORE!r} (bits differ)"
    ]


def test_nan_is_nan_but_the_sign_of_zero_counts():
    assert differences([float("nan")], [float("nan")]) == []
    assert differences([0.0], [-0.0]) == ["$[0]: 0.0 != -0.0 (bits differ)"]


@pytest.mark.parametrize(
    "python, rust, found",
    [
        (1, 1.0, "$: int 1 != float 1.0"),
        (True, 1, "$: bool True != int 1"),
        ({"a": 1}, {}, "$.a: only in Python"),
        ([1, 2], [1], "$: 2 items != 1 items"),
    ],
)
def test_types_keys_and_lengths_are_compared(python, rust, found):
    assert found in differences(python, rust)


@pytest.fixture
def fake_wq(tmp_path):
    """A stand-in for wq that answers Python's JSON, keys reversed, with one label changed when asked to."""
    script = tmp_path / "fake_wq.py"
    script.write_text(
        "import json, sys\n"
        "from tools.diff.__main__ import python_answer\n"
        "_, name, _, home = [a for a in sys.argv[1:] if a != '--changed']\n"
        "answer = json.loads(python_answer(name, json.loads(sys.stdin.read()), home))\n"
        "if '--changed' in sys.argv:\n"
        "    answer['warnings'][0]['label'] += '!'\n"
        "print(json.dumps(dict(reversed(list(answer.items())))))\n",
        encoding="utf-8",
    )
    return lambda *extra: [sys.executable, str(script), *extra]


def test_the_same_answer_in_another_key_order_is_the_same(fake_wq, tmp_path):
    assert compare("labels", [{}], tmp_path, fake_wq()) == [[]]


def test_a_deliberate_difference_is_reported(fake_wq, tmp_path):
    [found] = compare("labels", [{}], tmp_path, fake_wq("--changed"))
    assert len(found) == 1 and found[0].startswith("$.warnings[0].label: ")


def test_python_answers_a_refused_request_with_its_error_body(tmp_path):
    body = json.loads(python_answer("data_bars", {"codes": 5}, tmp_path))
    assert (body["exit"], body["name"]) == (2, "USAGE")


def test_the_runner_needs_a_wq_binary(tmp_path, capsys):
    assert main(["labels", "--home", str(tmp_path), "--wq", str(tmp_path / "none")]) == 2
    assert "cargo build -p wq-cli" in capsys.readouterr().err


def _schema(operations: dict[str, tuple[str, str]], models: dict[str, dict]) -> dict:
    listed = [{"operation": k, "request": q, "result": r} for k, (q, r) in operations.items()]
    return {"title": "t", "operations": listed, "$defs": models}


SHARED = {"properties": {"x": {"type": "integer"}}}
NESTED = {"properties": {"s": {"$ref": "#/$defs/Shared"}}}


def test_the_schema_is_compared_on_the_operations_rust_lists():
    python = _schema(
        {"a": ("AReq", "Nested"), "b": ("BReq", "BRes")},
        {"AReq": {}, "Nested": NESTED, "Shared": SHARED, "BReq": {}, "BRes": {}, "ErrorBody": {}},
    )
    rust = _schema({"a": ("AReq", "Nested")}, {"AReq": {}, "Nested": NESTED, "Shared": SHARED, "ErrorBody": {}})
    cut, missing = schema_subset(python, rust)
    assert (differences(cut, rust), missing) == ([], ["b"])


def test_a_model_or_operation_only_one_side_has_still_differs():
    python = _schema({"a": ("AReq", "Nested")}, {"AReq": {}, "Nested": NESTED, "Shared": SHARED})
    short = _schema({"a": ("AReq", "Nested")}, {"AReq": {}, "Nested": NESTED})
    assert differences(schema_subset(python, short)[0], short) == ["$.$defs.Shared: only in Python"]
    more = _schema({"a": ("AReq", "Nested"), "c": ("AReq", "AReq")}, python["$defs"])
    assert differences(schema_subset(python, more)[0], more) == ["$.operations: 1 items != 2 items"]
