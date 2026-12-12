"""strategy code-check (S4.9): a strategy's JSON text checked layer by layer, each issue at its place in the text
(columns in UTF-16 code units, counted here from the text itself) with its Chinese sentence and, where one is simple,
the text that fixes it."""

import json

import pytest

from tests.service.conftest import DAYS, SCREENED
from wequant.service import Context, Exit, ServiceError
from wequant.service.code import CodeCheckRequest, strategy_code_check
from wequant.service.code_read import code_strategy
from wequant.service.specs import StrategySpec
from wequant.service.strategies import StrategyRequest, strategy_validate

MOM = {"factors": [{"name": "mom", "expr": {"text": "C/REF(C,3)"}}], "top_n": 2}


def check(code, home=None, trial=False):
    text = code if isinstance(code, str) else json.dumps(code, ensure_ascii=False)
    return strategy_code_check(CodeCheckRequest(code=text, trial=trial), Context(home) if home else Context())


def col(text, word, nth=0):
    """The 1-based UTF-16 column of the nth word in one line of text."""
    at = -1
    for _ in range(nth + 1):
        at = text.index(word, at + 1)
    return len(text[:at].encode("utf-16-le")) // 2 + 1


def issues(result):
    return [(i.level, i.layer, i.code) for i in result.issues]


def states(result):
    return {layer.layer: layer.state for layer in result.layers}


def at(issue):
    p = issue.position
    return (p.line, p.col, p.end_line, p.end_col)


@pytest.fixture
def empty_home(tmp_path):
    return tmp_path / "empty"


def test_a_syntax_error_leaves_every_later_layer_skipped(empty_home):
    result = check('{"top_n": 2,}', empty_home)
    assert issues(result) == [("error", "syntax", "json_trailing_comma")]
    assert states(result) == {
        "syntax": "errors",
        "structure": "skipped",
        "formulas": "skipped",
        "rules": "skipped",
        "sanity": "skipped",
        "trial": "skipped",
    }
    assert not result.ok and result.strategy_hash is None and result.form is None


def test_an_unknown_key_is_placed_on_the_key_with_the_closest_key_as_its_fix(empty_home):
    text = '{"top_m": 2}'
    (issue,) = check(text, empty_home).issues
    assert (issue.code, at(issue), issue.replacement) == ("unknown_key", (1, 2, 1, 9), '"top_n"')
    assert "top_n" in issue.text


def test_a_key_written_as_its_chinese_name_is_told_its_english_one(empty_home):
    (issue,) = check({"持有只数": 2}, empty_home).issues
    assert (issue.code, issue.replacement) == ("unknown_key", '"top_n"')


def test_a_strategy_wrapped_as_an_export_is_told_to_unwrap(empty_home):
    (issue,) = check({"strategy": MOM}, empty_home).issues
    assert issue.code == "unknown_key" and "strategy" in issue.text and issue.replacement is None


def test_a_value_outside_its_choices_is_placed_on_the_value_with_the_closest_choice(empty_home):
    text = '{"period": "weekly"}'
    (issue,) = check(text, empty_home).issues
    assert (issue.code, at(issue), issue.replacement) == ("not_a_choice", (1, 12, 1, 20), '"week"')


def test_a_number_written_as_text_is_offered_as_a_number(empty_home):
    text = '{"max_weight": "0.1"}'
    (issue,) = check(text, empty_home).issues
    assert (issue.code, at(issue), issue.replacement) == ("wrong_type", (1, 16, 1, 21), "0.1")


def test_a_missing_key_is_placed_on_the_opening_brace_of_its_object(empty_home):
    text = '{"factors": [{"expr": "close"}], "top_n": 2}'
    (issue,) = check(text, empty_home).issues
    brace = col(text, "{", 1)
    assert (issue.code, at(issue), issue.loc) == ("missing_key", (1, brace, 1, brace + 1), ["factors", 0, "name"])


def test_a_value_that_is_not_an_object_is_refused_as_a_whole(empty_home):
    (issue,) = check("[1, 2]", empty_home).issues
    assert (issue.code, at(issue)) == ("not_an_object", (1, 1, 1, 7))


def test_formulas_are_compiled_even_when_the_structure_has_errors(empty_home):
    code = {**MOM, "top_m": 1, "filters": [{"name": "x", "expr": {"text": "XG: CROS(C, O);"}}]}
    result = check(code, empty_home)
    assert sorted(i.code for i in result.issues) == ["formula_unknown_name", "unknown_key"]
    assert (states(result)["formulas"], states(result)["rules"]) == ("errors", "skipped")


def test_a_formula_s_error_lands_on_its_word_through_the_string_s_escapes(empty_home):
    """The formula's \\n and the emoji in its comment shift the word in the JSON text as an editor counts."""
    text = '{"filters": [{"name": "x", "expr": {"text": "{🚀 \\"注\\"}\\nXG: CROS(C, O);"}}]}'
    (issue,) = check(text, empty_home).issues
    start = col(text, "CROS")
    assert (issue.code, at(issue), issue.replacement) == ("formula_unknown_name", (1, start, 1, start + 4), "CROSS")
    assert (issue.formula_position.line, issue.formula_position.col) == (2, 5)


def test_a_formula_warning_does_not_keep_the_code_from_being_saved(empty_home):
    code = {**MOM, "filters": [{"name": "x", "expr": {"text": "C:=CLOSE;\nXG: C > O;"}}]}
    result = check(code, empty_home)
    assert issues(result) == [("warning", "formulas", "formula_shadows")] and result.ok


def fixed(text, issue):
    """text with issue's replacement written over the place it frames (one line)."""
    p = issue.position
    units = text.encode("utf-16-le")
    return (units[: (p.col - 1) * 2] + issue.replacement.encode("utf-16-le") + units[(p.end_col - 1) * 2 :]).decode(
        "utf-16-le"
    )


def factor(expr):
    return json.dumps({"factors": [{"name": "动量", "expr": expr}]}, ensure_ascii=False)


def test_a_misspelled_field_is_named_on_its_string_with_the_closest_field_as_its_fix(empty_home):
    text, start = factor("closee"), col(factor("closee"), '"closee"')
    (issue,) = check(text, empty_home).issues
    assert (issue.code, at(issue), issue.replacement) == ("unknown_field", (1, start, 1, start + 8), '"close"')
    assert "closee" in issue.text and check(fixed(text, issue), empty_home).ok


def test_a_formula_written_as_a_plain_string_is_offered_as_a_formula_object(empty_home):
    text = factor("CLOSE/REF(CLOSE,20)")
    (issue,) = check(text, empty_home).issues
    assert (issue.code, issue.replacement) == ("unknown_field", '{"text": "CLOSE/REF(CLOSE,20)"}')
    assert "公式" in issue.text and check(fixed(text, issue), empty_home).ok


def test_a_misspelled_field_inside_an_expression_tree_is_placed_on_its_own_string(empty_home):
    text = factor(["MUL", "closee", 2])
    (issue,) = check(text, empty_home).issues
    assert (issue.path, at(issue)[1], issue.replacement) == ([1], col(text, '"closee"'), '"close"')


def test_a_string_close_to_no_field_is_named_without_a_fix(empty_home):
    (issue,) = check(factor("qqqzzz"), empty_home).issues
    assert (issue.code, issue.replacement) == ("unknown_field", None) and "qqqzzz" in issue.text


def test_a_rule_across_fields_is_placed_on_the_field_it_names(empty_home):
    text = '{"top_n": 2, "backups": 1}'
    (issue,) = check(text, empty_home).issues
    assert (issue.layer, issue.code, at(issue)) == ("rules", "requires", (1, 2, 1, 12))


def test_a_valid_strategy_reads_as_the_form_with_the_same_hash(empty_home):
    result = check(SCREENED, empty_home)
    form = strategy_validate(StrategyRequest(strategy=StrategySpec.model_validate(SCREENED)), Context(empty_home))
    assert result.ok and (result.strategy_hash, result.form) == (form.strategy_hash, form.form)


def test_a_percent_written_as_a_number_is_a_warning_with_the_fraction_as_its_fix(empty_home):
    text = '{"sell": {"take_profit": 20}}'
    (issue,) = check(text, empty_home).issues
    assert (issue.level, issue.code, at(issue), issue.replacement) == (
        "warning",
        "take_profit_as_percent",
        (1, 26, 1, 28),
        "0.2",
    )


def test_an_expression_reading_more_days_than_the_data_has_is_named(market_home):
    code = {**MOM, "filters": [{"name": "long", "expr": {"text": "XG: C > MA(C, 20);"}}]}
    found = [i for i in check(code, market_home).issues if i.code == "bars_beyond_data"]
    assert [(i.loc, i.params["needed"], i.params["have"]) for i in found] == [(["filters", 0, "expr"], 20, len(DAYS))]


def test_the_trial_screens_the_data_s_last_day(market_home):
    result = check(SCREENED, market_home, trial=True)
    assert (result.trial.date.isoformat(), result.trial.chosen, result.trial.backups) == (DAYS[-1], 2, 1)
    assert states(result)["trial"] == "ok"


@pytest.mark.parametrize(
    ("expr", "code"),
    [(["GT", "close", 0.0], "trial_no_effect"), (["GT", "close", 1000.0], "trial_none_left")],
)
def test_a_filter_that_turns_none_away_or_leaves_none_is_named_with_the_day(market_home, expr, code):
    found = check({**MOM, "filters": [{"name": "f", "expr": expr}]}, market_home, trial=True)
    (issue,) = [i for i in found.issues if i.layer == "trial"]
    assert (issue.code, issue.loc, issue.params["date"]) == (code, ["filters", 0], DAYS[-1])


def test_fewer_targets_than_top_n_is_named(market_home):
    found = check({**MOM, "top_n": 10}, market_home, trial=True)
    assert [(i.code, i.params["chosen"]) for i in found.issues if i.layer == "trial"] == [("trial_short", 5)]


def test_without_data_the_trial_is_skipped_with_a_warning(empty_home):
    result = check(MOM, empty_home, trial=True)
    assert issues(result) == [("warning", "trial", "trial_no_data")] and states(result)["trial"] == "skipped"


def test_a_static_check_never_screens(market_home):
    result = check(MOM, market_home)
    assert result.trial is None and states(result)["trial"] == "skipped"


def test_saving_code_with_errors_is_refused_at_code():
    with pytest.raises(ServiceError) as refused:
        code_strategy('{"top_n": 2,}')
    (detail,) = refused.value.detail
    assert (refused.value.exit, detail.code, detail.loc) == (Exit.USAGE, "code_has_errors", ["code"])
