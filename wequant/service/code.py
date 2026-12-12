"""strategy code-check (S4.9): a strategy written as JSON text, checked layer by layer, every issue placed in the text.

The static layers (wequant.service.code_read): syntax, structure, formulas and rules. Then, on a valid strategy, sanity
(what is valid but hardly meant, and what the data cannot give it) and trial (a screen on the data's last day).
"""

from __future__ import annotations

import datetime as dt
import json
from collections.abc import Iterator

from wequant.service.base import Check, Context, Model
from wequant.service.code_read import LAYERS, CodeIssue, LayerState, Reading, in_order, issue, read_code
from wequant.service.errors import ServiceError
from wequant.service.labels import PERIOD_TEXT, REBALANCE_PERIODS, SELL_RULES, warning_text
from wequant.service.outputs import SavedRef
from wequant.service.pools import scope_warnings
from wequant.service.screen import FunnelStep, ScreenRequest, ScreenResult, screen
from wequant.service.specs import StrategySpec
from wequant.service.strategies import Hash, saved_as
from wequant.strategy import Strategy
from wequant.strategy.library import strategy_hash
from wequant.strategy.sanity import hints, reach
from wequant.strategy.summary import sentence, summary

PERIOD_ENDS = {"week": "周末", "month": "月末"}
MISSING_SHARE = 0.5  # a factor without a value for more than this share of the stocks it scores is worth a look


class CodeCheckRequest(Model):
    """A strategy's JSON text to check."""

    code: str
    """The whole text, as written."""
    trial: bool = True
    """False: the static layers only, syntax to sanity, for checking while typing."""


class CodeTrial(Model):
    """The strategy screened on the data's last day."""

    data_version: int
    date: dt.date
    funnel: list[FunnelStep]
    scored: int
    chosen: int
    """Targets."""
    backups: int


class CodeCheck(Check):
    """The text's issues layer by layer; ok when none is an error."""

    strategy_hash: Hash | None
    """null unless ok."""
    form: StrategySpec | None
    """ok: the strategy as the core reads it, every default filled in."""
    summary: str | None
    saved_as: list[SavedRef]
    issues: list[CodeIssue]
    """Errors, then warnings, each in the text's order; those without a position last."""
    layers: list[LayerState]
    """Every layer, in order."""
    trial: CodeTrial | None


def strategy_code_check(request: CodeCheckRequest, context: Context = Context()) -> CodeCheck:
    """The strategy's JSON text checked layer by layer, each issue with where it is and how to fix it."""
    reading = checked(request.code, context)
    trial = _trial(reading, context) if reading.strategy is not None and request.trial else None
    strategy = reading.strategy
    found = strategy_hash(strategy) if strategy is not None else None
    return CodeCheck(
        ok=reading.errors == 0,
        strategy_hash=found,
        form=strategy and StrategySpec.model_validate(strategy.form),
        summary=strategy and sentence(summary(strategy)),
        saved_as=saved_as(context.library(), found) if found else [],
        issues=sorted(reading.issues, key=in_order),
        layers=[LayerState(layer=layer, state=reading.states.get(layer, "skipped")) for layer in LAYERS],
        trial=trial,
    )


def checked(code: str, context: Context) -> Reading:
    """code through the static layers, syntax to rules, and on a valid strategy sanity."""
    reading = read_code(code)
    if reading.strategy is not None:
        reading.add("sanity", _sanity(reading, context))
    return reading


def _sanity(reading: Reading, context: Context) -> list[CodeIssue]:
    """The hints on a valid strategy; with data, also the expressions longer than it and the scope's warnings."""
    strategy, found = reading.strategy, []
    for h in hints(strategy):
        params = h.params | _sanity_words(h.code, h.params)
        if "fixed" in params:  # a number written as a percent: the fraction in its place
            fixed = json.dumps(params["fixed"])
            where = {
                "position": reading.at(h.loc, "value"),
                "fix": f"把 {params['value']} 改成 {fixed}",
                "replacement": fixed,
            }
        else:
            where = {"position": reading.at(h.loc)}
        found.append(issue("warning", "sanity", h.code, params, loc=h.loc, **where))
    store = context.store()
    version = store.manifest()
    if version is None:
        return found
    have = store.read_table("calendar", manifest=version).height
    for name, needed, loc in reach(strategy):
        if needed > have:
            params = {"name": name, "needed": needed, "have": have}
            found.append(issue("warning", "sanity", "bars_beyond_data", params, loc=loc, position=reading.at(loc)))
    for warning in scope_warnings(strategy, context):
        loc = ("pool", "stocks", "codes") if warning.code == "stocks_not_in_data" else ("pool",)
        text = warning_text(warning.code, warning.params)
        found.append(
            issue("warning", "sanity", warning.code, warning.params, text=text, loc=loc, position=reading.at(loc))
        )
    return found


def _sanity_words(code: str, params: dict) -> dict:
    """The words a hint's sentence needs beyond its numbers."""
    if code in ("stop_tight", "stop_loose"):
        return {"rule_name": SELL_RULES[params["rule"]][0]}
    if code == "period_slower_than_rebalance":
        period = params["period"]
        return {
            "period_name": PERIOD_TEXT[period][0],
            "rebalance_name": REBALANCE_PERIODS[params["rebalance"]][0],
            "period_end": PERIOD_ENDS[period],
        }
    return {}


def _trial(reading: Reading, context: Context) -> CodeTrial | None:
    """The strategy screened on the data's last day, and what that day says of it."""
    if context.store().manifest() is None:
        reading.add("trial", [issue("warning", "trial", "trial_no_data", {})])
        reading.states["trial"] = "skipped"
        return None
    try:
        result = screen(ScreenRequest(strategy=StrategySpec.model_validate(reading.strategy.form)), context)
    except ServiceError as error:
        reading.add("trial", [issue("warning", "trial", "trial_failed", {"reason": str(error)})])
        return None
    reading.add("trial", list(_trial_issues(reading, result)))
    return CodeTrial(
        data_version=result.data_version,
        date=result.date,
        funnel=result.funnel,
        scored=result.scored_count,
        chosen=sum(row.role == "target" for row in result.rows),
        backups=sum(row.role == "backup" for row in result.rows),
    )


def _trial_issues(reading: Reading, result: ScreenResult) -> Iterator[CodeIssue]:
    """A filter that leaves no stock or turns none away, fewer targets than top_n, factors mostly without a value and
    the screen's own warnings."""
    strategy, day = reading.strategy, result.date.isoformat()
    steps = [step for step in result.funnel if step.chain]
    for before, step in zip(steps, steps[1:], strict=False):
        loc = _step_loc(strategy, step)
        if before.left and step.left == 0:
            yield _trial_issue(reading, "trial_none_left", loc, {"date": day, "step": step.step})
            break
        if step.kind in ("condition", "group") and step.left == before.left:
            yield _trial_issue(reading, "trial_no_effect", loc, {"date": day, "step": step.step})
    chosen = sum(row.role == "target" for row in result.rows)
    if strategy.top_n is not None and 0 < chosen < strategy.top_n:
        yield _trial_issue(reading, "trial_short", ("top_n",), {"date": day, "chosen": chosen, "top_n": strategy.top_n})
    reached = len(result.rows) + sum(r.step == "scored" for r in result.rejects)
    for i, factor in enumerate(strategy.factors):
        missing = sum(r.step == "scored" and r.missing == factor.name for r in result.rejects)
        if factor.enabled and missing > MISSING_SHARE * reached:
            params = {"date": day, "name": factor.name, "missing": missing, "scored": reached}
            yield _trial_issue(reading, "trial_factor_missing", ("factors", i), params)
    for warning in result.warnings:
        if warning.code in ("week_open", "month_open"):
            text = warning_text(warning.code, warning.params)
            yield issue("warning", "trial", warning.code, warning.params, text=text)


def _trial_issue(reading: Reading, code: str, loc: tuple, params: dict) -> CodeIssue:
    return issue("warning", "trial", code, params, loc=loc, position=reading.at(loc))


def _step_loc(strategy: Strategy, step: FunnelStep) -> tuple:
    """The field a funnel step is about: a filter by its name, the universe, the pool or the factors."""
    if step.kind in ("condition", "group"):
        return ("filters", next(i for i, item in enumerate(strategy.filters) if item.name == step.step))
    return {"universe": ("universe",), "pool": ("pool",), "scored": ("factors",)}.get(step.kind, ())
