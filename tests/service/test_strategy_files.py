"""Strategy files (S4.10): saved strategies exported as one plain JSON file, a file's strategies previewed with their
checks, and the ones picked imported, all or none. Synthetic strategies only."""

import json
from pathlib import Path

import pytest

from tests.service.conftest import MOM
from wequant.service import Context, ServiceError
from wequant.service.code_read import read_code
from wequant.service.strategy_files import (
    ExportStrategyRequest,
    ImportPick,
    StrategyFileText,
    StrategyImportRequest,
    strategy_export,
    strategy_import,
    strategy_import_preview,
)
from wequant.strategy import Strategy

CODE = '{"factors": [{"name": "m", "expr": {"text": "C/REF(C,5)"}}], "top_n": 3}'
LATER = '{"factors": [{"name": "m", "expr": {"text": "C/REF(C,10)"}}],\n "top_n": 3}'
BROKEN = {"factors": [{"name": "m", "expr": "closee"}]}


@pytest.fixture
def source(tmp_path):
    """A data root with 动量 (f, from the form) and 代码 (c, written as code, two versions with notes)."""
    context = Context(tmp_path / "source", clock=lambda: "2026-12-12T08:00:00+00:00")
    library = context.library()
    library.save(Strategy.from_form(MOM), "f", "动量")
    library.save(read_code(CODE).strategy, "c", "代码", "first", CODE)
    library.save(read_code(LATER).strategy, "c", None, "second", LATER)
    return context


@pytest.fixture
def target(tmp_path):
    return Context(tmp_path / "target")


def exported(context, *ids, history=False) -> Path:
    return Path(strategy_export(ExportStrategyRequest(ids=list(ids), history=history), context).path)


def preview(context, text, file_name="策略.json"):
    return strategy_import_preview(StrategyFileText(text=text, file_name=file_name), context)


def imported(context, text, picks=None, file_name="策略.json"):
    request = StrategyImportRequest(text=text, file_name=file_name, picks=picks)
    return strategy_import(request, context).strategies


def failure(call) -> ServiceError:
    with pytest.raises(ServiceError) as raised:
        call()
    return raised.value


def hashes(context, id):
    return [version.strategy_hash for version in context.library().entry(id).versions]


def test_strategies_exported_and_imported_elsewhere_keep_their_hashes_modes_and_notes(source, target):
    text = exported(source, "f", "c", history=True).read_text("utf-8")
    form, code = imported(target, text)
    library = target.library()
    assert (hashes(target, form.id), hashes(target, code.id)) == (hashes(source, "f"), hashes(source, "c"))
    assert (form.mode, code.mode, [v.note for v in library.entry(code.id).versions]) == (
        "form",
        "code",
        ["first", "second"],
    )


def test_one_strategy_written_as_code_is_exported_as_its_text_with_a_closing_line_break(source):
    path = exported(source, "c")
    assert (path.name, path.read_bytes()) == ("代码.json", (LATER + "\n").encode())


def test_several_strategies_go_to_one_file_named_after_the_day(source):
    assert exported(source, "f", "c").name == "策略-2026-12-12.json"


def test_exporting_an_unknown_strategy_names_it(source):
    error = failure(lambda: exported(source, "f", "nope"))
    assert (error.detail[0].code, error.detail[0].loc) == ("unknown_strategy", ["ids", 1])


def test_a_file_of_one_strategy_imported_as_code_keeps_the_file_s_text_byte_for_byte(target):
    text = '{"factors": [{"name": "m", "expr": {"text": "C/REF(C,5)"}}],   "top_n": 3}\n'
    [saved] = imported(target, text)
    assert target.library().code(saved.id, 1) == text


def test_a_file_of_one_strategy_is_named_after_the_file_and_shows_its_text(target):
    [item] = preview(target, CODE, "我的动量.json").items
    assert (item.name, item.mode, item.source) == ("我的动量", "code", CODE)


def test_an_array_of_strategy_objects_names_each_after_the_file_and_its_number(target):
    text = json.dumps([MOM, MOM])
    assert [(i.name, i.mode, i.ok) for i in preview(target, text, "多个.json").items] == [
        ("多个 #1", "code", True),
        ("多个 #2", "code", True),
    ]


def test_a_wrapper_s_source_is_its_strategy_object_and_its_code_is_indented(target):
    text = json.dumps([{"name": "a", "strategy": MOM}])
    [item] = preview(target, text).items
    [saved] = imported(target, text)
    assert json.loads(item.source) == MOM and target.library().code(saved.id, 1) == json.dumps(MOM, indent=2)


def test_a_strategy_picked_as_form_is_saved_without_code(target):
    [saved] = imported(target, json.dumps([MOM]), picks=[ImportPick(n=1, mode="form", name="改名")])
    assert (saved.name, saved.mode, target.library().code(saved.id, 1)) == ("改名", "form", None)


def test_a_round_2_strategy_file_still_imports_with_each_version_s_code(target):
    legacy = {
        "format": 1,
        "id": "old",
        "name": "旧的",
        "versions": [{"note": "a", "strategy": json.loads(CODE), "code": CODE}],
    }
    [saved] = imported(target, json.dumps(legacy), file_name="old.wqstrategy")
    assert (saved.name, saved.mode, target.library().code(saved.id, 1)) == ("旧的", "code", CODE)


def test_a_name_taken_is_suggested_with_a_number_and_the_wanted_one_kept(source):
    [item] = preview(source, json.dumps([{"name": "动量", "strategy": MOM}])).items
    assert (item.wanted_name, item.name) == ("动量", "动量 (2)")


def test_an_issue_is_placed_in_the_file_s_text(target):
    text = '[\n  {"name": "a", "strategy": {"factors": [{"name": "m", "expr": "closee"}]}}\n]'
    [item] = preview(target, text).items
    position = item.issues[0].position
    assert (item.ok, position.line, position.col) == (False, 2, text.split("\n")[1].index('"closee"') + 1)


def test_windows_line_ends_are_kept_in_positions_and_in_the_code_saved(target):
    text = '{\r\n  "factors": [{"name": "m", "expr": {"text": "C/REF(C,5)"}}],\r\n  "top_n": "3"\r\n}\r\n'
    [item] = preview(target, text).items
    [saved] = imported(target, text.replace('"3"', "3"))
    assert (item.issues[0].position.line, item.issues[0].position.col) == (3, 12)
    assert target.library().code(saved.id, 1) == text.replace('"3"', "3")


def test_a_syntax_error_is_the_file_s_own_issue_at_its_place(target):
    result = preview(target, '[\n  {"top_n": 2,}\n]')
    assert (result.ok, result.items, result.issues[0].code) == (False, [], "json_trailing_comma")
    assert (result.issues[0].position.line, result.issues[0].position.col) == (2, 14)


def test_a_file_without_a_strategy_says_so_in_the_file_layer(target):
    assert [(i.code, i.layer) for i in preview(target, "[]").issues] == [("no_strategies", "file")]


def test_an_item_that_is_not_an_object_cannot_be_imported(target):
    items = preview(target, json.dumps([MOM, 5])).items
    assert [(i.ok, [f.code for f in i.issues]) for i in items] == [(True, []), (False, ["not_a_strategy"])]


def test_a_wrapper_key_written_wrong_is_named_with_the_closest_one(target):
    [item] = preview(target, json.dumps([{"name": "a", "notes": "x", "strategy": MOM}])).items
    assert (item.issues[0].code, item.issues[0].params["advice"]) == ("bad_wrapper", "不认识，是不是想写 note？")


def test_one_picked_strategy_with_an_error_saves_none(target):
    text = json.dumps([MOM, {"name": "坏的", "strategy": BROKEN}])
    error = failure(lambda: imported(target, text))
    assert [(d.code, d.loc) for d in error.detail] == [("pick_has_errors", ["picks", 1])]
    assert target.library().entries() == []


@pytest.mark.parametrize(
    "picks, code", [([ImportPick(n=3)], "unknown_pick"), ([ImportPick(n=1), ImportPick(n=1)], "pick_twice")]
)
def test_a_pick_not_in_the_file_or_picked_twice_saves_none(target, picks, code):
    error = failure(lambda: imported(target, json.dumps([MOM, MOM]), picks=picks))
    assert [d.code for d in error.detail] == [code] and target.library().entries() == []


def test_a_write_that_fails_half_way_takes_back_the_strategies_it_made(target, monkeypatch):
    library, real = target.library(), type(target.library()).save
    calls = iter(range(10))

    def save(self, *args, **kwargs):
        if next(calls) == 1:
            raise OSError("disk full")
        return real(self, *args, **kwargs)

    monkeypatch.setattr(type(library), "save", save)
    with pytest.raises(OSError):
        imported(target, json.dumps([MOM, MOM]))
    assert target.library().entries() == [] and not any((library.root).iterdir())


def test_a_file_over_2_mb_is_refused_with_the_limit(target):
    error = failure(lambda: preview(target, " " * (2 * 1024 * 1024 + 1)))
    assert (error.detail[0].code, "2 MB" in error.detail[0].message) == ("file_too_large", True)


def test_a_file_of_more_than_500_strategies_is_refused_with_the_limit(target):
    error = failure(lambda: preview(target, json.dumps([1] * 501)))
    assert (error.detail[0].code, "500" in error.detail[0].message) == ("too_many_strategies", True)
