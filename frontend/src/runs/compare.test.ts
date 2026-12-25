// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { ExecutionSpec } from "../api/types.gen";
import { recordDiff, runName, sellDiff, settingsDiff, type Words } from "./compare.ts";

const w: Words = { of: (section, code) => `${section}:${code}`, index: (code) => `指数${code}` };
const base = {
  start: "2024-01-02",
  end: "2024-12-31",
  cash: 1_000_000,
  benchmark: "000300.SH",
  execution: { price: "open" as const, commission_rate: 0.0003, min_commission: 5, slippage_bps: 10, delisting: "auto" as const, failure_recovery: 0 },
};

test("two runs with the same settings differ in none; the defaults left out count as given", () => {
  assert.deepEqual(settingsDiff(base, structuredClone(base), w), []);
  assert.deepEqual(settingsDiff(base, { ...base, execution: { price: "open" } as never }, w), []);
});

test("only the settings that differ are listed, by the form's names, in the form's order", () => {
  const b = { ...base, cash: 2_000_000, benchmark: null, execution: { ...base.execution, price: "close" as const, slippage_bps: 2.5, delisting: "sell_at_last_close" as const } };
  assert.deepEqual(settingsDiff(base, b, w), [
    { name: "初始资金", a: "1,000,000 元", b: "2,000,000 元" },
    { name: "基准", a: "指数000300.SH", b: "不设基准" },
    { name: "成交价", a: "开盘价", b: "收盘价" },
    { name: "滑点（基点）", a: "10", b: "2.5" },
    { name: "退市处理", a: "按原因自动", b: "按最后收盘价卖出" },
  ]);
  assert.deepEqual(settingsDiff(base, { ...base, start: "2024-02-01" }, w), [{ name: "区间", a: "2024-01-02 至 2024-12-31", b: "2024-02-01 至 2024-12-31" }]);
});

test("退市处理: each setting has its own name, and a value without a name shows as it is, as for 成交价", () => {
  const shown = (over: Partial<typeof base.execution>) => settingsDiff({ ...base, execution: { ...base.execution, delisting: "?" as never, price: "?" as never } }, { ...base, execution: { ...base.execution, ...over } }, w);
  const modes: NonNullable<ExecutionSpec["delisting"]>[] = ["auto", "write_down", "sell_at_last_close", "hold"];
  assert.deepEqual(
    modes.map((delisting) => shown({ delisting: delisting as "auto" })),
    ["按原因自动", "减记", "按最后收盘价卖出", "照旧持有"].map((b) => [
      { name: "成交价", a: "?", b: "开盘价" },
      { name: "退市处理", a: "?", b },
    ]),
  );
});

test("two runs of different data say so: by the versions' names, by their numbers where the names read the same, and one of the Python version's as such", () => {
  const of = (store_version: number, data_version_name: string | null, more = {}) => ({ store_version, data_version_name, ...more });
  const diff = (a: ReturnType<typeof of>, b: ReturnType<typeof of>, app = true) => recordDiff(a, b, app).map((d) => [d.name, d.a, d.b]);
  assert.deepEqual(diff(of(2, "20251231.2"), of(2, "20251231.2")), []);
  assert.deepEqual(diff(of(1, "20251230.1"), of(2, "20251231.2")), [["数据版本", "20251230.1", "20251231.2"]]);
  assert.deepEqual(diff(of(2, "20251231.2"), of(2, "20251230.1")), [["数据版本", "20251231.2", "20251230.1"]]);
  assert.deepEqual(diff(of(1, null), of(2, "20251231.2"), false), [["数据版本", "已清理", "20251231.2"]]);
  assert.deepEqual(diff(of(1, null), of(2, null), false), [["数据版本", "已清理（编号 1）", "已清理（编号 2）"]]);
  assert.deepEqual(diff(of(1, null), of(1, null), false), []);
  const python = { from_python: true };
  assert.deepEqual(diff(of(2, "20251231.2", python), of(2, "20251231.2")), [["数据版本", "Python 版的 20251231.2", "20251231.2"]]);
  assert.deepEqual(diff(of(2, "20251231.2", python), of(2, "20251231.2", python)), []);
  assert.deepEqual(diff(of(1, null, python), of(2, null, python)), [["数据版本", "Python 版的（编号 1）", "Python 版的（编号 2）"]]);
  assert.deepEqual(diff(of(1, null), of(2, "20251231.2")), [["数据版本", "不知道", "20251231.2"]]);
  // One number and only one name: nothing says that they are two versions.
  assert.deepEqual(diff(of(2, null), of(2, "20251231.2")), []);
});

test("two runs by different rules say so, whichever of them is by the old ones", () => {
  const run = (outdated?: boolean) => ({ store_version: 2, data_version_name: "20251231.2", ...(outdated ? { outdated } : {}) });
  assert.deepEqual(recordDiff(run(true), run(), true), [{ name: "算法", a: "旧规则", b: "新规则" }]);
  assert.deepEqual(recordDiff(run(), run(true), true), [{ name: "算法", a: "新规则", b: "旧规则" }]);
  assert.deepEqual(recordDiff(run(true), run(true), true), []);
});

test("sell rules: none differ when both are the defaults, given or not", () => {
  assert.deepEqual(sellDiff(undefined, { mode: "rebalance", cooldown_days: 0, keep_over_stops: false }, w), []);
});

test("sell rules: only the ones that differ, by labels' names, a ratio as a percent and days as trading days", () => {
  const a = { mode: "rules" as const, stop_loss: 0.1, max_hold_days: 40, sell_when: { name: "J 下穿 K", expr: ["CROSS", "J", "K"] } };
  assert.deepEqual(sellDiff(a, undefined, w), [
    { name: "strategy_fields:sell.mode", a: "sell_modes:rules", b: "sell_modes:rebalance" },
    { name: "strategy_fields:sell.stop_loss", a: "10%", b: "不设" },
    { name: "strategy_fields:sell.max_hold_days", a: "40 个交易日", b: "不设" },
    { name: "strategy_fields:sell.sell_when", a: "J 下穿 K", b: "不设" },
  ]);
  assert.deepEqual(sellDiff({ sell_when: { name: "f", expr: [], enabled: false } }, { sell_when: { name: "f", expr: [] } }, w), [
    { name: "strategy_fields:sell.sell_when", a: "f（未启用）", b: "f" },
  ]);
});

test("sell rules: two formulas of one name that differ show their texts, or say so without them", () => {
  const f = (text: string) => ({ name: "卖点", expr: { text, period: "day" as const } });
  assert.deepEqual(sellDiff({ sell_when: f("C < MA(C, 20)") }, { sell_when: f("C < MA(C, 60)") }, w), [
    { name: "strategy_fields:sell.sell_when", a: "卖点：C < MA(C, 20)", b: "卖点：C < MA(C, 60)" },
  ]);
  assert.deepEqual(sellDiff({ sell_when: { name: "卖点", expr: ["LT", "C", 1] } }, { sell_when: { name: "卖点", expr: ["LT", "C", 2] } }, w), [
    { name: "strategy_fields:sell.sell_when", a: "卖点（条件不同）", b: "卖点（条件不同）" },
  ]);
});

test("a run is named by every saved strategy with its content, once each; past two the rest are counted; none is guessed", () => {
  const names = new Map([["s1", "甲"], ["s2", "乙"], ["s3", "丙"]]);
  assert.equal(runName([], names), "未保存的策略");
  assert.equal(runName([{ id: "gone", n: 1 }], names), "未保存的策略");
  assert.equal(runName([{ id: "s1", n: 1 }, { id: "s1", n: 2 }], names), "甲");
  assert.equal(runName([{ id: "s1", n: 1 }, { id: "s2", n: 3 }], names), "甲、乙（内容相同）");
  assert.equal(runName([{ id: "s1", n: 1 }, { id: "s2", n: 1 }, { id: "gone", n: 1 }, { id: "s3", n: 1 }], names), "甲、乙 等 3 个（内容相同）");
});
