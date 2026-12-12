"""The Chinese words strategy code-check's sentences are made of (S4.9): a field's name by its place, the keys and the
choices a place has, a JSON value said in words."""

from __future__ import annotations

from wequant.service.labels import (
    BOARDS,
    GROUP_MODES,
    LEGACY_SCOPES,
    PERIOD_TEXT,
    PREFERS,
    REBALANCE_PERIODS,
    SCOPES,
    SELL_MODES,
    STRATEGY_FIELDS,
    WEIGHTINGS,
)
from wequant.service.specs import (
    ConditionSpec,
    FactorSpec,
    FormulaSpec,
    GroupSpec,
    PoolSpec,
    SellSpec,
    StocksSpec,
    StrategySpec,
)

EXPRESSIONS = (  # the places that hold an expression: a field name, a list or a formula object
    "universe",
    "filters[].expr",
    "filters[].conditions[].expr",
    "factors[].expr",
    "formula",
    "sell.sell_when.expr",
    "sell.keep_when.expr",
)
OBJECTS = {  # an object's place -> the model whose keys it has (filters[] is a group when it has conditions)
    "": StrategySpec,
    "filters[]": ConditionSpec,
    "filters[].conditions[]": ConditionSpec,
    "factors[]": FactorSpec,
    "pool": PoolSpec,
    "pool.stocks": StocksSpec,
    "sell": SellSpec,
    "sell.sell_when": ConditionSpec,
    "sell.keep_when": ConditionSpec,
    **dict.fromkeys(EXPRESSIONS, FormulaSpec),
}
CHOICES = {  # a field's place -> its choices: code -> (name, sentence)
    "filters[].mode": GROUP_MODES,
    "factors[].prefer": PREFERS,
    "period": REBALANCE_PERIODS,
    "weighting": WEIGHTINGS,
    "pool.index": {code: entry[:2] for code, entry in {**SCOPES, **LEGACY_SCOPES}.items() if "." in code},
    "pool.boards[]": BOARDS,
    "sell.mode": SELL_MODES,
    "<formula>.period": {code: (name, name) for code, (name, _) in PERIOD_TEXT.items()},
}
TYPE_WORDS = {  # a pydantic error type -> what the field wants, in words
    "int_type": "整数",
    "int_from_float": "整数",
    "float_type": "数字",
    "bool_type": "布尔值 true 或 false（不加引号）",
    "string_type": "双引号括起来的文字",
    "list_type": "列表 [...]",
    "model_type": "对象 {...}",
    "dict_type": "对象 {...}",
    "date_type": '日期 "YYYY-MM-DD"',
    "date_from_datetime_parsing": '日期 "YYYY-MM-DD"',
}
WRAPPERS = {  # a key some exports and other tools put at the top -> what to do with it
    "strategy": '代码只写策略本身：把 "strategy" 里面的内容拿出来作为整个代码',
    "execution": '成交价格、手续费这些属于回测设置，不写在策略里：请删掉 "execution"，到回测页设置',
    "name": '策略的名称不写在代码里：请删掉 "name"，保存时再填名称',
    "note": '版本说明不写在代码里：请删掉 "note"，保存时再填',
    "id": '策略编号不写在代码里：请删掉 "id"',
}


def place(loc: tuple) -> str:
    """loc as STRATEGY_FIELDS names places: list indices as [], a formula object's keys as <formula>.key."""
    found = ""
    for part in loc:
        if isinstance(part, int):
            found += "[]"
        elif found in EXPRESSIONS:
            found = f"<formula>.{part}"
        else:
            found = f"{found}.{part}" if found else part
    return found


def field_label(loc: tuple) -> str:
    """The field's Chinese name, else its key."""
    entry = STRATEGY_FIELDS.get(place(loc))
    return entry[0] if entry else str(loc[-1]) if loc else "策略"


def field_words(loc: tuple) -> str:
    """The field as a sentence names it: its key and its Chinese name, e.g. top_n（持有只数）."""
    if not loc:
        return "策略"
    key = loc[-1] if isinstance(loc[-1], str) else loc[-2] if len(loc) > 1 else "第 1 项"
    name = field_label(loc)
    return f"{key}（{name}）" if name != key else str(key)


def keys_at(loc: tuple, value: object) -> list[str]:
    """The keys the object at loc may have, in the model's order."""
    where = place(loc)
    model = OBJECTS.get(where)
    if where == "filters[]" and isinstance(value, dict) and "conditions" in value:
        model = GroupSpec
    return [key for key in model.model_fields if key != "tree"] if model else []


def names_at(loc: tuple, keys: list[str]) -> dict[str, str]:
    """The Chinese name of each of keys at loc -> the key, to read a key written in Chinese."""
    return {field_label((*loc, key)): key for key in keys}


def choices(loc: tuple) -> dict[str, tuple[str, str]]:
    """The choices of the field at loc: code -> (name, sentence)."""
    return CHOICES.get(place(loc), {})


def choices_text(loc: tuple) -> str:
    """The field's choices in words: day（每天）、week（每周）、month（每月）."""
    return "、".join(f"{code}（{name}）" for code, (name, _) in choices(loc).items())


def value_words(value: object) -> str:
    """A JSON value said in words: 文字 "5", 数字 5.0, true, 列表, 对象."""
    if isinstance(value, bool) or value is None:
        return {True: "true", False: "false", None: "null"}[value]
    if isinstance(value, str):
        return f'文字 "{value}"' if len(value) <= 20 else f'文字 "{value[:20]}…"'
    if isinstance(value, int | float):
        return f"数字 {value}"
    return "列表" if isinstance(value, list) else "对象"
