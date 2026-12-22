"""How long evaluate_all takes, Rust against Python, and its share of Python's screen: speeds only, no data.

On a data root and its App export (tools.app_export.export): the demo's two strategies and a heavy one, each on the
whole market and on the CSI 300's members, over the whole history (a strategy without an anchor, as screen loads it).
Times, each the median of --runs after one run that warms numba and the page cache:
- evaluate_all on a fresh panel, its fields read on the way (Rust release, Python);
- again on the same panel, its fields already read (a resident panel), and Rust's again with every root cached;
- each root of the heavy strategy alone on the whole market, fields already read;
- Python's screen on the whole market: its total, and its evaluate:<root> stages.

Reads the home without the lock; writes only its panel cache (--cache) and the report (--out).
Run: python -m tools.evaluate_speed --home H --app A --cache C [--runs 5] [--out FILE]
"""

from __future__ import annotations

import argparse
import json
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

import numpy as np

from tools import demo_home
from wequant.data.indexes import STORED_AS
from wequant.data.store import Store
from wequant.expr.evaluate import evaluate_all
from wequant.expr.tree import from_form
from wequant.panel import load_panel
from wequant.service.base import Context
from wequant.service.profile import Timer
from wequant.service.screen import ScreenRequest, screen

HEAVY = {  # a heavy strategy: four filters and eight factors, every kind of operator, weekly and monthly bars
    "filters": [
        {"name": "liquid", "expr": ["GT", ["MA", "amount", 20], 50000000.0]},
        {"name": "not_st", "expr": ["NOT", "st"]},
        {"name": "trend", "expr": ["GT", ["WEEK", ["MA", "close", 4]], ["MONTH", ["MA", "close", 3]]]},
        {"name": "golden", "expr": ["EXIST", ["CROSS", ["EMA", "close", 12], ["EMA", "close", 26]], 10]},
    ],
    "factors": [
        {"name": "mom", "expr": ["DIV", "adj_close", ["REF", "adj_close", 20]]},
        {"name": "lowvol", "expr": ["SUB", 0.0, ["STD", ["DIV", "close", ["REF", "close", 1]], 20]]},
        {"name": "slope", "expr": ["CS_RANK", ["SLOPE", "adj_close", 20]]},
        {"name": "corr", "expr": ["CORR", "close", "volume", 20]},
        {
            "name": "breakout",
            "expr": ["DIV", ["SUB", "close", ["LLV", "low", 20]], ["SUB", ["HHV", "high", 20], ["LLV", "low", 20]]],
        },
        {"name": "since_up", "expr": ["BARSLAST", "limit_up"]},
        {"name": "amount", "expr": ["LN", ["MA", "amount", 5]]},
        {"name": "volrank", "expr": ["TS_RANK", "volume", 20]},
    ],
    "top_n": 20,
}
STRATEGIES = {**{id: form for id, (_, form) in demo_home.STRATEGIES.items()}, "heavy": HEAVY}


def roots(form: dict) -> dict:
    """A strategy's filter and factor expressions by name."""
    return {item["name"]: item["expr"] for part in ("filters", "factors") for item in form.get(part, [])}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m tools.evaluate_speed", description=__doc__.splitlines()[0])
    parser.add_argument("--home", type=Path, required=True, help="the WeQuant home (read without the lock)")
    parser.add_argument("--app", type=Path, required=True, help="its App export")
    parser.add_argument("--cache", type=Path, required=True, help="the home's panel cache folder")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--out", type=Path, help="write the report here (default: stdout)")
    args = parser.parse_args(argv)
    store = Store(args.home)
    panels = {"全市场": None, "沪深300成分": csi300_codes(store, args.cache)}
    rows = []
    for panel_name, codes in panels.items():
        for id, form in STRATEGIES.items():
            named = roots(form)
            rust = rust_times(args.app, codes, named, args.runs)
            python = python_times(store, args.cache, codes, named, args.runs)
            rows.append({"panel": panel_name, "strategy": id, "named": named, "rust": rust, "python": python})
    screens = {id: screen_times(args.home, args.cache, form, args.runs) for id, form in STRATEGIES.items()}
    text = report(rows, screens, args.runs)
    if args.out:
        args.out.write_text(text, "utf-8")
    else:
        print(text)
    return 0


def csi300_codes(store: Store, cache: Path) -> list[str]:
    """Every code a CSI 300 member on some day of the store."""
    panel = load_panel(store=store, cache_dir=cache)
    member = panel.member(STORED_AS.get("000300.SH", "000300.SH"))
    return [str(code) for code in panel.codes[(member == 1).any(axis=0)]]


def rust_times(app: Path, codes: list[str] | None, named: dict, runs: int) -> dict:
    """The Rust example's medians: cold, warm, cached and each root's."""
    request = {"data": str(app), "codes": codes, "roots": named, "runs": runs}
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as file:
        json.dump(request, file)
    command = ["cargo", "run", "-q", "--release", "-p", "wq-core", "--example", "evaluate_speed", "--", file.name]
    found = json.loads(subprocess.run(command, check=True, capture_output=True, text=True).stdout)
    Path(file.name).unlink()
    medians = {stage: statistics.median(seconds) for stage, seconds in found["times"].items()}
    roots = {name: statistics.median(seconds) for name, seconds in found["roots"].items()}
    return {"shape": found["shape"], "threads": found["threads"], **medians, "roots": roots}


def python_times(store: Store, cache: Path, codes: list[str] | None, named: dict, runs: int) -> dict:
    """Medians of evaluate_all on a fresh panel (cold), again on it (warm), and of each root alone on it."""
    exprs = {name: from_form(form) for name, form in named.items()}
    times = {"cold": [], "warm": [], "roots": {name: [] for name in named}}
    for run in range(runs + 1):
        panel = load_panel(codes=codes, store=store, cache_dir=cache)
        for stage in ("cold", "warm"):
            started = time.perf_counter()
            evaluate_all(exprs, panel)
            if run:
                times[stage].append(time.perf_counter() - started)
        for name, expr in exprs.items():
            started = time.perf_counter()
            evaluate_all({name: expr}, panel)
            if run:
                times["roots"][name].append(time.perf_counter() - started)
    roots = {name: statistics.median(seconds) for name, seconds in times.pop("roots").items()}
    return {stage: statistics.median(seconds) for stage, seconds in times.items()} | {"roots": roots}


def screen_times(home: Path, cache: Path, form: dict, runs: int) -> dict:
    """The median total and evaluate seconds of screen on the store's last day, after a warm-up."""
    totals, evaluates = [], []
    for run in range(runs + 1):
        timer = Timer("screen")
        screen(ScreenRequest(strategy=form), Context(home, cache, mark=timer.mark))
        found = timer.report()
        if run:
            totals.append(found.seconds)
            evaluates.append(sum(s.seconds for s in found.stages if s.name.startswith("evaluate:")))
    return {"total": statistics.median(totals), "evaluate": statistics.median(evaluates)}


def report(rows: list[dict], screens: dict, runs: int) -> str:
    """The report: speeds only."""
    lines = [
        "# evaluate_all 的速度",
        "",
        f"每项取 {runs} 次的中位数（先跑一次预热 numba 和页缓存），单位毫秒；Rust 为 release 构建，"
        f"{rows[0]['rust']['threads']} 个线程，两边的算子都按列并行。",
        "「首次」在新 panel 上算，字段在途中读入；「字段已读」在同一个 panel 上再算一遍（常驻 panel 的情形）；"
        "「缓存命中」只有 Rust 测，每个根都从表达式缓存取。",
        "",
        "| panel | 策略 | 表达式 | 天 × 股 | Rust 首次 | Rust 字段已读 | Rust 缓存命中 | Python 首次 | Python 字段已读 |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for row in rows:
        (days, stocks), rust, python = row["rust"]["shape"], row["rust"], row["python"]
        lines.append(
            f"| {row['panel']} | {row['strategy']} | {len(row['named'])} | {days} × {stocks} | {_ms(rust['cold'])} | "
            f"{_ms(rust['warm'])} | {_ms(rust['cached'])} | {_ms(python['cold'])} | {_ms(python['warm'])} |"
        )
    heavy = next(row for row in rows if row["panel"] == "全市场" and row["strategy"] == "heavy")
    lines += ["", "heavy 的每个表达式单独算（全市场，字段已读）：", "", "| 表达式 | 公式 | Rust | Python |"]
    lines.append("| --- | --- | ---: | ---: |")
    for name, form in heavy["named"].items():
        rust, python = heavy["rust"]["roots"][name], heavy["python"]["roots"][name]
        lines.append(f"| {name} | `{json.dumps(form)}` | {_ms(rust)} | {_ms(python)} |")
    lines += [
        "",
        "Python 的 screen（全市场，从第一天起，store 的最后一天）：",
        "",
        "| 策略 | screen 合计 | 其中 evaluate | evaluate 占比 |",
        "| --- | ---: | ---: | ---: |",
    ]
    for id, found in screens.items():
        share = found["evaluate"] / found["total"]
        lines.append(f"| {id} | {_ms(found['total'])} | {_ms(found['evaluate'])} | {share:.0%} |")
    return "\n".join(lines) + "\n"


def _ms(seconds: float) -> str:
    return f"{seconds * 1000:,.0f}" if seconds >= 0.01 else f"{seconds * 1000:.2f}"


if __name__ == "__main__":
    np.seterr(all="ignore")
    raise SystemExit(main())
