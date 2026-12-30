import assert from "node:assert/strict";
import { test } from "node:test";
import type { DailyRow, OrderCounts, Warning } from "../api/types.gen";
import { runNote } from "./notes.ts";

const orders = (filled: number, rejected: Record<string, number> = {}): OrderCounts => {
  const n = Object.values(rejected).reduce((a, b) => a + b, 0);
  return { total: filled + n, filled, partial: 0, rejected: n, rejected_by_reason: rejected, forced: {} };
};
/** idle days without a holding, then ten with. */
const daily = (idle: number, held = 10) => Array.from({ length: idle + held }, (_, i) => ({ date: `d${i}`, positions: i < idle ? 0 : 5 })) as DailyRow[];
const none: Warning[] = [];

test("a run without holdings says why there are none", () => {
  assert.deepEqual(runNote({ orders: orders(0), daily: daily(50, 0), warnings: [{ code: "no_picks", params: {} } as Warning] }), { kind: "none_picked" });
  assert.deepEqual(runNote({ orders: orders(0), daily: daily(50, 0), warnings: none }), { kind: "no_orders" });
  assert.deepEqual(runNote({ orders: orders(0, { lot: 7, limit_up: 2 }), daily: daily(50, 0), warnings: none }), { kind: "nothing_filled", orders: 9, reason: "lot", count: 7 });
});

test("most orders refused, or money idle for long at the start, is said; an ordinary run says nothing", () => {
  assert.deepEqual(runNote({ orders: orders(4, { cash: 1, lot: 5 }), daily: daily(3), warnings: none }), { kind: "most_rejected", orders: 10, rejected: 6, reason: "lot", count: 5 });
  assert.deepEqual(runNote({ orders: orders(10), daily: daily(250), warnings: none }), { kind: "late_start", from: "d250", days: 250 });
  assert.equal(runNote({ orders: orders(10, { lot: 2 }), daily: daily(22), warnings: none }), null);
});
