"""strategy code-reference (S4.9): every field of a strategy's JSON in Chinese, read from the models themselves, and
complete examples that pass strategy code-check; the same data writes docs/strategy-json.md."""

from __future__ import annotations

import datetime as dt
import json
import types
from typing import Annotated, Literal, Union, get_args, get_origin

from annotated_types import Ge, Gt, Le, Lt, MaxLen, MinLen
from pydantic import JsonValue
from pydantic_core import PydanticUndefined

from wequant.service.base import Context, Model
from wequant.service.code_texts import OBJECTS, choices
from wequant.service.formula_vocab import EXAMPLES
from wequant.service.labels import STRATEGY_FIELDS
from wequant.service.specs import FormulaSpec, GroupSpec, Spec

FieldType = Literal["integer", "number", "boolean", "string", "date", "object", "list", "expression"]
TYPE_NAMES = {"integer": "整数", "number": "数字", "boolean": "true 或 false", "string": "文字", "date": "日期",
              "object": "对象", "list": "列表", "expression": "表达式"}  # fmt: skip
BOUNDS = ((Gt, "gt", "大于 {}"), (Ge, "ge", "至少 {}"), (Lt, "lt", "小于 {}"), (Le, "le", "最多 {}"))
SIZES = ((MinLen, "min_length", "至少 {} {}"), (MaxLen, "max_length", "最多 {} {}"))  # {} items or characters
EXPRESSIONS = (  # how an expression is written, for the reference's expressions
    "表达式（条件、因子、权重公式、股票全集、卖出和不卖公式）有三种写法。"
    '推荐写公式对象 {"text": "CLOSE > MA(CLOSE, 20)", "period": "day"}：text 是通达信写法的公式，多行时换行写成 \\n；'
    "period 是公式读日线、周线还是月线（day、week、month），不写就是日线。"
    '也可以只写一个字段名，例如 "close"，表示这个数值本身：字符串只能是字段名，公式要用 {"text": …}，'
    '写成 "CLOSE / REF(CLOSE, 20)" 这样的字符串会被当成一个不存在的字段；'
    '或者写表达式树 ["GT", "close", ["MA", "close", 20]]，这是 wequant 内部的写法，一般不用手写。'
    "公式能用的函数和字段见公式说明（formula vocab）。"
)
FILES = (  # how a strategy file holds strategies (S4.10), for the reference's strategy files
    "策略文件就是普通的 JSON 文件（扩展名 .json，UTF-8）。一个策略时，文件内容就是策略对象本身，和代码窗口里的文字一样，"
    "导入后的名字取文件名。多个策略时写成一个数组，每一项是策略对象本身（名字是“文件名 #序号”），或者是一个包装对象："
    '{"name": 名字, "strategy": 策略对象, "mode": "form" 或 "code", "note": 说明, "history": [{"note": …, "strategy": …}]}，'
    "其中 mode、note、history 都可以不写，mode 不写就是 code，history 从旧到新排，不含当前版本。"
    "导入时先列出文件里的每个策略和它的检查结果，再选导入哪些；选中的有一个有错，就一个都不保存。"
    "一个文件最多 2 MB、500 个策略。以前导出的 .wqstrategy 文件照样能导入。"
)
FILE_ONE = "文件内容就是策略对象本身，可以直接拖进代码窗口，也可以发给 agent 改。"
FILE_MANY = "第一项是策略对象本身；第二项是包装对象，带名字、模式、说明和一个历史版本。"
JSON = {"ensure_ascii": False, "indent": 2}


class CodeChoice(Model):
    """One value a field may take."""

    value: str
    label: str


class CodeField(Model):
    """One field of a strategy's JSON."""

    path: str
    """Where it is: filters[].expr is the expr of any filter, <formula>.text the text of any formula object."""
    key: str
    label: str
    type: FieldType
    required: bool
    nullable: bool
    default: JsonValue
    """null for a required field and for one whose default is null."""
    range: str | None
    """The allowed values in words, e.g. 大于 0、小于 1; null: any of its type."""
    choices: list[CodeChoice] | None
    """The values it may take, with their labels; null: not one of a few."""
    text: str
    """What it is, in Chinese."""
    example: str
    """A small piece of JSON showing it, e.g. "stop_loss": 0.08."""
    see: str | None
    """formula_vocab for an expression: its functions and fields are there; null otherwise."""


class CodeExample(Model):
    """A complete strategy as code."""

    id: str
    title: str
    text: str
    """What it does, in Chinese."""
    code: str
    """The JSON text, ready to paste."""


class CodeReferenceRequest(Model):
    """No options."""


class CodeReference(Model):
    """A strategy's JSON in Chinese: its fields in the order a strategy has them, the ways to write an expression,
    complete examples, and how strategies are written to a file."""

    fields: list[CodeField]
    expressions: str
    """How an expression is written, in Chinese."""
    examples: list[CodeExample]
    files: str
    """How a strategy file holds one strategy or several (S4.10), in Chinese."""
    file_examples: list[CodeExample]
    """A file of one strategy and a file of several, each its whole text."""


def strategy_code_reference(request: CodeReferenceRequest, context: Context = Context()) -> CodeReference:
    """Every field of a strategy's JSON with its type, default, range and choices, and the examples."""
    return CodeReference(
        fields=[_field(place) for place in STRATEGY_FIELDS],
        expressions=EXPRESSIONS,
        examples=examples(),
        files=FILES,
        file_examples=file_examples(),
    )


def file_examples() -> list[CodeExample]:
    """A file of one strategy and a file of several, built from the examples."""
    found = {id: strategy for id, _, _, strategy in _EXAMPLES}
    earlier = found["formula-weights"] | {"top_n": 5}
    wrapper = {"name": "按成交额加权", "mode": "code", "note": "持有改成 20 只", "strategy": found["formula-weights"]}
    many = [found["volume-price-any"], wrapper | {"history": [{"note": "第一版", "strategy": earlier}]}]
    return [
        CodeExample(id="file-one", title="一个策略", text=FILE_ONE, code=json.dumps(found["momentum-multi"], **JSON)),
        CodeExample(id="file-many", title="多个策略", text=FILE_MANY, code=json.dumps(many, **JSON)),
    ]


def examples() -> list[CodeExample]:
    """The complete examples, each its JSON text."""
    return [
        CodeExample(id=id, title=title, text=text, code=json.dumps(strategy, ensure_ascii=False, indent=2))
        for id, title, text, strategy in _EXAMPLES
    ]


def markdown(reference: CodeReference) -> str:
    """docs/strategy-json.md, its last line break left to the printing: the reference as a page."""
    lines = [
        "# 策略代码（JSON）",
        "",
        "<!-- 由 `wequant strategy code-reference --markdown` 生成，不要手改 -->",
        "",
        "代码模式里，整个策略就是一段 JSON：下面的字段都可以不写，不写就是默认值（必填的除外）。"
        "保存前 `wequant strategy code-check` 会逐层检查，并指出每个问题在第几行第几列。",
        "",
        "## 表达式的写法",
        "",
        reference.expressions,
        "",
        "## 字段",
        "",
        "| 位置 | 名称 | 类型 | 必填 | 默认 | 取值 | 说明 | 示例 |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for f in reference.fields:
        default = "" if f.required or f.path.endswith("[]") else f"`{json.dumps(f.default, ensure_ascii=False)}`"
        allowed = "、".join(f"`{c.value}`（{c.label}）" for c in f.choices or ()) or f.range or ""
        cells = [f"`{f.path}`", f.label, TYPE_NAMES[f.type], "是" if f.required else "", default, allowed, f.text]
        cells.append(f"`{f.example}`")
        lines.append("| " + " | ".join(cell.replace("|", "\\|") for cell in cells) + " |")
    for example in reference.examples:
        lines += ["", f"## 示例：{example.title}", "", example.text, "", "```json", example.code, "```"]
    lines += ["", "## 策略文件", "", reference.files]
    for example in reference.file_examples:
        lines += ["", f"### {example.title}", "", example.text, "", "```json", example.code, "```"]
    return "\n".join(lines)


def _field(place: str) -> CodeField:
    """A field's entry, read from the model that has it."""
    parent, _, key = place.rpartition(".")
    if place.endswith("[]"):  # a list's item: what the list holds
        parent, key = place.removesuffix("[]").rpartition(".")[::2]
    owner = _owner(parent, key)
    info = owner.model_fields[key]
    annotation, nullable = _bare(info.annotation)
    default = None if info.is_required() or info.default is PydanticUndefined else info.default
    if isinstance(default, Spec):
        default = default.model_dump(mode="json", exclude_defaults=True)
    found_type = _type(annotation)
    if place.endswith("[]"):
        found_type, default = _type(get_args(annotation)[0]), None
    label, text = STRATEGY_FIELDS[place]
    offered = choices(tuple(_loc(place))) or choices(tuple(_loc(place + "[]")))
    return CodeField(
        path=place,
        key=key,
        label=label,
        type=found_type,
        required=info.is_required() and not place.endswith("[]"),
        nullable=nullable,
        default=json.loads(json.dumps(default, default=str)),
        range=_range(info.metadata, found_type) if not place.endswith("[]") else None,
        choices=[CodeChoice(value=code, label=name) for code, (name, _) in offered.items()] or None,
        text=text,
        example=FIELD_EXAMPLES[place],
        see="formula_vocab" if found_type == "expression" else None,
    )


def _owner(parent: str, key: str) -> type[Spec]:
    """The model whose field key is at parent (a filter is a condition or a group)."""
    if parent.startswith("<formula>"):
        return FormulaSpec
    candidates = [OBJECTS[parent], GroupSpec] if parent == "filters[]" else [OBJECTS[parent]]
    return next(model for model in candidates if key in model.model_fields)


def _loc(place: str) -> list:
    """A loc for a place: 0 for each [], an expression's place for <formula>."""
    if place.startswith("<formula>"):
        return ["universe", place.split(".", 1)[1]]
    loc = []
    for part in place.split("."):
        name = part.replace("[]", "")
        loc += [name] + [0] * part.count("[]")
    return loc


def _bare(annotation: object) -> tuple[object, bool]:
    """The annotation without None and Annotated, and whether None was in it."""
    if get_origin(annotation) is Annotated:
        annotation = get_args(annotation)[0]
    if get_origin(annotation) in (Union, types.UnionType):
        args = [a for a in get_args(annotation) if a is not type(None)]
        bare, _ = _bare(args[0]) if len(args) == 1 else (annotation, False)
        return bare, type(None) in get_args(annotation)
    return annotation, False


def _type(annotation: object) -> FieldType:
    annotation, _ = _bare(annotation)
    if get_origin(annotation) in (Union, types.UnionType):
        members = get_args(annotation)
        return "expression" if str in members else "object"
    if get_origin(annotation) is Literal:
        return "string"
    if get_origin(annotation) is list:
        return "list"
    simple = {bool: "boolean", int: "integer", float: "number", str: "string", dt.date: "date"}
    return simple.get(annotation, "object")


def _range(metadata: list, found_type: FieldType) -> str | None:
    """A field's bounds and sizes in words: > 0、< 1; 至少 1 个字符."""
    unit = "个字符" if found_type == "string" else "项"
    bounds = [text.format(getattr(m, name)) for m in metadata for kind, name, text in BOUNDS if isinstance(m, kind)]
    sizes = [text.format(getattr(m, name), unit) for m in metadata for kind, name, text in SIZES if isinstance(m, kind)]
    return "、".join(bounds + sizes) or None


def _example(title: str) -> dict:
    """formula vocab's example of this title as a formula object."""
    _, _, text, period, _, _ = next(e for e in EXAMPLES if e[0] == title)
    return {"text": text, "period": period}


_EXAMPLES = [
    (
        "weekly-kdj-rules",
        "周线 KDJ 形态，按规则卖出",
        "每周最后一个交易日，选出周线 KDJ 形态成立的股票，按 20 日涨幅买前 10 只；买进后只按规则卖：周线 J 下穿 K、"
        "跌 8% 止损。KDJ 公式原样贴进来，它定义了变量 C，检查会提醒一句：之后 C 指这个变量，不再是收盘价，这里本来就是这个意思。",
        {
            "filters": [{"name": "周线 KDJ 形态", "expr": _example("周线 KDJ 形态")}],
            "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],
            "top_n": 10,
            "period": "week",
            "pool": {"exclude_st": True, "min_list_days": 120},
            "sell": {
                "mode": "rules",
                "stop_loss": 0.08,
                "sell_when": {"name": "J 下穿 K", "expr": _example("J 下穿 K")},
            },
        },
    ),
    (
        "momentum-multi",
        "沪深 300 多因子动量",
        "每月月末在沪深 300 成分股里，按 60 日涨幅（权重 2）和 20 日波动（越小越好）打分，等权买前 10 只，单股不超过 15%。",
        {
            "factors": [
                {"name": "60 日涨幅", "expr": {"text": "C / REF(C, 60) - 1"}, "weight": 2},
                {"name": "20 日波动", "expr": {"text": "STD(C / REF(C, 1) - 1, 20)"}, "prefer": "low"},
            ],
            "top_n": 10,
            "period": "month",
            "max_weight": 0.15,
            "pool": {"index": "000300.SH", "exclude_st": True},
        },
    ),
    (
        "volume-price-any",
        "量价任一满足",
        "每周调仓：股价站上 20 日均线，并且放量或突破 60 日新高任一成立；按 5 日平均成交额排名买前 8 只，按总分加权。",
        {
            "filters": [
                {"name": "站上均线", "expr": {"text": "CLOSE > MA(CLOSE, 20)"}},
                {
                    "name": "量价",
                    "mode": "any",
                    "conditions": [
                        {"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}},
                        {"name": "突破新高", "expr": {"text": "CLOSE >= HHV(HIGH, 60)"}},
                    ],
                },
            ],
            "factors": [{"name": "5 日成交额", "expr": {"text": "MA(AMOUNT, 5)"}}],
            "top_n": 8,
            "weighting": "score",
        },
    ),
    (
        "formula-weights",
        "按成交额加权，带止损",
        "每周调仓，买 20 日涨幅前 20 只，按 20 日平均成交额分配权重；已持有的偏离目标 20% 以上才调整，跌 10% 止损。",
        {
            "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],
            "top_n": 20,
            "weighting": "formula",
            "formula": {"text": "MA(AMOUNT, 20)"},
            "band": 0.2,
            "sell": {"stop_loss": 0.1},
        },
    ),
]
FIELD_EXAMPLES = {  # a field's path -> a small piece of JSON showing it
    "universe": '"universe": {"text": "NOT EXCHANGE(\'BJ\')"}',
    "filters": '"filters": [{"name": "站上均线", "expr": {"text": "CLOSE > MA(CLOSE, 20)"}}]',
    "filters[]": '{"name": "量价", "mode": "any", "conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]}',
    "filters[].name": '"name": "站上均线"',
    "filters[].expr": '"expr": {"text": "CLOSE > MA(CLOSE, 20)"}',
    "filters[].enabled": '"enabled": false',
    "filters[].conditions": '"conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]',
    "filters[].mode": '"mode": "any"',
    "filters[].conditions[].name": '"name": "放量"',
    "filters[].conditions[].expr": '"expr": {"text": "VOL > 2 * MA(VOL, 5)"}',
    "filters[].conditions[].enabled": '"enabled": false',
    "factors": '"factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}]',
    "factors[].name": '"name": "20 日涨幅"',
    "factors[].expr": '"expr": {"text": "C / REF(C, 20) - 1"}',
    "factors[].prefer": '"prefer": "low"',
    "factors[].weight": '"weight": 2',
    "factors[].enabled": '"enabled": false',
    "top_n": '"top_n": 10',
    "backups": '"backups": 3',
    "period": '"period": "month"',
    "every": '"every": 2',
    "weighting": '"weighting": "score"',
    "formula": '"formula": {"text": "MA(AMOUNT, 20)"}',
    "band": '"band": 0.2',
    "anchor": '"anchor": "2024-01-02"',
    "hold_rank": '"hold_rank": 15',
    "max_weight": '"max_weight": 0.1',
    "pool": '"pool": {"index": "000300.SH", "exclude_st": true}',
    "pool.index": '"index": "000905.SH"',
    "pool.boards": '"boards": ["main", "chinext"]',
    "pool.exclude_st": '"exclude_st": true',
    "pool.exclude_delisting": '"exclude_delisting": true',
    "pool.min_list_days": '"min_list_days": 120',
    "pool.stocks": '"stocks": {"codes": ["600000.SH", "000001.SZ"]}',
    "pool.stocks.codes": '"codes": ["600000.SH", "000001.SZ"]',
    "pool.stocks.pool_id": '"pool_id": "p-1a2b3c4d"',
    "pool.stocks.pool_name": '"pool_name": "自选"',
    "sell": '"sell": {"stop_loss": 0.08}',
    "sell.mode": '"mode": "rules"',
    "sell.stop_loss": '"stop_loss": 0.08',
    "sell.take_profit": '"take_profit": 0.2',
    "sell.trailing_stop": '"trailing_stop": 0.1',
    "sell.max_hold_days": '"max_hold_days": 20',
    "sell.sell_when": '"sell_when": {"name": "跌破均线", "expr": {"text": "CLOSE < MA(CLOSE, 10)"}}',
    "sell.sell_when.name": '"name": "跌破均线"',
    "sell.sell_when.expr": '"expr": {"text": "CLOSE < MA(CLOSE, 10)"}',
    "sell.sell_when.enabled": '"enabled": false',
    "sell.keep_when": '"keep_when": {"name": "还在涨", "expr": {"text": "CLOSE > REF(CLOSE, 1)"}}',
    "sell.keep_when.name": '"name": "还在涨"',
    "sell.keep_when.expr": '"expr": {"text": "CLOSE > REF(CLOSE, 1)"}',
    "sell.keep_when.enabled": '"enabled": false',
    "sell.keep_over_stops": '"keep_over_stops": true',
    "sell.min_hold_days": '"min_hold_days": 5',
    "sell.cooldown_days": '"cooldown_days": 10',
    "filters[].conditions[]": '{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}',
    "factors[]": '{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}, "prefer": "high"}',
    "<formula>.text": '"text": "N:=20;\\nXG: CLOSE > MA(CLOSE, N);"',
    "<formula>.period": '"period": "week"',
    "<formula>.tree": '"tree": null',
}
