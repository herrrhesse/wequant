// Run with `npm test`. Synthetic strategies and funnels shaped like the backend's (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { FunnelStep, StrategySpec } from "../api/types.gen";
import { boxes, counts, cutAlone, deltas, metricKey, metricName, nextFactor, readCondition, rejectWords, scopeInstead, stepValue, uniqueName, writeCondition } from "./model.ts";

const step = (name: string, kind: FunnelStep["kind"], passed: number, left: number | null): FunnelStep => ({ step: name, kind, chain: left !== null, passed, left, mode: null, members: null });

test("a factor added is one the strategy has not yet", () => {
  const factors = [];
  for (let i = 0; i < 4; i++) {
    const m = nextFactor(factors);
    factors.push({ name: metricName(m), expr: JSON.parse(metricKey(m)) });
  }
  assert.deepEqual(factors.map((f) => f.name), ["60 日涨跌幅", "20 日涨跌幅", "60 日波动率", "20 日平均成交额"]);
});

test("consecutive plain conditions share one box; each group is its own box, in filter order", () => {
  const c = (name: string) => ({ name, expr: ["GT", "close", 1] });
  const spec: StrategySpec = { filters: [c("a"), c("b"), { name: "g", mode: "any", conditions: [c("x"), c("y")] }, c("d")] };
  const b = boxes(spec);
  assert.deepEqual(b.map((x) => [x.group, x.mode, x.items.map((i) => i.c.name)]), [[null, "all", ["a", "b"]], [2, "any", ["x", "y"]], [null, "all", ["d"]]]);
  assert.deepEqual(b[1]?.items[1]?.path, ["filters", 2, "conditions", 1]);
});

test("a condition cuts alone the pool size minus what passes it on its own; a pool step, the scope minus its own pass", () => {
  const c = counts([step("universe", "universe", 59, 59), step("index", "pool", 30, 30), step("exclude_st", "pool", 58, 29), step("amt", "condition", 20, 18)]);
  assert.equal(c.pool, 29);
  assert.equal(cutAlone(c, "amt", "condition"), 9);
  assert.equal(cutAlone(c, "exclude_st", "pool"), 1);
  assert.equal(c.left.get("amt"), 18);
});

test("deltas show how each step's left count changed", () => {
  const a = counts([step("amt", "condition", 20, 18), step("hit", "condition", 7, null)]);
  const b = counts([step("amt", "condition", 25, 21), step("hit", "condition", 5, null)]);
  assert.deepEqual([...deltas(a, b)], [["amt", "+3"], ["hit", "−2"]]);
});

test("a value in display units is written in backend units and reads back the same", () => {
  const row = readCondition(["GT", ["MA", "amount", 20], 100000000]);
  assert.equal(row.custom, false);
  if (row.custom) return;
  assert.equal(row.value, "1");
  assert.deepEqual(writeCondition({ ...row, value: "2.5" }), ["GT", ["MA", "amount", 20], 250000000]);
  assert.equal(writeCondition({ ...row, value: "" }), null);
});

test("a taken name gets the next free number", () => {
  assert.equal(uniqueName("动量", new Set(["动量", "动量 2"])), "动量 3");
  assert.equal(uniqueName("新", new Set()), "新");
});

test("a judgment-chain value reads in the condition's unit, as a rank or a percentile, and never as a raw number", () => {
  const spec: StrategySpec = {
    filters: [
      { name: "amt", expr: ["GT", ["MA", "amount", 20], 300000000] },
      { name: "top", expr: ["LE", ["CS_RANK", ["MUL", "close", -1]], 10] },
      { name: "pct", expr: ["LE", ["CS_PCT", "close"], 0.5] },
      { name: "raw", expr: ["GT", ["MA", "close", 5], ["MA", "close", 20]] },
    ],
  };
  assert.equal(stepValue(spec, { name: "amt", value: 931789000 }), "9.318亿元");
  assert.equal(stepValue(spec, { name: "top", value: 3 }), "第 3 名");
  assert.equal(stepValue(spec, { name: "pct", value: 0.0301508 }), "百分位 3");
  assert.equal(stepValue(spec, { name: "raw", value: 1.23 }), "");
});

test("what a condition read for a stock: its value and what is asked, in the condition's unit", () => {
  const c = (name: string, expr: unknown) => ({ name, expr }) as { name: string; expr: string };
  const spec: StrategySpec = {
    filters: [
      c("额", ["GT", ["MA", "amount", 20], 50000000]),
      c("价", ["LT", "close", 100]),
      { name: "组", mode: "all", conditions: [c("名次", ["LE", ["CS_RANK", ["MUL", ["MA", "amount", 20], -1]], 50])] },
      c("前一成", ["GT", ["CS_PCT", ["MA", "amount", 20]], 0.9]),
      c("公式", { text: "RSI > 5" }),
    ],
  };
  const words = (step: string, value: number | null, op: "gt" | "lt" | "le" | "between" | null, threshold: number | null, threshold_hi: number | null = null) => rejectWords(spec, step, { value, op, threshold, threshold_hi });
  assert.equal(words("额", 5420000, "gt", 50000000), "0.0542 亿元，要求大于 0.5 亿元");
  assert.equal(words("额", 49999900, "gt", 50000000), "0.499999 亿元，要求大于 0.5 亿元");
  assert.equal(words("价", 100, "lt", 100), "100 元，要求小于 100 元");
  assert.equal(words("名次", 120, "le", 50), "第 120 名，要求前 50 名");
  assert.equal(words("前一成", 0.85, "gt", 0.9), "百分位 85，要求大于 90");
  assert.equal(words("公式", 4.25, "gt", 5), "4.25，要求大于 5");
  assert.equal(words("公式", 9, "between", 1, 5), "9，要求在 1 至 5 之间");
  assert.equal(words("额", null, "gt", 50000000), "");
  assert.equal(words("组", null, null, null), "");
});

test("a template whose scope the data does not hold starts with the first one it does", () => {
  const scopes = [{ code: "all", legacy: false }, { code: "000300.SH", legacy: false }, { code: "000905.SH", legacy: false }, { code: "000906.SH", legacy: true }, { code: "stocks", legacy: false }];
  const holds = (...codes: string[]) => (code: string) => code !== "stocks" && !codes.includes(code);
  const all: StrategySpec = { pool: { index: null } };
  assert.equal(scopeInstead(all, scopes, holds("000300.SH", "000905.SH")), "000300.SH");
  assert.equal(scopeInstead({}, scopes, holds("000905.SH")), "000905.SH");
  assert.equal(scopeInstead(all, scopes, holds("all", "000300.SH", "000905.SH")), null);
  assert.equal(scopeInstead(all, scopes, holds()), null); // a list of the user's own: no scope is whole
  assert.equal(scopeInstead(all, scopes, holds("000906.SH")), null);
  assert.equal(scopeInstead({ pool: { index: "000300.SH" } }, scopes, holds()), "all");
  assert.equal(scopeInstead({ pool: { index: "000300.SH" } }, scopes, holds("000300.SH")), null);
  assert.equal(scopeInstead({ pool: { stocks: { codes: ["600000.SH"] } } as StrategySpec["pool"] }, scopes, holds("000300.SH")), null);
});
