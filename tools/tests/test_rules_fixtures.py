"""tools.diff.rules_fixtures: the same bytes on every run, and cases that reach every rule of the packaged book."""

import json

import pytest

from tools.diff.rules_fixtures import write
from wequant.rules import FREE, LIMITED, UNKNOWN, default_book


@pytest.fixture(scope="module")
def cases(tmp_path_factory):
    out = tmp_path_factory.mktemp("rules")
    write(out)
    return json.loads((out / "cases.json").read_text(encoding="utf-8"))


def test_the_set_is_the_same_bytes_twice(tmp_path):
    write(tmp_path / "a")
    write(tmp_path / "b")
    assert (tmp_path / "a" / "cases.json").read_bytes() == (tmp_path / "b" / "cases.json").read_bytes()


def test_the_limit_cases_reach_every_limit_rule_and_state(cases):
    book = default_book()
    rules = {row.id for row in (*book.band, *book.new_listing)}
    assert {c["limit_rule"] for c in cases["limits"]} - {None} == rules
    assert {c["limit_state"] for c in cases["limits"]} == {LIMITED, FREE, UNKNOWN}


def test_the_fee_cases_reach_every_fee_rule(cases):
    book = default_book()
    rules = {row.id for row in (*book.stamp_tax, *book.transfer_fee)}
    assert {s["id"] for c in cases["fees_in_force"] for s in c["spans"]} == rules
