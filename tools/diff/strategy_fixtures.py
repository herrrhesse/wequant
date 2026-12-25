"""Fixtures for wq-core's strategies, executions and backtests: forms hand-picked for each rule, every example strategy,
and forms drawn from a fixed seed, with what Python's from_form answers for each (the canonical form, key and hash, or
the errors). core_fixtures writes them into its directory; values are tokens as there (core_fixtures.encode).

A form beyond the App's limits is marked app_limit, the place of the field at fault, by a rule of its own here (decimal
places of a rate as written, amounts in yuan), so the Rust tests know where the App refuses what Python accepts. A
backtest has Python's answer there too: the App still reads it in a record.
"""

from __future__ import annotations

import random
from decimal import Decimal

from tools.demo_home import STRATEGIES as DEMO
from tools.diff.core_fixtures import _nested, _random_form, _random_formula, encode
from wequant.account.execution import Execution
from wequant.backtest import Backtest
from wequant.canonical import canonical
from wequant.data.indexes import INDEXES
from wequant.expr import ExprError
from wequant.service.code_reference import _EXAMPLES
from wequant.service.templates import TEMPLATES
from wequant.strategy import SpecError, SpecErrors, Strategy, parse_form, weight_shares
from wequant.strategy.form import identity
from wequant.strategy.library import strategy_hash
from wequant.strategy.summary import sentence, summary

# the App's limits (wq-core account/execution.rs)
MAX_RATE_PLACES, MAX_BPS_PLACES, MAX_MIN_COMMISSION, MAX_CASH = 18, 14, 1e12, 1e12
VALUES = (0, 1, 5, 999, 1_000_000, 123_456_789, 10**15, 2**62, 2**63 - 1)  # trade values in 厘 for commission()


def documents(rng: random.Random) -> dict[str, list]:
    """The fixture documents by file name."""
    return {
        "strategies.json": [_strategy_case(form) for form in _strategies(rng)],
        "executions.json": [_execution_case(form) for form in _executions(rng)],
        "backtests.json": [_backtest_case(form) for form in _backtests(rng)],
        "sums.json": [{"values": [repr(x) for x in values], "sum": repr(sum(values))} for values in _sums(rng)],
    }


def examples() -> list[tuple[str, dict]]:
    """Every example strategy by name: the templates, the code reference's examples and the demo home's."""
    found = [(f"template:{id}", form) for id, (_, _, form) in TEMPLATES.items()]
    found += [(f"example:{id}", form) for id, _, _, form in _EXAMPLES]
    return found + [(f"demo:{id}", form) for id, (_, form) in DEMO.items()]


def _strategy_case(form: object) -> dict:
    case = {"form": encode(form)}
    try:
        strategy = Strategy.from_form(form)
    except RecursionError:
        return case | {"recursion": True}
    except (SpecError, SpecErrors, ExprError, ValueError) as error:
        return case | {"error": _error(error)}
    shares = [[name, repr(share)] for name, share in weight_shares(strategy).items()]
    return case | {
        "canonical": encode(strategy.form),
        "key": strategy.key,
        "identity": canonical(identity(strategy.form)),
        "hash": strategy_hash(strategy),
        "shares": shares,
        "summary": _summary(strategy),
    }


def _summary(strategy: Strategy) -> dict:
    """The Chinese sentence and each fragment: its fields, text and params, a float as its repr."""
    parts = summary(strategy)
    told = [[p.loc, p.text, [[name, repr(value)] for name, value in p.params.items()]] for p in parts]
    return {"text": sentence(parts), "parts": told}


def _execution_case(form: object) -> dict:
    case = {"form": encode(form)}
    try:
        execution = parse_form(Execution, form)
    except (SpecError, SpecErrors, ValueError) as error:
        return case | {"error": _error(error)}
    if _beyond(execution) is not None:
        return case | {"app_limit": [_beyond(execution)]}
    costs = [[value, execution.commission(value), execution.slippage(value)] for value in VALUES]
    return case | {"canonical": encode(execution.to_dict()), "costs": [[str(n) for n in row] for row in costs]}


def _backtest_case(form: object) -> dict:
    case = {"form": encode(form)}
    try:
        backtest = Backtest.from_form(form)
    except RecursionError:
        return case | {"recursion": True}
    except (SpecError, SpecErrors, ExprError, ValueError) as error:
        execution = form.get("execution") if isinstance(form, dict) else None
        beyond = _beyond(_execution_or_none(execution))
        return case | {"error": _error(error)} | ({"app_limit": ["execution", beyond]} if beyond else {})
    case |= {"canonical": encode(backtest.form), "key": backtest.key}
    if _beyond(backtest.execution) is not None:
        return case | {"app_limit": ["execution", _beyond(backtest.execution)]}
    if backtest.cash > MAX_CASH:
        return case | {"app_limit": ["cash"]}
    return case


def _execution_or_none(form: object) -> Execution | None:
    try:
        return parse_form(Execution, form if form is not None else {})
    except (SpecError, SpecErrors, ValueError):
        return None


def _beyond(execution: Execution | None) -> str | None:
    """The field of an execution beyond the App's limits, by the decimal each number is written as."""
    if execution is None:
        return None
    places = lambda x: max(0, -Decimal(repr(float(x))).normalize().as_tuple().exponent)  # noqa: E731
    if places(execution.commission_rate) > MAX_RATE_PLACES:
        return "commission_rate"
    if places(execution.slippage_bps) > MAX_BPS_PLACES:
        return "slippage_bps"
    if execution.min_commission > MAX_MIN_COMMISSION:
        return "min_commission"
    return None


def _error(error: Exception) -> dict:
    """The exception's type, and for a description's errors each one's fields and text."""
    if isinstance(error, SpecError | SpecErrors):
        errors = [
            {
                "code": e.code,
                "loc": list(e.loc),
                "message": e.message,
                "path": list(e.path),
                "position": e.position,
                "text": str(e),
            }
            for e in error.errors
        ]
        return {"type": type(error).__name__, "complete": error.complete, "errors": errors}
    return {"type": type(error).__name__, "code": getattr(error, "code", None), "message": str(error)}


# ------------------------------------------------------------ strategies

COND = [["GT", "close", ["MA", "close", 20]], ["NOT", "st"], "st", ["AND", "limit_up", ["NOT", "st"]],
        ["GT", ["CS_RANK", "close"], 0.5], ["LT", ["CS_ZSCORE", ["MA", "volume", 5]], 1.0], "exchange@SH",
        ["NOT", "exchange@BJ"], ["OR", "board@main", "board@star"], ["CODES", "600000.SH", "000001.SZ"]]  # fmt: skip
NUM = [["CS_RANK", "close"], ["MA", "close", 20], "close", ["DIV", "adj_close", ["REF", "adj_close", 20]],
       ["CS_ZSCORE", ["MA", "amount", 5]], ["CS_DEMEAN", ["CS_PCT", "volume"]], ["STD", "close", 20]]  # fmt: skip
COND_TEXTS = ["C>MA(C,20)", "NOT ST", "CROSS(MA(C,5), MA(C,20))", "C > 10 {comment} AND V > 0", "A:=C; A>1",
              "CS_RANK(C) > 0.5"]  # fmt: skip
NUM_TEXTS = ["C/REF(C,20)", "MA(C,5)", "CS_RANK(V)", "-C"]
BAD_TEXTS = ["MEMBER('000300.SH')", "C", "C >", "{open", "CLSE > 1", "WEEK(C) > 1", "C>1", "ZIG(C,5)", "1+2"]
ODD_EXPR = [5, None, True, 2.5, [], ["NOSUCH", "close"], "nope", {"text": 5}, {"text": "C>1", "bogus": 1},
            {"period": "day"}, {"text": "C>1", "period": "year"}, {"text": "C>1", "period": None},
            {"text": "C>1", "tree": ["GT", "close", 2.0]}, {}, ["CODES"], ["CODES", "60000"], ["MA", "turn", 5]]  # fmt: skip
NAMES = ["a", "b", "mom", "vol", "低估", "x1", "名字 带空格", "f2", "趋势"]
BAD_NAMES = ["", "code", "score", "pool", "C", 5, None]
BAD = 0.04  # the chance a field drawn gets a value from its bad list


def _pick(rng: random.Random, good: list, bad: list) -> object:
    return rng.choice(bad) if bad and rng.random() < BAD else rng.choice(good)


def _maybe(rng: random.Random, form: dict, key: str, good: list, bad: list = (), p: float = 0.35) -> None:
    if rng.random() < p:
        form[key] = _pick(rng, good, list(bad))


def _expr(rng: random.Random, condition: bool) -> object:
    r = rng.random()
    if r < BAD:
        return rng.choice(ODD_EXPR + [{"text": text} for text in BAD_TEXTS])
    if r < 0.6:
        return rng.choice(COND if condition else NUM)
    if r < 0.9:
        form = {"text": rng.choice(COND_TEXTS if condition else NUM_TEXTS)}
        return form | ({"period": rng.choice(["day", "week", "month"])} if rng.random() < 0.3 else {})
    return _random_form(rng, rng.randrange(1, 4))


def _condition(rng: random.Random) -> object:
    if rng.random() < BAD / 2:
        return rng.choice([5, None, "x", [], {"name": "a"}, {"expr": "st"}])
    form = {"name": _pick(rng, NAMES, BAD_NAMES), "expr": _expr(rng, True)}
    _maybe(rng, form, "enabled", [True, False], [1, None], 0.25)
    _maybe(rng, form, "bogus", [1], p=0.01)
    return form


def _filter(rng: random.Random) -> object:
    if rng.random() < 0.75:
        return _condition(rng)
    form = {"name": _pick(rng, NAMES, BAD_NAMES), "conditions": [_condition(rng) for _ in range(rng.randrange(1, 4))]}
    _maybe(rng, form, "mode", ["all", "any"], ["some", 1])
    _maybe(rng, form, "enabled", [True, False])
    if rng.random() < BAD / 2:
        form["conditions"] = rng.choice([[], "x"])
    return form


def _factor(rng: random.Random) -> object:
    if rng.random() < BAD / 2:
        return rng.choice([5, None, {"name": "a"}])
    form = {"name": _pick(rng, NAMES, BAD_NAMES), "expr": _expr(rng, rng.random() < 0.05)}
    _maybe(rng, form, "prefer", ["high", "low"], ["mid", None])
    weights = [1, 1.0, 0.5, 2, 3.7, 1e-300, 1e300, 0.1, 1 / 3]
    _maybe(rng, form, "weight", weights, [0, -1, 10**400, "1", True, float("inf"), -0.0])
    _maybe(rng, form, "enabled", [True, False])
    return form


def _unique(rng: random.Random, items: list) -> list:
    """items, a name drawn again replaced by a fresh one, most times: a duplicate is one rule among many."""
    if rng.random() < BAD:
        return items
    seen: set = set()
    for i, item in enumerate(items):
        if isinstance(item, dict) and item.get("name") in seen:
            items[i] = item | {"name": f"n{i}"}
        seen.add(items[i].get("name") if isinstance(items[i], dict) else None)
    return items


def _pool(rng: random.Random) -> object:
    if rng.random() < BAD / 2:
        return rng.choice([None, 5, [], "all"])
    form: dict = {}
    _maybe(rng, form, "index", [*INDEXES, None], ["000001.SH", 5])
    boards = [["main"], ["star", "main"], ["chinext", "main", "star"], None]
    _maybe(rng, form, "boards", boards, [[], ["main", "main"], ["bse"], "main"])
    _maybe(rng, form, "exclude_st", [True, False], [1])
    _maybe(rng, form, "exclude_delisting", [True, False])
    _maybe(rng, form, "min_list_days", [None, 2, 60, 250, 1, 10**30], [0, 10**400, "60", 60.0])
    stocks = [{"codes": ["600000.SH", "000001.SZ"]}, {"codes": ["600000.SH"], "pool_id": "p1", "pool_name": "我的池"},
              None]  # fmt: skip
    bad = [{"codes": []}, {"codes": ["600000.SH", "600000.SH"]}, {"codes": ["60000"]}, {"codes": "600000.SH"},
           {"codes": ["600000.SH"], "pool_id": ""}, {"pool_id": "p"}]  # fmt: skip
    _maybe(rng, form, "stocks", stocks, bad, 0.2)
    _maybe(rng, form, "bogus", [1], p=0.01)
    return form


def _sell(rng: random.Random) -> object:
    form: dict = {"mode": _pick(rng, ["rebalance", "rules", "rules"], ["never", 1])}
    shares = [None, 0.1, 0.5, 0.05, 1 / 3]
    bad_shares = [0, 1, 1.5, -0.1, float("nan"), "0.1"]
    rules = form["mode"] == "rules"
    _maybe(rng, form, "stop_loss", shares, bad_shares, 0.5 if rules else 0.05)
    _maybe(rng, form, "take_profit", [None, 0.2, 5, 10**30], [0, -1, 10**400], 0.4 if rules else 0.05)
    _maybe(rng, form, "trailing_stop", shares, bad_shares, 0.3 if rules else 0.05)
    _maybe(rng, form, "max_hold_days", [None, 1, 20], [0, 2.0], 0.3 if rules else 0.05)
    if rules and rng.random() < 0.3:
        form["sell_when"] = _condition(rng)
    if rules and rng.random() < 0.2:
        form["keep_when"] = _condition(rng)
    _maybe(rng, form, "keep_over_stops", [True, False], p=0.2)
    _maybe(rng, form, "min_hold_days", [None, 1, 5], [0], p=0.2)
    _maybe(rng, form, "cooldown_days", [0, 3], [-1, None], p=0.2)
    if rules and not any(form.get(k) for k in ("stop_loss", "take_profit", "trailing_stop", "max_hold_days",
                                               "sell_when")) and rng.random() > BAD:  # fmt: skip
        form["stop_loss"] = 0.1
    return form


def _random_strategy(rng: random.Random) -> dict:
    form: dict = {}
    _maybe(rng, form, "universe", [_expr(rng, True)], p=0.15)
    if rng.random() < 0.5:
        form["filters"] = _unique(rng, [_filter(rng) for _ in range(rng.randrange(1, 4))])
    if rng.random() < 0.6:
        form["factors"] = _unique(rng, [_factor(rng) for _ in range(rng.randrange(1, 4))])
    ranked = "factors" in form
    _maybe(rng, form, "top_n", [5, 20, 1, 10**30] if ranked else [None], [0, -1, 2.5, "5", True, None], 0.5)
    _maybe(rng, form, "backups", [0, 1, 3, 10**20] if ranked else [0], [-1, None], 0.2)
    _maybe(rng, form, "period", ["day", "week", "month"], ["year", None])
    _maybe(rng, form, "every", [1, 2, 5], [0, -3, 1.0])
    weightings = ["equal", "score"] if ranked else ["equal"]
    _maybe(rng, form, "weighting", weightings, ["bogus", "formula"])
    if rng.random() < 0.1:
        form |= {"weighting": "formula", "formula": _expr(rng, False)}
    _maybe(rng, form, "band", [None, 0, 0.1, 0.5], [-0.1, "x", float("inf")], 0.15)
    anchors = [None, "2024-01-02", "20240102", "2024-W01-1"]
    _maybe(rng, form, "anchor", anchors, ["2024-13-01", "20240102xy", 20240102], 0.15)
    _maybe(rng, form, "hold_rank", [None, 30, 10**25] if ranked else [None], [5, 1, 0], 0.15)
    _maybe(rng, form, "max_weight", [None, 0.1, 0.5, 0.99], [0, 1, 1.5, -0.2], 0.2)
    _maybe(rng, form, "pool", [_pool(rng)], p=0.4)
    _maybe(rng, form, "sell", [_sell(rng)], p=0.3)
    if form.get("sell", {}).get("mode") == "rules" and rng.random() > BAD:  # selling by the rules fills top_n slots
        form |= {"factors": form.get("factors") or [{"name": "f", "expr": ["CS_RANK", "close"]}], "top_n": 5}
    _maybe(rng, form, "bogus", [1, None], p=0.01)
    return form


def _wide(leaves: int) -> list:
    """A balanced ADD tree of CS_RANK leaves: within MAX_NODES, beyond it once each leaf ranks within a pool."""
    level: list = [["CS_RANK", "close"]] * leaves
    while len(level) > 1:
        level = [["ADD", *level[i : i + 2]] if i + 1 < len(level) else level[i] for i in range(0, len(level), 2)]
    return level[0]


def _picked() -> list[object]:
    """One form or more for each rule of Strategy, its parts and its checks across fields."""
    factor = {"name": "f", "expr": ["CS_RANK", "close"]}
    rules = {"mode": "rules", "stop_loss": 0.1}
    pool = {"index": "000300.SH", "boards": ["star", "main"], "exclude_st": True, "min_list_days": 60}
    forms: list[object] = [
        {}, None, 5, "x", [], {"bogus": 1, "other": 2}, {"universe": "close"}, {"universe": "st"},
        {"universe": {"text": "NOT EXCHANGE('BJ')"}}, {"universe": ["NOT", "exchange@BJ"]},
        {"universe": {"text": "C>1", "period": "week"}}, {"filters": "x"}, {"filters": [5]},
        {"filters": [{"name": "a", "expr": "st"}, {"name": "a", "conditions": [{"name": "a", "expr": "st"}]}]},
        {"filters": [{"name": "g", "conditions": []}]}, {"filters": [{"name": "g", "conditions": "x"}]},
        {"filters": [{"name": "g", "conditions": [{"name": "c", "expr": "close"}], "mode": "any", "enabled": False}]},
        {"filters": [{"name": "x", "expr": "st", "conditions": []}]}, {"factors": [factor], "top_n": 10},
        {"factors": [factor, factor]}, {"factors": [{**factor, "enabled": False}], "top_n": 5},
        {"top_n": 5}, {"backups": 2}, {"factors": [factor], "top_n": 5, "backups": 2}, {"weighting": "score"},
        {"weighting": "formula"}, {"formula": "close"}, {"weighting": "formula", "formula": {"text": "1/C"}},
        {"sell": rules}, {"sell": rules, "factors": [factor], "top_n": 5}, {"sell": {"mode": "rules"}},
        {"sell": rules, "factors": [factor], "top_n": 5, "hold_rank": 8}, {"hold_rank": 5},
        {"factors": [factor], "top_n": 5, "hold_rank": 5}, {"factors": [factor], "top_n": 5, "hold_rank": 6},
        {"factors": [factor], "top_n": 10**30, "hold_rank": 10**25},
        {"pool": {"index": "000300.SH", "stocks": {"codes": ["600000.SH"]}}}, {"pool": pool},
        {"pool": {"min_list_days": 10**400}}, {"pool": {"boards": ["main", "star", "chinext"]}},
        {"pool": {"stocks": {"codes": ["600000.SH", "000001.SZ"], "pool_id": "p", "pool_name": "池"}}},
        {"pool": {**pool, "stocks": {"codes": ["600000.SH"]}, "index": None}, "factors": [factor]},
        {"factors": [{"name": "big", "expr": _wide(1024)}], "pool": pool}, {"factors": [{"name": "w", "expr": _wide(256)}]},
        {"factors": [{"name": "deep", "expr": _nested(250, "ABS", ["CS_RANK", "close"])}]},
        {"filters": [{"name": "deep", "expr": ["GT", _nested(254, "ABS", ["CS_RANK", "close"]), 0.5]}]},
        {"sell": {"sell_when": {"name": "a", "expr": "st"}, "keep_when": {"name": "a", "expr": "st"}}},
        {"sell": {"mode": "rules", "sell_when": {"name": "s", "expr": "st", "enabled": False}}},
        {"filters": [{"name": "w", "expr": {"text": "C > " + "(" * 400 + "1" + ")" * 400}}]},
        {"filters": [{"name": "t", "expr": {"text": "A:=" + "+".join(["C"] * 3000) + "; A>1"}}]},
        {"factors": [{"name": n, "expr": "close", "weight": w} for n, w in zip("abcdefgh", [0.1] * 7 + [1e16])]},
        {"factors": [{"name": n, "expr": "close", "weight": w} for n, w in zip("abc", [1e308, 1e308, 1.0])]},
        {"factors": [{"name": "s", "expr": "close", "weight": 5e-324}]},
    ]  # fmt: skip
    days = ["2024-01-02", "20240102", "2024-W01", "2024-W01-1", "2024W01", "2024W011", "2024-W53", "2020-W53-7",
            "2026-W53", "2015-W53-1", "2024-W01-0", "2024-001", "0000-01-01", "0001-01-01", "9999-12-31", "2024-02-29",
            "2023-02-29", "2024-1-2", " 2024-01-02", "2024-01-02T00:00", "２０２４-01-02", "2024/01/02", "20240102xy",
            "2024010200", "2024W011xx", "2024-W01xx", "20240102é", "9999-W52-6", "0001-W01-1", "", "2024-W1",
            "2024-w01", "+2024-01-02", "2024-13-01", "2024-00-10", "2024-12-00", "2024-01-02x", "2024-W01-1x",
            "20240102xyz"]  # fmt: skip
    forms += [{"anchor": day} for day in days]
    for field in ("top_n", "backups", "every", "hold_rank", "band", "max_weight", "period", "weighting", "anchor"):
        forms += [{field: value} for value in (None, True, "1", 1.5, -1, 0, 10**400, [], float("nan"))]
    return forms


def _strategies(rng: random.Random) -> list[object]:
    return [form for _, form in examples()] + _picked() + [_random_strategy(rng) for _ in range(3000)]


# ------------------------------------------------------------ sum()

INF, NAN = float("inf"), float("nan")


def _sums(rng: random.Random) -> list[list[float]]:
    """Lists of floats for CPython 3.12's sum(): 0 + the first, then Neumaier's compensation of the rest, added at the
    end only when it is finite and not zero. sum([]) is the int 0."""
    picked = [
        [], [-0.0], [-0.0, -0.0], [-0.0, 1.0], [1.0, -0.0], [0.0, -0.0], [-0.0, -0.0, -0.0], [-1.0, 1.0],
        [INF], [-INF], [INF, -INF], [NAN], [1.0, NAN], [NAN, INF], [INF, 1.0], [1.0, INF], [-INF, 1e308, 1e308],
        [1e308, 1e308], [1e308, 1e308, -1e308], [-1e308, -1e308, 1e308], [1e308, -1e308, 1e308],
        [1e16, 1.0, -1e16], [1.0, 1e100, 1.0, -1e100], [1e100, 1.0, -1e100, 1e-100], [0.1] * 10, [0.1, 0.2, 0.3],
        [1e16, 1.0, 1.0], [-1e16, -1.0, 1e16], [5e-324, 5e-324], [5e-324, -5e-324], [2.0**53, 1.0, 1.0],
        [1.7976931348623157e308, 9.979201547673598e291], [1e308, 1e292, -1e308], [3.0, 1e16, -1e16, 1e-16],
    ]  # fmt: skip
    drawn = []
    for _ in range(300):
        n = rng.choice([2, 3, 5, 10, 100, 1000])
        values = [rng.choice([-1, 1]) * 10.0 ** rng.uniform(-20, 20) * rng.random() for _ in range(n)]
        if rng.random() < 0.3:  # large terms that cancel, leaving the small ones
            big = [rng.choice([-1, 1]) * 10.0 ** rng.uniform(10, 300) for _ in range(rng.randrange(1, 4))]
            values += big + [-x for x in big]
            rng.shuffle(values)
        if rng.random() < 0.1:
            values[rng.randrange(n)] = rng.choice([-0.0, INF, -INF, NAN])
        drawn.append(values)
    return picked + drawn


# ------------------------------------------------------------ executions and backtests

RATES = [0.0003, 0, 0.00025, 0.000085, 0.999, 1e-18, 1.2e-17, 0.000123456789012, 0.1 + 0.2, 2.5e-7, 1 / 3]
BAD_RATES = [1, -0.1, 1e-300, 1.5e-18, 1e-19, 5e-19, float("inf"), "x", 10**400, True]
MINIMUMS = [5, 0, 0.01, 5.5, 1e12, 999999999999.99, 0.1 + 0.2 - 0.3 + 0.3]
BAD_MINIMUMS = [0.001, -1, 1e12 + 0.01, 1e13, 1e300, 0.1 + 0.2, float("nan")]
BPS = [10, 0, 5.5, 9999.99, 1e-14, 0.123456789012, 2.5e-10]
BAD_BPS = [10000, -1, 1e-15, 1.5e-14, float("inf")]


def _execution(rng: random.Random) -> object:
    if rng.random() < BAD / 2:
        return rng.choice([None, 5, [], "open"])
    form: dict = {}
    _maybe(rng, form, "price", ["open", "close"], ["mid", 5], 0.3)
    _maybe(rng, form, "commission_rate", RATES, BAD_RATES, 0.5)
    _maybe(rng, form, "min_commission", MINIMUMS, BAD_MINIMUMS, 0.4)
    _maybe(rng, form, "slippage_bps", BPS, BAD_BPS, 0.4)
    delisting = form["delisting"] = _pick(rng, ["auto", "write_down", "sell_at_last_close", "hold"], ["x"])
    recovering = delisting in ("auto", "write_down")
    _maybe(rng, form, "failure_recovery", [0, 0.5, 1] if recovering else [0], [1.5, -0.1, 0.5], 0.3)
    _maybe(rng, form, "bogus", [1], p=0.01)
    return form


def _executions(rng: random.Random) -> list[object]:
    edges = [{"commission_rate": r} for r in RATES + BAD_RATES] + [
        {"min_commission": m} for m in MINIMUMS + BAD_MINIMUMS
    ]
    edges += [{"slippage_bps": b} for b in BPS + BAD_BPS]
    edges += [{"failure_recovery": 0.5, "delisting": d} for d in ("auto", "write_down", "hold", "sell_at_last_close")]
    return [{}, *edges, *(_execution(rng) for _ in range(1500))]


def _backtest(rng: random.Random, strategies: list) -> object:
    if rng.random() < BAD / 2:
        return rng.choice([None, 5, {}, {"strategy": None}])
    form: dict = {"strategy": rng.choice(strategies)}
    days = [None, "2020-06-01", "2021-06-30", "20210102", "2022-W01-1"]
    bad_days = ["2019-12-31", "2020-13-01", 5]
    _maybe(rng, form, "start", days, bad_days)
    _maybe(rng, form, "end", days[2:], bad_days)
    cash = [1e6, 100000, 0.01, 1e300, 10**30, 123456.78]
    _maybe(rng, form, "cash", cash, [0.001, 0, -5, 10**400, "1e6", float("inf"), 0.1 + 0.2])
    _maybe(rng, form, "execution", [_execution(rng)])
    _maybe(rng, form, "benchmark", ["000300.SH", None, "000905.SH"], ["", 5])
    metrics: dict = {}
    _maybe(rng, metrics, "periods_per_year", [242, 252, 1, 10**30], [0, -1, 1.5, True, 10**400])
    _maybe(rng, metrics, "risk_free_rate", [0, 0.03, -0.5, 10**30], [-1, float("inf"), float("nan"), 10**400])
    _maybe(rng, metrics, "tail_fraction", [0.05, 0, 0.5], [1, -0.1, float("nan")])
    _maybe(rng, form, "metrics", [metrics], [None, 5])
    data = [{}, {"anomalies": "exclude_day"}, {"anomalies": "exclude_day", "exclude_suspicious": True}]
    _maybe(rng, form, "data", data, [{"exclude_suspicious": True}, {"anomalies": "x"}, {"exclude_suspicious": 1}])
    _maybe(rng, form, "bogus", [1], p=0.01)
    return form


def _backtests(rng: random.Random) -> list[object]:
    strategies = [form for _, form in examples()] + [{"anchor": "2020-06-01"}, {"top_n": 0}, {}]
    return _picked_backtests() + [_backtest(rng, strategies) for _ in range(1500)]


def _picked_backtests() -> list[object]:
    """-0.0 written back as 0.0, defaults written as ints, and the App's limits beside each kind of Python refusal:
    field errors, a rule across fields (cash), and MetricSpec's ValueError before and after the execution. The limit on
    cash comes after every rule of Python's."""
    zeros = ("commission_rate", "min_commission", "slippage_bps", "failure_recovery")
    beyond = {"commission_rate": 1e-300}
    return [
        {"strategy": {}, "metrics": {"risk_free_rate": -0.0, "tail_fraction": -0.0}},
        {"strategy": {}, "execution": dict.fromkeys(zeros, -0.0)},
        {"strategy": {}, "cash": 1000000, "benchmark": None, "metrics": {"periods_per_year": 10**30}},
        {"strategy": {"anchor": "2021-01-04"}, "start": "2021-01-04", "end": "2021-01-04"},
        {"strategy": {"top_n": 0}, "execution": {"slippage_bps": 1e-15}},
        {"strategy": {}, "execution": beyond, "cash": 0.001},
        *({"strategy": {}, "cash": cash} for cash in (1e12, 1e12 + 0.01, 1e300)),
        {"strategy": {}, "cash": 1e300, "benchmark": ""},
        {"strategy": {}, "cash": 1e300, "execution": beyond},
        {"strategy": {}, "execution": beyond, "metrics": {"tail_fraction": 1}},
        {"strategy": {}, "metrics": {"tail_fraction": 1}, "execution": beyond},
    ]


def random_formula_text(rng: random.Random) -> str:
    """A formula text drawn as core_fixtures draws them."""
    return _random_formula(rng)[0]
