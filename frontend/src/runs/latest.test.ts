import assert from "node:assert/strict";
import { test } from "node:test";
import type { RunRow } from "../api/types.gen.ts";
import { noRunOf } from "./latest.ts";

const page = (read: number, total: number) => ({ total, offset: 0, limit: 500, rows: Array.from({ length: read }, () => ({}) as RunRow) });

test("a strategy without a run is said not to have been run only if every run was read, else how many were", () => {
  assert.equal(noRunOf(page(0, 0)), "这个策略还没有回测过");
  assert.equal(noRunOf(page(500, 500)), "这个策略还没有回测过");
  assert.equal(noRunOf(page(500, 501)), "最近 500 次回测里没有这个策略");
  assert.equal(noRunOf(page(37, 60)), "最近 37 次回测里没有这个策略");
});

test("with a record that does not read, a strategy without a run is not said never to have been run", () => {
  const unreadable = [{ file: "a.wqrun", id: null, code: "bad_file", bytes: 1, modified_at: null, hint: "" }];
  assert.equal(noRunOf({ ...page(0, 0), unreadable }), "能读出来的记录里没有这个策略");
  assert.equal(noRunOf({ ...page(3, 3), unreadable }), "能读出来的记录里没有这个策略");
  assert.equal(noRunOf({ ...page(37, 60), unreadable }), "最近 37 次回测里没有这个策略");
});
