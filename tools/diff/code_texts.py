"""Strategy texts and files for the cases of strategy_code_check and strategy_import_preview (code_fixtures): written
by hand, at least one for each thing the reading tells apart, and made at random (a fixed seed), then broken as people
break them: a character gone or added, a comma, a bracket or a quote of the wrong kind, a number or a word JSON does not
write. None of them fails Python.
"""

from __future__ import annotations

import json
import random

BASE = {"factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}], "top_n": 5}
FULL = {
    "universe": ["NOT", "exchange@BJ"],
    "filters": [
        {"name": "上涨", "expr": {"text": "C > O"}},
        {
            "name": "量价",
            "mode": "any",
            "conditions": [
                {"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)", "period": "week"}},
                {"name": "新高", "expr": ["GE", "adj_close", ["MAX", "adj_close", 60]], "enabled": False},
            ],
        },
    ],
    "factors": [
        {"name": "60 日涨幅", "expr": {"text": "C / REF(C, 60) - 1"}, "weight": 2},
        {"name": "成交额", "expr": "amount", "prefer": "low"},
    ],
    "top_n": 10,
    "backups": 3,
    "period": "month",
    "every": 2,
    "weighting": "formula",
    "formula": {"text": "MA(AMOUNT, 20)"},
    "band": 0.2,
    "anchor": "2024-01-02",
    "hold_rank": 15,
    "max_weight": 0.15,
    "pool": {"index": "000300.SH", "exclude_st": True, "min_list_days": 60},
    "sell": {
        "stop_loss": 0.08,
        "take_profit": 0.3,
        "trailing_stop": 0.1,
        "max_hold_days": 60,
        "sell_when": {"name": "跌破", "expr": {"text": "C < MA(C, 10)"}},
        "min_hold_days": 5,
        "cooldown_days": 3,
    },
}


def text(value: object, **options) -> str:
    return json.dumps(value, ensure_ascii=False, **options)


def changed(**changes) -> str:
    """BASE with other fields."""
    return text(BASE | changes)


def factor(expr: object, **changes) -> str:
    """BASE with the one factor expr."""
    return changed(factors=[{"name": "a", "expr": expr} | changes])


def _filter(expr: object, **changes) -> str:
    """BASE with the one filter expr."""
    return changed(filters=[{"name": "a", "expr": expr} | changes])


def _syntax() -> list[str]:
    """Slips in the JSON itself."""
    whole = text(FULL, indent=2)
    found = ["", " \n\t", "null", "5", '"x"', "[]", "[{}]", "true", "{}", "\ufeff{}", "{}\n\n", "{} x", "{}}", "{},"]
    found += ["```json\n{}\n```", "```\n{}", "{}\n```", "x{}", "{", "[", '{"a', '{"a"', '{"a":', '{"a": 1', '{"a": 1,']
    found += ['{"top_n": 5,}', '{"filters": [1,]}', '{"filters": [,]}', '{"top_n": 5,, "every": 1}', '{,"top_n": 5}']
    found += ['{"top_n": 5 "every": 1}', '{"top_n" 5}', '{"top_n":: 5}', '{"filters": [1 2]}', '{"top_n": }']
    found += ["{top_n: 5}", "{'top_n': 5}", "{'top_n': 'it\\'s'}", "{“top_n”: 5}", '{"top_n”: 5}', "{‘top_n’: 5}"]
    found += [
        '{"top_n"：5}',
        '{"top_n": 5，"every": 1}',
        '{"filters": 【】}',
        '｛"top_n": 5｝',
        '{"top_n": 5；}',
        "{、}",
    ]
    found += ['{"top_n": 5} // 注释', '{"top_n": 5 /* 五 */}', '{"top_n": 5} # x', "// x\n{}", "/* x", "{/", '{"a": /}']
    found += [
        f'{{"top_n": {word}}}' for word in ("True", "False", "None", "NULL", "nan", "NaN", "Infinity", "-Infinity")
    ]
    found += [
        f'{{"top_n": {word}}}' for word in ("undefined", "TRUE", "yes", "null5", "tru", "五", "inf", "-inf", "是")
    ]
    numbers = (
        "+5",
        "05",
        "-05",
        "5.",
        ".5",
        "-.5",
        "1_000",
        "1,000",
        "5%",
        "10.5%",
        "-5%",
        "0x1F",
        "0x1f%",
        "0xffffffffffffffffffff",
        "-0x1000000000000000000000000%",
        "1e5",
        "1E+5",
    )
    numbers += ("1e", "1e+", "--5", "-", "5a", "5.5.5", "1e999", "-1e999", "1e-999", "0.10", "00", "0", "-0", "-0.0")
    numbers += (
        "1.0e2",
        "12345678901234567890",
        "0999999999999999999999999",
        "01e999",
        "5万",
        "５",
        "½",
        "1_",
        "_1",
        "0b1",
    )
    numbers += ("1e999x", "1e999_", "1e999.5", "-1e9999px")  # beyond any float, and running on
    numbers += ("35%", "57%", "70%", "6.2%", "17.5%")  # not what 0.01 times them gives
    numbers += (hex(10**4300 - 1),)  # the longest whose decimal digits Python writes
    numbers += ("0o7", "0x", "0xg", "1e5.5", "5%%", "0.1f", "10px", "1 000", "- 5", "+-5", "+.5e1", "0.1.", "1..2", "+")
    found += [f'{{"max_weight": {number}}}' for number in numbers]
    found += [f"[{number}]" for number in numbers[:12]]
    strings = (
        '"a\nb"',
        '"a\r\nb"',
        '"a\rb"',
        '"a\tb"',
        '"a\\qb"',
        '"a\\u12"',
        '"a\\u12g4"',
        '"a\\u+123"',
        '"\\ud83d\\ude00"',
        '"a\\',
        '"\\u0000"',
        '"\\/\\b"',
    )
    strings += (
        '"\\u4e2d"',
        "'a\"b'",
        "'a\nb'",
        '"a\u2028b"',
        '"\x7f"',
        '"\x01"',
        '"a""b"',
        '"a" "b"',
        '"\\x41"',
        '"\\\n"',
    )
    found += [f'{{"universe": {string}, "top_n": 5}}' for string in strings]
    found += [f"{{{string}: 1}}" for string in strings[:12]]
    found += ['"a\\', '{"universe": "a\\']  # the text ends in the middle of an escape
    found += ['{"top_n": 5, "top_n": 6}', '{"a": {"b": 1, "b": 2}}', '{"a": 1, "\\u0061": 2, "a": 3}', '{"": 1, "": 2}']
    found += [whole.replace(",\n", "\n", 1), whole.replace('"', "'"), whole.replace("\n", "\r\n") + ",", whole[:-1]]
    found += [whole.replace("\n", "\r").replace(": 10", ": 010"), whole.replace("null", "None").replace("true", "True")]
    found += ["[" * 200 + "]" * 200, "[" * 201 + "]" * 201, '{"a":' * 250, "{}" + " " * 199_998, "{}" + " " * 199_999]
    found += [
        '{"名字": "😀", "😀": 05, "b": .5}',
        '{"a": "😀", b: 1}',
        '{"a": {]}',
        '{"a": [}',
        "(1)",
        '{"a": (1)}',
        "{}\x00",
        "\x0c{}",
    ]
    return found


def _structure() -> list[str]:
    """Keys, types, choices and ranges."""
    tops = (
        "strategy",
        "execution",
        "name",
        "note",
        "id",
        "topn",
        "Top_N",
        "持有只数",
        "filter",
        "zzz",
        "selll",
        "",
        "权重",
    )
    found = [changed(**{key: 1}) for key in tops]
    values = (
        None,
        True,
        False,
        0,
        -1,
        1,
        2.5,
        5.0,
        1e300,
        "5",
        " 7 ",
        "５",
        "٣",
        "007",
        "-0",
        "-5",
        "x",
        "",
        "true",
        "5.5",
    )
    values += (
        "False",
        "1e3",
        [],
        [1],
        {},
        {"a": 1},
        "x" * 20,
        "x" * 21,
        "x" * 30,
        10**18,
        "2024-01-02",
        "week",
        0.5,
        1.0,
        "１.５",
    )
    for key in ("top_n", "max_weight", "period", "anchor", "filters", "factors", "universe", "formula", "pool", "sell"):
        found += [changed(**{key: value}) for value in values if _answered(key, value)]
    for key in ("exclude_st", "min_list_days", "index", "boards", "stocks"):
        found += [changed(pool={key: value}) for value in values if _answered(key, value)]
    for key in ("mode", "stop_loss", "max_hold_days", "sell_when", "keep_over_stops", "cooldown_days"):
        found += [changed(sell={key: value}) for value in values if _answered(key, value)]
    found += [changed(period=value) for value in ("weekly", "每周", "周", "Month", "daily", "days", "每 月")]
    found += [changed(weighting=value) for value in ("equals", "等权", "score ", "Formula")]
    found += [
        changed(pool={"index": v}) for v in ("沪深300", "沪深 300", "000300", "000300.sh", "399300.SZ", "all", "全A")
    ]
    found += [
        changed(pool={"boards": v}) for v in (["mian"], ["主板"], ["main", "main"], ["main", 5], [None], ["创业板"])
    ]
    found += [
        changed(pool={"stocks": v}) for v in ({"codes": []}, {"codes": ["60000"]}, {"codes": ["600000.SH"] * 2}, {})
    ]
    found += [changed(pool={"stocks": {"codes": ["600000.SH"], "pool_id": v}}) for v in ("", 5, "p-1")]
    found += [changed(pool={"stocks": {"codes": ["600010.SH", "600999.SH"]}}), changed(pool={"stocks": {"code": []}})]
    found += [
        changed(sell={"mode": "rule"}),
        changed(sell={"stoploss": 0.1}),
        changed(sell={"止损": 0.1}),
        changed(sell={"mode": "按规则"}),
    ]
    items = (
        {},
        {"name": "a"},
        {"expr": "close"},
        {"name": "", "expr": "close"},
        {"name": 5, "expr": "close"},
        5,
        "x",
        [],
    )
    items += (
        {"name": "a", "expr": "close", "expresion": 1},
        {"name": "a", "expr": "close", "名字": 1},
        {"name": "a", "conditions": []},
    )
    items += (
        {"name": "a", "conditions": [{}]},
        {"name": "a", "conditions": 5},
        {"name": "a", "conditions": [], "expr": "close"},
    )
    items += (
        {"conditions": [{"name": "b"}], "mode": "al"},
        {"name": "a", "conditions": [{"name": "b", "expr": "is_st", "mode": 1}]},
    )
    items += ({"name": "a", "expr": "is_st", "enabled": "yes"}, {"name": "a", "expr": "is_st", "enabled": " TRUE "})
    found += [text(BASE | {"filters": [item]}) for item in items] + [
        text({"top_n": 5, "factors": [item]}) for item in items
    ]
    found += [text(BASE | {"filters": [items[0], items[6], items[8]], "zz": 1, "top_n": "5"}, indent=2)]
    found += [changed(formula={"text": v}) for v in (5, None, "", "x" * 20_001)] + [
        changed(formula={"tekst": "C"}),
        changed(formula={}),
    ]
    found += [factor({"text": "C", "period": v}) for v in ("daily", "日线", "weekly", 5, None)]
    found += [factor({"text": "C", "tree": 5}), factor({"text": "C", "tree": "close"}), factor({"公式文字": "C"})]
    found += ['{"factors": [{"name": "\\ud83d\\ude00", "expr": "clos"}]}', text(BASE, indent="\t"), text(FULL)]
    return found


def _answered(key: str, value: object) -> bool:
    """Whether Python answers: it fails on a choice that is a list or an object."""
    return not (isinstance(value, (list, dict)) and key in ("period", "index", "mode"))


def _formulas() -> list[str]:
    """Formulas' errors and warnings, and where they are written."""
    formulas = [
        "C >",
        "C > O)",
        "(C",
        "MA(C)",
        "MA(C, 0)",
        "MA(C, 20",
        "FOO(C, 5)",
        "CLOS > O",
        "C > MA(CLSE, 5)",
        "ma(c, 5)",
    ]
    formulas += [
        "C := 5; C > O",
        "N:=20;\nXG: C > MA(C, N);",
        "A: C;\nB: O;",
        "A: C > O; B: A;",
        "C ＞ O",
        "C > O；",
        "C = O",
    ]
    formulas += [
        "C ! O",
        "",
        "  ",
        ";",
        "1",
        "C / 0",
        "REF(C, C)",
        "REF(C, -1)",
        "C > O AND",
        "NOT C > O",
        "'x'",
        "EXCHANGE('BJ')",
    ]
    formulas += [
        "{注释} C > O",
        "{没有结尾 C",
        "C >\n  MA(CLSE, 5)",
        "C > 😀",
        "MA(C, 5) > MA(C, 5)",
        "CROSS(C, MA(C, 5))",
        "C > 1e999",
    ]
    formulas += [
        "IF(C > O, 1, 0)",
        "BARSLAST(C > O)",
        "SMA(C, 5, 6)",
        "C > O; C < O",
        "MA(C, 1.5)",
        "XG:=C > O",
        'C\t> "O"',
    ]
    formulas += [
        "CLOSE[1]",
        "C.D",
        "C > O and C > 1",
        "HHV(HIGHT, 60)",
        "VOLUME > 0",
        "WINNER(C)",
        "DYNAINFO(7)",
        "中文 > 5",
    ]
    found = [_filter({"text": formula}) for formula in formulas] + [factor({"text": formula}) for formula in formulas]
    found += [changed(universe={"text": formula}) for formula in formulas[::3]]
    found += [
        changed(formula={"text": f}, weighting="formula") for f in ("C >", "C > O", "MA(AMOUNT, 20)", "AMONT", "1")
    ]
    found += [
        changed(sell={"sell_when": {"name": "a", "expr": {"text": f}}})
        for f in ("C", "C < O", "C <", "HOLDCOST > C", "BUYPRICE")
    ]
    found += [
        changed(sell={"keep_when": {"name": "a", "expr": {"text": f}}})
        for f in ("C", "C > O", "C <", "C > MA(CLSE, 3)")
    ]
    escaped = (
        '{"filters": [{"name": "a", "expr": {"text": "C \\u003e\\n MA(CLSE, 5)"}}], '
        '"factors": [{"name": "b", "expr": "%s"}]}'
    )
    found += [
        escaped % "close",
        escaped.replace("CLSE", "CLS\\u0045") % "close",
        escaped.replace("CLSE", "\\ud83d\\ude00") % "x",
    ]
    found += [escaped.replace("CLSE", "CLSE\\t") % "close", escaped.replace("C \\u003e", "{😀} C >") % "close"]
    periods = ("day", "week", "month")
    found += [
        text(BASE | {"period": p, "filters": [{"name": "a", "expr": {"text": "C > O", "period": q}}]})
        for p in periods
        for q in periods
    ]
    return found


def _rules() -> list[str]:
    """Field names, expression trees and the rules across fields."""
    names = (
        "clos",
        "CLOSE",
        "C / REF(C, 20) - 1",
        "close > open",
        "Close",
        "adj-close",
        "exchange@BJ",
        "exchange@XX",
        "MA",
        "收盘价",
    )
    names += (
        "close ",
        "",
        "zzzz",
        "volume@",
        "is_st",
        "index@000300",
        "C",
        "a.b",
        "é",
        "É",
        "A1_",
        "ÀB",
        "ⅫA",
        "Ａ",
        "tradestatus",
    )
    found = [factor(name) for name in names] + [_filter(name) for name in names]
    trees = (
        ["GT", "close", 5],
        ["GT", "clos", 5],
        ["MA", "close"],
        ["MA", "close", 0],
        ["FOO", "close"],
        [],
        ["MA"],
        [["MA"]],
    )
    trees += (
        ["MA", "close", 5.0],
        ["MA", "close", "5"],
        ["GT", "close", ["MA", "clse", 20]],
        ["GT", "close", None],
        ["AND", "close", True],
    )
    trees += (
        ["REF", "close", 5000],
        ["REF", ["REF", "close", 900], 900],
        ["NOT", "close"],
        ["GT", ["MA", "CLOSE", 5], 1],
        ["REF", "close", -1],
    )
    trees += (
        ["EMA", "close", 20],
        ["GT", "close", {"text": "C"}],
        ["ADD", "close"],
        ["MAX", "close", 5, 6],
        ["SUM", "is_st", 5],
        [5],
    )
    found += [factor(tree) for tree in trees] + [_filter(tree) for tree in trees]
    found += [
        changed(universe=v) for v in ("is_st", "close", "zz", ["NOT", "exchange@BJ"], ["NOT", "close"], ["HAS", "x"])
    ]
    found += [
        changed(formula="amount"),
        changed(formula="amount", weighting="formula"),
        changed(weighting="formula"),
        changed(weighting="score"),
    ]
    found += [
        text({}),
        text({"top_n": 5}),
        text({"weighting": "score"}),
        text({"factors": BASE["factors"]}),
        text({"hold_rank": 5}),
    ]
    found += (
        [changed(hold_rank=n) for n in (3, 5, 6)]
        + [changed(backups=n) for n in (0, 5)]
        + [text({"backups": 2}), text({"max_weight": 0.5})]
    )
    found += [changed(factors=[BASE["factors"][0]] * 2), changed(filters=[{"name": "a", "expr": "is_st"}] * 2)]
    group = {"name": "g", "conditions": [{"name": "a", "expr": "is_st"}, {"name": "a", "expr": "is_st"}]}
    found += [changed(filters=[group]), changed(filters=[group, {"name": "g", "expr": "is_st"}])]
    found += [
        changed(pool={"index": "000300.SH", "stocks": {"codes": ["600010.SH"]}}),
        changed(pool={"index": "000905.SH"}),
    ]
    found += [
        changed(pool={"index": "000852.SH"}),
        changed(pool={"index": "000906.SH"}),
        changed(anchor="1800-01-01"),
        changed(anchor="2100-01-01"),
    ]
    found += [
        changed(sell={"mode": "rules"}),
        changed(sell={"mode": "rules", "stop_loss": 0.1}, hold_rank=10),
        changed(band=0.1),
        changed(every=9),
    ]
    found += [
        factor("clos", weight=0),
        factor({"text": "CLSE"}, weight=0),
        changed(filters=[{"name": "a", "expr": {"text": "C"}}], hold_rank=1),
    ]
    found += [changed(universe={"text": "CLSE > 1"}, hold_rank=1, factors=[{"name": "a", "expr": "clos"}])]
    return found


def _sanity() -> list[str]:
    """Valid strategies that a user hardly means."""
    off = {"name": "a", "expr": "is_st", "enabled": False}
    found = [
        changed(filters=[off]),
        changed(filters=[off, off | {"name": "b"}]),
        changed(factors=[off | {"expr": "close"}]),
    ]
    found += [
        changed(filters=[{"name": "g", "conditions": [off]}]),
        changed(filters=[{"name": "g", "conditions": [off], "enabled": False}]),
    ]
    found += [
        changed(max_weight=w, top_n=n)
        for w in (0.1, 0.2, 0.05, 0.19999999999, 0.333333, 0.999999999)
        for n in (1, 3, 5, 1000)
    ]
    found += [
        changed(band=b)
        for b in (0, 0.5, 1, 1.0, 1.5, 20, 100.0, 1e30, 0.999, 100.78125, 12.3456785, 1e16, 33.33333349999)
    ]
    for key in ("stop_loss", "trailing_stop"):
        found += [changed(sell={key: v}) for v in (0.01, 0.0199, 0.02, 0.3, 0.5, 0.99)]
    found += [changed(sell={"take_profit": v}) for v in (0.001, 0.02, 1.9, 2, 2.0, 20, 20.5, 8, 1e30, 100.7812505)]
    found += [changed(sell={"min_hold_days": a, "max_hold_days": b}) for a, b in ((5, 5), (6, 5), (4, 5), (10**18, 5))]
    keep = {"name": "k", "expr": {"text": "C > O"}}
    rules = {"mode": "rules", "keep_when": keep}
    found += [
        changed(sell=sell)
        for sell in (rules, rules | {"stop_loss": 0.1}, rules | {"keep_over_stops": True, "stop_loss": 0.1})
    ]
    found += [
        changed(sell=rules | {"sell_when": keep | {"enabled": enabled}, "stop_loss": 0.1}) for enabled in (True, False)
    ]
    found += [
        changed(sell={"keep_over_stops": True}),
        changed(sell={"keep_over_stops": True, "keep_when": keep | {"enabled": False}}),
    ]
    found += [factor(["REF", "close", n]) for n in (700, 781, 782, 783, 784, 1000, 10**17)]
    found += [
        _filter(["GT", "close", ["REF", "close", 900]]),
        factor({"text": "MA(C, 150)", "period": "week"}),
        factor("exchange@SH"),
    ]
    found += [
        changed(weighting="formula", formula={"text": "MA(AMOUNT, 900)"}),
        factor({"text": "EMA(C, 900)"}),
        factor(["REF", "close", 900], enabled=False),
    ]
    found += [
        changed(sell={name: {"name": name, "expr": {"text": "C > REF(C, 60)", "period": "month"}}})
        for name in ("sell_when", "keep_when")
    ]
    found += [changed(pool={"stocks": {"codes": [f"6009{n:02d}.SH" for n in range(25)]}})]
    return found


def _choices(rng: random.Random) -> dict:
    """A random strategy, mostly valid."""
    odd = rng.random() < 0.35

    def pick(*values, bad=()):
        return rng.choice(bad) if bad and odd and rng.random() < 0.25 else rng.choice(values)

    def expr():
        formulas = (
            "C > O",
            "C > MA(C, 20)",
            "CROSS(MA(C, 5), MA(C, 10))",
            "VOL > 2 * MA(VOL, 5)",
            "C",
            "MA(AMOUNT, 20)",
            "J:=C;\nJ > O",
        )
        broken = ("C >", "CLSE > O", "MA(C)", "FOO(C, 1)", "C > O)", "MA(C, 0) > 1")
        if rng.random() < 0.2:
            return pick(
                "close",
                "is_st",
                "amount",
                ["GT", "close", "open"],
                ["MA", "close", 20],
                bad=("clos", "C > O", ["MA"], 5),
            )
        found = {"text": pick(*formulas, bad=broken)}
        return found | ({"period": pick("day", "week", "month", bad=("weekly", 5))} if rng.random() < 0.3 else {})

    def condition(name):
        found = {"name": pick(name, f"条件{name}", bad=("", 5)), "expr": expr()}
        return found | ({"enabled": pick(True, False, bad=("false", 0))} if rng.random() < 0.2 else {})

    def item(name):
        if rng.random() < 0.7:
            return condition(name)
        return {
            "name": name,
            "mode": pick("all", "any", bad=("or",)),
            "conditions": [condition(c) for c in "xy"[: rng.randint(1, 2)]],
        }

    def scored(name):
        return condition(name) | rng.choice(
            ({}, {"weight": pick(1, 2.5, bad=(0, "2"))}, {"prefer": pick("high", "low", bad=("lower",))})
        )

    parts = {
        "filters": lambda: [item(name) for name in "abc"[: rng.randint(0, 3)]],
        "factors": lambda: [scored(name) for name in "pqr"[: rng.randint(1, 3)]],
        "top_n": lambda: pick(1, 5, 10, 300, bad=(0, "5", 5.0, None)),
        "period": lambda: pick("day", "week", "month", bad=("weekly", "每周")),
        "every": lambda: pick(1, 2, 3, bad=(0, 1.5)),
        "weighting": lambda: pick("equal", "score", bad=("formula", "rank")),
        "band": lambda: pick(0.1, 0.5, 5, 20),
        "hold_rank": lambda: pick(1, 20, 400),
        "max_weight": lambda: pick(0.05, 0.1, 0.5, bad=(1, 10, "0.1")),
        "pool": lambda: {
            "index": pick("000300.SH", "000905.SH", None, bad=("沪深300",)),
            "exclude_st": pick(True, False, bad=("true",)),
        },
        "sell": lambda: {
            "mode": pick("rebalance", "rules"),
            "stop_loss": pick(0.01, 0.08, 0.6, None, bad=(8, 0)),
            "take_profit": pick(0.01, 0.2, 20, None),
            "max_hold_days": pick(3, 20, None),
            "min_hold_days": pick(3, 5, None),
        },
        "sell2": lambda: {
            "sell_when": condition("s"),
            "keep_when": condition("k"),
            "keep_over_stops": pick(True, False),
        },
    }
    found = {}
    for key, make in parts.items():
        if rng.random() < (0.85 if key in ("factors", "top_n") else 0.35):
            found[key.removesuffix("2")] = make()
    if odd and rng.random() < 0.2:
        found[rng.choice(("topn", "name", "过滤", "sel"))] = 1
    return found


PIECES = (
    ",",
    ":",
    "{",
    "}",
    "[",
    "]",
    '"',
    "'",
    "“",
    "”",
    "，",
    "：",
    "｛",
    "】",
    "//x\n",
    "/*",
    "\\",
    "\\u4e",
    "\n",
    "0",
    ".",
    "-",
    "%",
    "x",
)
PIECES += (
    "5",
    "e",
    "True",
    "None",
    "NaN",
    "# ",
    "```",
    "😀",
    "\t",
    "+",
    "_",
    "...",
    "；",
    "null",
    "(",
    ")",
    '""',
    "\\n",
    "\x00",
    "\u3000",
    "\xa0",
)


def _broken(rng: random.Random, whole: str) -> str:
    """The text with one to three changes a hand or a chat makes."""
    for _ in range(rng.randint(1, 3)):
        at = rng.randrange(len(whole) + 1)
        change = rng.randrange(4)
        if change == 0:
            whole = whole[:at] + whole[at + rng.randint(1, 3) :]
        elif change == 1:
            whole = whole[:at] + rng.choice(PIECES) + whole[at:]
        elif change == 2:
            whole = whole[:at] + rng.choice(PIECES) + whole[at + 1 :]
        else:  # a mark of the text written otherwise, wherever the next one is
            mark, other = rng.choice(
                (('"', "'"), (",", ""), (",", ",,"), (":", "："), (",", "，"), ("}", ""), ("]", "}"), ("true", "True"))
            )
            found = whole.find(mark, at)
            whole = whole if found < 0 else whole[:found] + other + whole[found + len(mark) :]
    return whole


def made(count: int, seed: int) -> list[str]:
    """Random strategies as text, two of three broken."""
    rng = random.Random(seed)
    found = []
    for n in range(count):
        strategy = _choices(rng)
        keys = rng.sample(list(strategy), len(strategy))  # in any order
        whole = text({key: strategy[key] for key in keys}, indent=rng.choice((None, 2)))
        found.append(_broken(rng, whole) if n % 3 else whole)
    return found


def by_hand() -> list[str]:
    return _syntax() + _structure() + _formulas() + _rules() + _sanity()


def files() -> list[tuple[str, str]]:
    """Strategy files by hand, each with its name: one strategy, arrays, wrappers and round 2 files."""
    one = text(BASE)
    names = (
        "a.json",
        "a.tar.json",
        ".json",
        "x.",
        "",
        ".",
        "..",
        "d/a.json",
        "d/",
        "/",
        "...",
        "a..json",
        " .json",
        "é.json",
    )
    names += ("a", "动量.wqstrategy", "a/./", "a/..")
    names += ("//x.y", "///x.y", "C:x.y", "C:/x.y", "C:\\a\\x.y", "C:", "a:b:c.y")  # Windows: drives and shares
    names += ("\\\\srv\\x.y", "\\\\srv\\share\\x.y", "//srv/share", "\\\\?\\C:\\x.y", "\\\\?\\UNC\\srv\\share\\x.y")
    found = [(one, name) for name in names]
    wrapped = {"name": "新策略", "strategy": BASE}
    old = {"note": "第一版", "strategy": BASE | {"top_n": 3}}
    odd = [
        {"name": v, "strategy": BASE}
        for v in ("", "  ", " 甲 ", "\u3000", 5, None, [1], "demo-csi300", "动量", "沪深300精选")
    ]
    odd += [wrapped | {"mode": v} for v in ("form", "code", "Form", None, 5, ["form"])]
    odd += [wrapped | {"note": v} for v in ("说明", "", None, 5, {})]
    odd += [
        wrapped | {"history": v}
        for v in ([], [old], [old, old], None, {}, 5, [5], [{}], [{"strategy": 5}], [old | {"nota": 1}])
    ]
    odd += [
        wrapped | {"history": [{"strategy": {"top_n": "x"}}, old]},
        wrapped | {"history": [old | {"code": "{}"}], "notes": 1},
    ]
    odd += [wrapped | {key: 1} for key in ("nane", "zzz", "version", "strateg")] + [
        {"strategy": {}},
        {"strategy": {"top_n": 0}},
    ]
    odd += [
        {"strategy": {"top_n": 0}, "note": 5, "mode": "x", "name": 5, "history": 5, "z": 1},
        {"strategy": 5, "top_n": 5},
    ]
    many = [BASE, wrapped, FULL, wrapped, 5, None, [], "x", {}, {"strategy": "x"}, {"strategy": {"topn": 5}}]
    values = [
        *odd,
        many,
        odd,
        [],
        [1],
        5,
        None,
        "x",
        True,
        {},
        [BASE] * 3,
        [{"name": "a (2)", "strategy": BASE}, *[{"name": "a", "strategy": BASE}] * 3],
    ]
    code = text(BASE, indent=2)
    versions = (
        [],
        5,
        None,
        [5],
        [{}],
        [{"strategy": BASE}],
        [{"strategy": BASE, "code": code}],
        [{"strategy": BASE, "code": "{"}],
    )
    versions += (
        [{"strategy": BASE, "code": text(FULL)}],
        [{"strategy": BASE, "code": code}, {"strategy": FULL, "note": "二"}],
    )
    versions += (
        [{"strategy": FULL}, {"strategy": BASE, "code": code}],
        [{"strategy": {"top_n": 0}, "code": code}],
        [{"strategy": BASE, "code": 5}],
    )
    values += [{"format": 1, "id": "a", "name": name, "versions": v} for v in versions for name in ("旧策略", " q ")]
    values += [{"format": 1}, {"format": 1, "name": 5, "versions": [{"strategy": BASE}]}, FULL | {"format": 2}]
    for value in values:
        found += [(text(value), "文件.json"), (text(value, indent=2), "文件.json")]
    found += [
        (broken, "坏.json")
        for broken in ("", "[", "[{}", "{} x", "[{},]", "{'a': 1}", '[{"a": 1, "a": 2}]', "```json\n[]\n```")
    ]
    found += [("😀" + one, "a.json"), ('[{"name": "😀", "strategy": {"topn": 5}}, {"topn": 5}]', "a.json")]
    found += [(text([1] * 500), "a.json"), (text([1] * 501), "a.json"), (" " * (2 * 1024 * 1024 + 1), "a.json")]
    found += [(" " * 2_150_000, "a.json")]  # 2.1 MB in 1024s, 2.0 in anything larger
    found += [("[]" + " " * 199_998, "a.json"), ("[]" + " " * 199_999, "a.json")]
    return found


def made_files(count: int, seed: int) -> list[tuple[str, str]]:
    """Random files of several strategies, bare and wrapped, one of two broken."""
    rng = random.Random(seed)
    found = []
    for n in range(count):
        items = []
        for _ in range(rng.randint(1, 4)):
            strategy = _choices(rng)
            wrapper = {"name": rng.choice("甲乙丙"), "mode": rng.choice(("form", "code")), "strategy": strategy}
            history = {"history": [{"note": "旧", "strategy": _choices(rng)} for _ in range(rng.randint(0, 2))]}
            items.append(rng.choice((strategy, wrapper, wrapper | history)))
        whole = text(items, indent=rng.choice((None, 2)))
        found.append((_broken(rng, whole) if n % 2 else whole, "一组.json"))
    return found
