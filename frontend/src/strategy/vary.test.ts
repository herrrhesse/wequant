import assert from "node:assert/strict";
import { test } from "node:test";
import type { StrategySpec } from "../api/types.gen.ts";
import { isNow, range, readValues, renamed, shared, variables } from "./vary.ts";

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
  // In JSON: the numbers of the comparison itself, not the one within what it compares.
  assert.deepEqual(shown["strategy.filters.2.expr.2"], ["条件“价格”里的第 1 个数", 5]);
  assert.deepEqual(shown["strategy.filters.2.expr.3"], ["条件“价格”里的第 2 个数", 80]);
  assert.equal(shown["strategy.filters.1.conditions.1.expr.2"], undefined); // a formula has no number of its own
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
  const say = (key: string, v: number | null) => variables({ ...spec, factors: [{ name: "a：b（c）", expr: "close" }, { name: "d", expr: "open" }] } as unknown as StrategySpec, { slippage_bps: 5 }).find((x) => x.key === key)!.say(v);
  assert.equal(say("strategy.top_n", 10), "持有 10 只");
  assert.equal(say("strategy.top_n", null), "持有 不设");
  assert.equal(say("strategy.every", 2), "调仓间隔 2 周");
  assert.equal(say("strategy.sell.stop_loss", 7.5), "止损 7.5%");
  assert.equal(say("strategy.sell.max_hold_days", 20), "持满卖出 20 个交易日");
  assert.equal(say("strategy.hold_rank", 15), "已持有的在前几名就继续持有 15");
  assert.equal(say("execution.slippage_bps", 10), "滑点万分之 10");
  assert.equal(say("strategy.filters.0", 0.5), "20 日平均成交额大于 0.5亿元"); // the condition's own words
  assert.equal(say("strategy.filters.1.conditions.0", 20), "强势 20%");
  assert.equal(say("strategy.filters.2.expr.3", 90), "条件“价格”里的第 2 个数 90");
  assert.equal(say("strategy.factors.0.weight", 2), "因子“a：b（c）”的权重 2"); // the user's words stay whole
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
  const next = renamed(tried as unknown as StrategySpec, spec, [["strategy", "filters", 0, "expr", 2], ["strategy", "filters", 1, "conditions", 0, "expr", 2], ["strategy", "top_n"]]);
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
