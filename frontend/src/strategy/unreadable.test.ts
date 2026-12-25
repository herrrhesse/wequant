import assert from "node:assert/strict";
import { test } from "node:test";
import { byNewer, countOf, strategyNames, unreadableOf } from "./unreadable.ts";

const row = { id: "s-1", name: "动量", created_at: "", archived: false, versions: 1, current_n: 1, current_hash: "", current_saved_at: "", mode: "form" as const };
const lost = { id: "s-2", name: "低波动", code: "hash_mismatch", hint: "坏了" };
const newer = { id: "s-3", name: null, code: "saved_by_newer", hint: "更新版本保存的" };

test("strategies that do not read keep their name, or their id without one; without the field there are none", () => {
  const list = { rows: [row], unreadable: [lost, newer] };
  assert.deepEqual(unreadableOf(list), [lost, newer]);
  assert.deepEqual(Object.fromEntries(strategyNames(list)), { "s-1": "动量", "s-2": "低波动", "s-3": "s-3" });
  assert.deepEqual(unreadableOf({ rows: [row] }), []);
  assert.deepEqual(Object.fromEntries(strategyNames({ rows: [row] })), { "s-1": "动量" });
  assert.deepEqual(unreadableOf(undefined), []);
  assert.equal(strategyNames(undefined).size, 0);
});

test("one a newer WeQuant saved is told apart from those that are damaged", () => {
  assert.deepEqual([lost, newer].map(byNewer), [false, true]);
  assert.deepEqual(countOf([lost, newer, lost]), [1, 2]);
  assert.deepEqual(countOf([]), [0, 0]);
});
