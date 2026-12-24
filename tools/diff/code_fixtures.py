"""The cases of strategy_code_check, strategy_import_preview, strategy_templates and strategy_code_reference in the
library fixture (library_fixtures), over the texts of code_texts: those Python answers as the App must, and those it
fails on or answers otherwise, each with the answer the App gives (app_only::DIFFERENT_ANSWERS), written out here or
made from Python's answer to a text as near as can be."""

from __future__ import annotations

import json
import re
from pathlib import Path

from tools.diff import code_texts
from tools.diff.code_texts import BASE, changed, factor
from tools.diff.service_types import Case, python_answer
from wequant.service.base import TextPosition
from wequant.service.code import LAYERS, CodeCheck, LayerState
from wequant.service.code_read import CodeIssue, issue
from wequant.service.strategy_files import ImportPreview

RANDOM_TEXTS, RANDOM_FILES, SEED = 900, 120, 20261222
TOO_BIG = "这个数太大了，请改小一些"
HALF = "{} 只是半个字符：这类转义要两个连着写，例如 \\ud83d\\ude00；请改成字符本身，或者删掉"
NESTED = "公式里的括号、函数或正负号嵌套超过 500 层：请把里面的一部分拆成变量（名字 := ...）"
NO_SCREEN = "试跑要按最新一天的数据选一次股，桌面版还不能做这一步"
ANEW = "确定不要这些数据，就选一个空文件夹重新建库"
UNREADABLE = {  # by the home of library_fixtures: what data_status says of it, {} the file broken there
    "broken-data": "正在使用的这一版的记录 {} 读不出来，或者不完整：可以在「数据」页退回到留着的另一版；"
    "有备份的话，也可以恢复这个文件",
    "no-securities": "正在使用的这一版的数据文件 {} 不见了：请先从备份恢复这个文件；" + ANEW,
}

Differing = tuple[Case, str, str]
"""A case, the App's answer and the code of app_only::DIFFERENT_ANSWERS that says why."""


def check(code: str, trial: bool = False) -> Case:
    return _case("strategy_code_check", {"code": code, "trial": trial})


def preview(text: str, file_name: str = "文件.json") -> Case:
    return _case("strategy_import_preview", {"text": text, "file_name": file_name})


def _case(operation: str, body: dict) -> Case:
    return Case(operation, json.dumps(body, ensure_ascii=False).encode())


def with_data() -> list[Case]:
    """Every text and file, asked in a data root with data; the trial only of texts that are no strategy."""
    texts = code_texts.by_hand() + code_texts.made(RANDOM_TEXTS, SEED)
    files = code_texts.files() + code_texts.made_files(RANDOM_FILES, SEED)
    trials = [check(code, trial=True) for code in ("{", '{"top_n": 0}', changed(hold_rank=1))]
    static = [_case(operation, {}) for operation in ("strategy_templates", "strategy_code_reference")]
    return [*map(check, texts), *(preview(*file) for file in files), *trials, *static, *beyond_floats()]


def beyond_floats() -> list[Case]:
    """An int no float holds as a constant, wherever a strategy has an expression: refused as bad_constant."""
    found = []
    for n in (10**400, -(10**400), 10**309):
        above, sum_ = ["GT", "close", n], ["ADD", "close", ["NEG", n]]
        condition = {"name": "a", "expr": above}
        for form in (
            BASE | {"filters": [condition]},
            BASE | {"filters": [{"name": "g", "conditions": [condition]}]},
            BASE | {"factors": [{"name": "a", "expr": sum_}]},
            BASE | {"weighting": "formula", "formula": sum_},
            BASE | {"universe": above},
            BASE | {"sell": {"sell_when": condition}},
            {"filters": [condition, {"name": "b", "expr": ["BOGUS"]}], "top_n": 5},  # with other errors
        ):
            asked = {"strategy": form}
            found += [_case(operation, asked) for operation in ("strategy_validate", "strategy_summary")]
            found += [check(code_texts.text(form)), preview(code_texts.text(form))]
    return found


def without_data() -> list[Case]:
    """Some of them in a data root of saved strategies without data: no data warnings, and no trial."""
    valid = [changed(), code_texts.text(code_texts.FULL), factor(["REF", "close", 900]), changed(max_weight=0.1)]
    files = [file for file in code_texts.files() if len(file[0]) < 10_000][::4]
    return [*(check(code, trial=True) for code in valid), check("{"), *(preview(*file) for file in files)]


def differing(with_data: Path) -> list[Differing]:
    """Where the App's answer is its own, in a data root with data."""
    found = _choices(with_data) + _integers(with_data) + _half_characters() + _numbers() + _nested(with_data)
    for code in (changed(), changed(max_weight=0.1), code_texts.text(code_texts.FULL)):
        found.append((check(code, trial=True), _tried(check(code), with_data, NO_SCREEN), "trial_failed"))
    return found


def unreadable(without_data: Path, reason: str) -> list[Differing]:
    """In a data root whose data does not read: as without data, but the trial says why it could not run."""
    codes = [changed(), factor(["REF", "close", 900]), "{"]
    found = [(check(code), python_answer(check(code), without_data), "no_store") for code in codes]
    found.append((check(changed(), trial=True), _tried(check(changed()), without_data, reason), "trial_failed"))
    one = preview(json.dumps(BASE))
    return [*found, (one, python_answer(one, without_data), "no_store")]


def word_characters() -> list[list[int]]:
    r"""The code points re's \w matches, as [first, last] ranges."""
    found: list[list[int]] = []
    for n in range(0x110000):
        if re.fullmatch(r"\w", chr(n)):
            if found and found[-1][1] == n - 1:
                found[-1][1] = n
            else:
                found.append([n, n])
    return found


def _tried(case: Case, root: Path, reason: str) -> str:
    """Python's answer to a valid strategy's case, with the trial that failed for reason."""
    answer = json.loads(python_answer(case, root))
    failed = issue("warning", "trial", "trial_failed", {"reason": reason})
    answer["issues"].append(json.loads(failed.model_dump_json()))
    answer["layers"][-1]["state"] = "warnings"
    return _json(answer)


def _choices(root: Path) -> list[Differing]:
    """A list, an object or a text no int is written as, where Python fails looking for a fix: its answer to a value of
    the same length that has none either, a number or 乂, with this one in its place."""
    number = "12345678"
    found = []
    for code in (
        changed(period=[number]),
        changed(weighting=[number]),
        changed(sell={"mode": [number]}),
        changed(pool={"index": [number]}),
        changed(pool={"boards": [[number]]}),
        factor("close", prefer=[number]),
        factor({"text": "C", "period": [number]}),
    ):
        near = code.replace(f'["{number}"]', number)
        written = code.replace(number, "week")
        found += [(case(written), _as_list(near, case, root), "not_a_choice") for case in (check, preview)]
    for text in ("²", "①", "--5", "1" * 4301):
        case = check(changed(top_n=text))
        answer = python_answer(check(changed(top_n="乂" * len(text))), root)
        shown = f"{text[:20]}…" if len(text) > 20 else text
        answer = answer.replace("乂" * 20 + "…", shown).replace("乂" * len(text), text)
        found.append((case, answer, "wrong_type"))
    return found


def _as_list(near: str, case: callable, root: Path) -> str:
    """Python's answer where the number 12345678 is written, as where ["week"] is."""
    answer = json.loads(python_answer(case(near), root))
    items = answer.get("items", [answer])
    for item in items:
        for refused in item["issues"]:
            refused["text"] = refused["text"].replace("数字 12345678", "列表")
            refused["position"]["token"], refused["params"] = '["week"]', {}
        if item.get("source"):
            item["source"] = item["source"].replace("12345678", '["week"]')
    return _json(answer)


def _integers(root: Path) -> list[Differing]:
    """Integers beyond 64 bits where the App holds none, and those it writes as floats among an issue's params."""
    found = []
    for n, value in ((2**63, 2**63), (10**30, 10**30), (2**127, 2.0**127), (10**400, None)):
        for key in ("top_n", "hold_rank"):
            code = changed(**{key: n})
            refused = _refused(code, "structure", "out_of_range", TOO_BIG, str(n), (key,), {"value": value})
            found.append((check(code), refused, "out_of_range"))
    for code, name in (
        (changed(band=1e300), "band_large"),
        (changed(sell={"take_profit": 1e300}), "take_profit_as_percent"),
    ):
        answer = python_answer(check(code), root).replace(f'"value":{int(1e300)}', '"value":1e+300')
        found.append((check(code), answer, name))
    return found


def _half_characters() -> list[Differing]:
    """Half of a surrogate pair written as an escape, which no Rust text holds."""
    found = []
    for escape in ("\\ud800", "\\udc00", "\\uDBFF"):
        for code in (f'{{"factors": [{{"name": "a{escape}", "expr": "close"}}]}}', f'{{"{escape}": 1}}'):
            refused = _slip(code, "json_bad_escape", escape, HALF.format(escape), {"escape": escape})
            found.append((check(code), _syntax(refused), "json_bad_escape"))
            whole = ImportPreview(ok=False, kind=None, issues=[refused], items=[])
            found.append((preview(code), whole.model_dump_json(), "json_bad_escape"))
    return found


def _numbers() -> list[Differing]:
    """Hexadecimal numbers Python fails to write as decimal ones: more digits than an int's text has, or a float."""
    advice = "请写成普通的十进制数，例如 0.5"
    found = []
    for number in ("0x" + "f" * 5000, hex(10**4300), "0x" + "f" * 400 + "%"):
        code = f'{{"top_n": {number}}}'
        params = {"number": number, "advice": advice}
        text = issue("error", "syntax", "json_bad_number", params).text
        refused = _slip(code, "json_bad_number", number, text, {"number": number, "fixed": None, "advice": advice})
        found.append((check(code), _syntax(refused), "json_bad_number"))
    return found


def _nested(root: Path) -> list[Differing]:
    """Formulas nesting deeper than Python's recursion reads: up to 500 levels as any other, then too_deep."""
    found = []
    for levels in (496, 499):
        text = "(" * levels + "C" + ")" * levels
        code = factor({"text": text})
        answer = json.loads(python_answer(check(factor({"text": "C"})), root))
        answer["form"]["factors"][0]["expr"]["text"] = text
        found.append((check(code), _json(answer), "too_deep"))
    text = "(" * 501 + "C" + ")" * 501
    code = factor({"text": text})
    at = code.index(text) + 500
    refused = _slip(code, "too_deep", "(", NESTED, {"token": "("}, at=at, layer="formulas", loc=("factors", 0, "expr"))
    inner = TextPosition(line=1, col=501, end_line=1, end_col=502, token="(")
    refused = refused.model_copy(update={"formula_position": inner})
    states = {"syntax": "ok", "structure": "ok", "formulas": "errors"}
    return [*found, (check(code), _answer(refused, states), "too_deep")]


def _refused(code: str, layer: str, name: str, text: str, written: str, loc: tuple, params: dict) -> str:
    """The answer to a code with this one error, its formulas without any."""
    refused = _slip(code, name, written, text, params, layer=layer, loc=loc)
    return _answer(refused, {"syntax": "ok", "structure": "errors", "formulas": "ok"})


def _slip(
    code: str,
    name: str,
    written: str,
    text: str,
    params: dict,
    at: int | None = None,
    layer: str = "syntax",
    loc: tuple = (),
) -> CodeIssue:
    """The error name where written is in the one line of code."""
    start = code.index(written) if at is None else at
    token = written if len(written) <= 80 else None
    where = TextPosition(line=1, col=start + 1, end_line=1, end_col=start + len(written) + 1, token=token)
    return issue("error", layer, name, params, text=text, loc=loc, position=where)


def _syntax(refused: CodeIssue) -> str:
    return _answer(refused, {"syntax": "errors"})


def _answer(refused: CodeIssue, states: dict) -> str:
    layers = [LayerState(layer=layer, state=states.get(layer, "skipped")) for layer in LAYERS]
    nothing = dict.fromkeys(("strategy_hash", "form", "summary", "trial"))
    return CodeCheck(ok=False, saved_as=[], issues=[refused], layers=layers, **nothing).model_dump_json()


def _json(value: object) -> str:
    """A JSON answer in the bytes the service writes."""
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))
