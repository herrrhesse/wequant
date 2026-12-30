import assert from "node:assert/strict";
import { test } from "node:test";
import type { StrategyNumber, StrategySpec } from "../api/types.gen.ts";
import { groupWords, isNow, lineOf, range, readValues, renamed, shared, variables, within } from "./vary.ts";

const spec = {
  filters: [
    { name: "20 日平均成交额大于 0.3亿元", expr: ["GT", ["MA", "amount", 20], 30000000] },
    { name: "一组", mode: "any", conditions: [{ name: "强势", expr: ["GT", ["CS_PCT", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1]], 0.9] }, { name: "公式", expr: { text: "C>O" } }] },
    { name: "价格", expr: ["BETWEEN", ["MUL", "close", 2], 5, 80] },
  ],
  factors: [{ name: "动量", expr: "close", weight: 1 }],
  top_n: 20,
  period: "week",
  every: 2,
  sell: { stop_loss: 0.05 },
} as unknown as StrategySpec;

const byKey = (s: StrategySpec, key: string) => variables(s, { slippage_bps: 5 }).find((v) => v.key === key)!;

test("each number is where the backend looks for it, and as the strategy page shows it", () => {
  const shown = Object.fromEntries(variables(spec, { slippage_bps: 5 }).map((v) => [v.at.join("."), [v.name, v.now]]));
  assert.deepEqual(shown["strategy.top_n"], ["持有（只）", 20]);
  assert.deepEqual(shown["strategy.every"], ["调仓间隔（周）", 2]);
  assert.deepEqual(shown["strategy.filters.0.expr.2"], ["20 日平均成交额大于（亿元）", 0.3]);
  assert.deepEqual(shown["strategy.filters.1.conditions.0.expr.2"], ["强势（%）", 10]); // the top 10%, which is above 0.9
  assert.deepEqual(shown["strategy.sell.stop_loss"], ["止损：较持仓成本下跌（%）", 5]);
  assert.deepEqual(shown["strategy.sell.take_profit"], ["止盈：较持仓成本上涨（%）", null]);
  assert.deepEqual(shown["execution.slippage_bps"], ["滑点（万分之几）", 5]);
  assert.equal(shown["strategy.factors.0.weight"], undefined); // the only factor's weight changes nothing
});

test("a value goes out in the backend's unit, and comes back as typed", () => {
  const [amount, top, stop] = [byKey(spec, "strategy.filters.0"), byKey(spec, "strategy.filters.1.conditions.0"), byKey(spec, "strategy.sell.stop_loss")];
  assert.equal(amount.toBackend(0.5), 50000000);
  assert.ok(Math.abs(top.toBackend(20) - 0.8) < 1e-12);
  assert.equal(stop.toBackend(7), 0.07);
  for (const [v, x] of [[amount, 0.7], [top, 35], [stop, 7.5]] as const) assert.equal(v.toShown(v.toBackend(x)), x);
});

test("a value is said in few words, as a backtest is named by it", () => {
  const renamedSpec = { filters: [{ name: "20 日平均成交额大于 0.5亿元" }] } as unknown as StrategySpec;
  const say = (key: string, v: number | null) => variables({ ...spec, factors: [{ name: "a：b（c）", expr: "close" }, { name: "d", expr: "open" }] } as unknown as StrategySpec, { slippage_bps: 5 }).find((x) => x.key === key)!.say(v, renamedSpec);
  assert.equal(say("strategy.top_n", 10), "持有 10 只");
  assert.equal(say("strategy.top_n", null), "持有 不设");
  assert.equal(say("strategy.every", 2), "调仓间隔 2 周");
  assert.equal(say("strategy.sell.stop_loss", 7.5), "止损 7.5%");
  assert.equal(say("strategy.sell.max_hold_days", 20), "持满卖出 20 个交易日");
  assert.equal(say("strategy.hold_rank", 15), "已持有的在前几名就继续持有 15");
  assert.equal(say("execution.slippage_bps", 10), "滑点万分之 10");
  assert.equal(say("strategy.filters.0", 0.5), "20 日平均成交额大于 0.5亿元"); // the condition's name with it
  assert.equal(say("strategy.filters.1.conditions.0", 20), "强势 20%");
  assert.equal(say("strategy.factors.0.weight", 2), "因子“a：b（c）”的权重 2"); // the user's words stay whole
});

// What the backend finds in this strategy, its texts shortened by hand.
const formulas = {
  filters: [
    { name: "20 日涨跌幅大于 5%", expr: ["GT", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], 0.05] },
    { name: "一组", conditions: [{ name: "价格", expr: { text: "C>5 AND C<5*MA(C,5)" } }, { name: "停用的", enabled: false, expr: ["GT", "close", 7] }] },
  ],
  factors: [{ name: "60 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 60]], 1] }, { name: "我的", expr: { text: "MA(C,30)" } }],
  sell: { sell_when: { name: "卖点", expr: { text: "C<MA(C,10)" } } },
  market: { index: "000300.SH", expr: { text: "C > MA(C, 60)" } },
  weighting: "formula",
  formula: { text: "1/MA(C,40)" },
} as unknown as StrategySpec;
const number = (at: (string | number)[], value: number, before = "", after = "", whole = true, fixed = false): StrategyNumber => ({ at: ["strategy", ...at], value, before, written: String(value), after, whole, fixed });
const numbers = [
  number(["filters", 0, "expr", 1, 1, 2, 2], 20),
  number(["filters", 0, "expr", 1, 2], 1, "", "", true, true),
  number(["filters", 0, "expr", 2], 0.05),
  number(["filters", 1, "conditions", 0, "expr", "text", 0], 5, "C>", " AND C<5*MA(C,5)", false),
  number(["filters", 1, "conditions", 0, "expr", "text", 1], 5, "C>5 AND C<", "*MA(C,5)", false),
  number(["filters", 1, "conditions", 0, "expr", "text", 2], 5, "C>5 AND C<5*MA(C,", ")"),
  number(["factors", 0, "expr", 1, 2, 2], 60),
  number(["factors", 0, "expr", 2], 1, "", "", true, true),
  number(["factors", 1, "expr", "text", 0], 30, "MA(C,", ")"),
  number(["sell", "sell_when", "expr", "text", 0], 10, "C<MA(C,", ")"),
  number(["market", "expr", "text", 0], 60, "C > MA(C, ", ")"),
  number(["formula", "text", 0], 40, "1/MA(C,", ")"),
];

test("the numbers within formulas, by where they stand; of what the form built the days alone", () => {
  const vars = variables(formulas, undefined, numbers).filter((v) => numbers.some((n) => n.at.join() === v.at.join()));
  assert.deepEqual(vars.map((v) => [v.name, v.now, within(v) && lineOf(within(v)!), v.whole]), [
    ["20 日涨跌幅大于（%）", 5, null, false],
    ["条件“20 日涨跌幅大于 5%”的天数", 20, null, true],
    ["条件“价格”里的第 1 个 5", 5, "C>5 AND C<5*MA(C,5)", false],
    ["条件“价格”里的第 2 个 5", 5, "C>5 AND C<5*MA(C,5)", false],
    ["条件“价格”里的第 3 个 5", 5, "C>5 AND C<5*MA(C,5)", true],
    ["因子“60 日涨跌幅”的天数", 60, null, true],
    ["因子“我的”里的 30", 30, "MA(C,30)", true],
    ["卖出公式里的 10", 10, "C<MA(C,10)", true],
    ["大盘均线的天数", 60, null, true],
    ["权重公式里的 40", 40, "1/MA(C,40)", true],
  ]);
  assert.ok(!variables(formulas, undefined, numbers).some((v) => v.name.includes("停用的"))); // nothing in it is in use
  assert.equal(variables(formulas, undefined).length, variables(formulas, undefined, numbers).length - 9); // the others are there without them
});

test("a group in words: a condition the form built by its new name, once for both of its numbers; a number of a formula by what it was", () => {
  const vars = variables(formulas, undefined, numbers);
  const of = (at: string) => vars.find((v) => v.at.join(".") === `strategy.${at}`)!;
  const tried = structuredClone(formulas) as unknown as { filters: { expr: [string, [string, [string, string, [string, string, number]]], number] }[]; factors: { expr: [string, [string, string, [string, string, number]]] }[] };
  tried.filters[0]!.expr[1][1][2][2] = 10;
  tried.filters[0]!.expr[2] = 0.08;
  tried.factors[0]!.expr[1][2][2] = 120;
  const [days, asked, factor] = [of("filters.0.expr.1.1.2.2"), of("filters.0.expr.2"), of("factors.0.expr.1.2.2")];
  const next = renamed(tried as unknown as StrategySpec, formulas, [days, asked, factor], [10, 8, 120]);
  assert.deepEqual([next.filters![0]!.name, next.factors![0]!.name], ["10 日涨跌幅大于 8%", "120 日涨跌幅"]);
  assert.deepEqual(groupWords([days, asked], [10, 8], next), ["10 日涨跌幅大于 8%"]);
  assert.deepEqual(groupWords([factor, of("market.expr.text.0")], [120, 90], next), ["120 日涨跌幅", "大盘均线的天数 90"]);
  assert.deepEqual(groupWords([of("factors.1.expr.text.0")], [15], next), ["因子“我的”里的 30 改为 15"]);
});

test("a name with the number in it goes with the number, where both have it once", () => {
  const above = (name: string, text: string) => ({ filters: [{ name, expr: { text } }] }) as unknown as StrategySpec;
  const at = (i: number) => ["filters", 0, "expr", "text", i];
  const line = above("在 120 日均线之上", "C>MA(C,120)");
  const [v] = variables(line, undefined, [number(at(0), 120, "C>MA(C,", ")")]).filter((x) => x.found);
  const next = renamed(above("在 120 日均线之上", "C>MA(C,150)"), line, [v!], [150]);
  assert.equal(next.filters![0]!.name, "在 150 日均线之上");
  assert.deepEqual(groupWords([v!], [150], next), ["在 150 日均线之上"]);
  assert.equal(variables(above("在 1200 日均线之上", "C>MA(C,120)"), undefined, [number(at(0), 120)]).find((x) => x.found)!.named, undefined);
  assert.ok(variables(above("高于 5 元", "C>5 AND MA(C,5)>1"), undefined, [number(at(0), 5), number(at(1), 5), number(at(2), 1)]).every((x) => !x.named));
});

test("the values typed: separated by anything usual; 不设 where the number can be left out; what is wrong is said", () => {
  const whole = { whole: true, optional: true };
  assert.deepEqual(readValues("5，10 20、不设", whole), { values: [5, 10, 20, null], wrong: null });
  assert.equal(readValues("5% 7.5%", { whole: false, optional: false }).wrong, null);
  assert.equal(readValues("5, 7.5", whole).wrong, "“7.5”要填整数");
  assert.equal(readValues("5, 五", whole).wrong, "“五”不是数字");
  assert.equal(readValues("5, 10, 5", whole).wrong, "“5”填了两次");
  assert.equal(readValues("5, 不设", { whole: true, optional: false }).wrong, "这一项不能写“不设”");
  assert.equal(readValues("20", whole).wrong, "至少填两个值才能比较");
});

test("a range has both ends in it, without the noise of adding up", () => {
  assert.equal(range(5, 20, 5), "5, 10, 15, 20");
  assert.equal(range(0.1, 0.4, 0.1), "0.1, 0.2, 0.3, 0.4");
  assert.equal(range(5, 18, 5), "5, 10, 15");
  assert.equal(range(5, 1, 1), "");
  assert.equal(range(5, 10, 0), "");
});

test("a condition the form named after its number is named after the new one; the user's own name stays", () => {
  const tried = structuredClone(spec) as unknown as { filters: [{ expr: unknown[] }, { conditions: [{ expr: unknown[] }] }] };
  tried.filters[0].expr[2] = 50000000;
  tried.filters[1].conditions[0].expr[2] = 0.8;
  const next = renamed(tried as unknown as StrategySpec, spec, [["strategy", "filters", 0, "expr", 2], ["strategy", "filters", 1, "conditions", 0, "expr", 2], ["strategy", "top_n"]].map((at) => ({ at })), []);
  assert.equal(next.filters![0]!.name, "20 日平均成交额大于 0.5亿元");
  assert.equal((next.filters![1] as { conditions: { name: string }[] }).conditions[0]!.name, "强势");
});

test("the group with the strategy's own numbers is known, also where a number is not set", () => {
  const vars = [byKey(spec, "strategy.top_n"), byKey(spec, "strategy.sell.take_profit"), byKey(spec, "strategy.filters.1.conditions.0")];
  assert.equal(isNow([20, null, 0.9], vars), true);
  assert.equal(isNow([20, 0.1, 0.9], vars), false);
  assert.equal(isNow([10, null, 0.9], vars), false);
});

test("a warning of every group is said once, with its numbers only where they are the same in each", () => {
  const w = (code: string, days = 0) => ({ code, text: "", params: { days } });
  const groups = [[w("scope", 1), w("stale", 5), w("no_picks")], [w("stale", 9), w("scope", 1)]];
  assert.deepEqual(shared(groups).map((x) => [x.w.code, x.same]), [["scope", true], ["stale", false]]);
  assert.deepEqual(shared([]), []);
});
