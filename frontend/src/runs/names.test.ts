// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { besideName, draftRunName, groupRunName, runName, strategyOf } from "./names.ts";

const names = new Map([["s1", "甲"], ["s2", "乙"], ["s3", "丙"]]);

test("without a name of its own a run has every saved strategy's with its content, once each; past two the rest are counted; none is guessed", () => {
  assert.equal(strategyOf([], names), "未保存的策略");
  assert.equal(strategyOf([{ id: "gone", n: 1 }], names), "未保存的策略");
  assert.equal(strategyOf([{ id: "s1", n: 1 }, { id: "s1", n: 2 }], names), "甲");
  assert.equal(strategyOf([{ id: "s1", n: 1 }, { id: "s2", n: 3 }], names), "甲、乙（内容相同）");
  assert.equal(strategyOf([{ id: "s1", n: 1 }, { id: "s2", n: 1 }, { id: "gone", n: 1 }, { id: "s3", n: 1 }], names), "甲、乙 等 3 个（内容相同）");
  assert.equal(runName({ saved_as: [{ id: "s1", n: 1 }] }, names), "甲"); // the Python version's
  assert.equal(runName({ saved_as: [{ id: "s1", n: 1 }], name: null }, names), "甲");
});

test("a name of its own stands first, its strategy beside it unless that is the same", () => {
  const run = { saved_as: [{ id: "s1", n: 1 }], name: "止损试验" };
  assert.deepEqual([runName(run, names), besideName(run, names)], ["止损试验", "甲"]);
  assert.equal(besideName({ ...run, saved_as: [] }, names), "未保存的策略");
  assert.equal(besideName({ ...run, name: "甲" }, names), "");
  assert.equal(besideName({ ...run, name: null }, names), "");
});

test("the names the page gives: one line, 80 characters at most, the values of a group kept whole", () => {
  assert.equal(draftRunName("  我的\n策略 "), "我的 策略");
  assert.equal(draftRunName(" "), null);
  assert.equal([...draftRunName("长".repeat(90))!].length, 80);
  assert.equal(groupRunName("甲", ["持有 5 只", "止损 8%"]), "甲：持有 5 只，止损 8%");
  assert.equal(groupRunName("", ["持有 5 只"]), "持有 5 只");
  const long = groupRunName("长".repeat(90), ["持有 5 只"]);
  assert.equal([...long].length, 80);
  assert.ok(long.endsWith("…：持有 5 只"));
});
