"""strategy code-reference (S4.9): every field a strategy's JSON may have is described once, the examples pass the
check, and docs/strategy-json.md is what the reference prints."""

from pathlib import Path

import pytest
from pydantic import BaseModel

from wequant.service import Context
from wequant.service.code import CodeCheckRequest, strategy_code_check
from wequant.service.code_reference import CodeReferenceRequest, markdown, strategy_code_reference
from wequant.service.specs import ConditionSpec, FactorSpec, GroupSpec, PoolSpec, SellSpec, StocksSpec, StrategySpec
from wequant.service.strategy_files import StrategyFileText, strategy_import_preview

PAGE = Path(__file__).resolve().parents[2] / "docs" / "strategy-json.md"
REFERENCE = strategy_code_reference(CodeReferenceRequest())
NESTED = {  # a field holding objects -> their models, and whether it is a list
    ("", "filters"): ([ConditionSpec, GroupSpec], True),
    ("filters[]", "conditions"): ([ConditionSpec], True),
    ("", "factors"): ([FactorSpec], True),
    ("", "pool"): ([PoolSpec], False),
    ("pool", "stocks"): ([StocksSpec], False),
    ("", "sell"): ([SellSpec], False),
    ("sell", "sell_when"): ([ConditionSpec], False),
    ("sell", "keep_when"): ([ConditionSpec], False),
}


def places(model: type[BaseModel], prefix: str = "") -> set[str]:
    """The place of every field of model and of the models its fields hold, written independently of the reference."""
    found = set()
    for key in model.model_fields:
        place = f"{prefix}.{key}" if prefix else key
        found.add(place)
        models, many = NESTED.get((prefix, key), ([], False))
        if many:
            found.add(place + "[]")
        for inner in models:
            found |= places(inner, place + "[]" if many else place)
    return found


def test_every_field_of_a_strategy_is_described_once_and_nothing_else():
    described = [f.path for f in REFERENCE.fields if not f.path.startswith("<formula>")]
    assert sorted(described) == sorted(places(StrategySpec)) and len(set(described)) == len(described)


def test_the_page_is_what_the_reference_prints():
    assert PAGE.read_text(encoding="utf-8") == markdown(REFERENCE) + "\n", (
        "regenerate: uv run wequant strategy code-reference --markdown > docs/strategy-json.md"
    )


@pytest.mark.parametrize("example", REFERENCE.examples, ids=lambda e: e.id)
def test_each_example_passes_the_check(example, tmp_path):
    result = strategy_code_check(CodeCheckRequest(code=example.code, trial=False), Context(tmp_path))
    warnings = [i.code for i in result.issues]
    assert result.ok and warnings == (["formula_shadows"] if example.id == "weekly-kdj-rules" else [])


@pytest.mark.parametrize("example", REFERENCE.file_examples, ids=lambda e: e.id)
def test_each_strategy_file_example_imports_without_an_issue(example, tmp_path):
    result = strategy_import_preview(StrategyFileText(text=example.code, file_name="例子.json"), Context(tmp_path))
    assert result.ok and not result.issues and all(not item.issues for item in result.items)


def test_there_are_at_least_four_examples_with_their_own_ids():
    ids = [e.id for e in REFERENCE.examples]
    assert len(ids) >= 4 and len(set(ids)) == len(ids)
