// Run with `npm test`. When the ready-made price condition is still worth offering, and what adding it writes.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { StrategySpec } from "../api/types.gen";
import { addPriceFloor, hasPriceFloor, PRICE_FLOOR } from "./priceFloor.ts";

const floor = { name: "不要低价股", expr: ["GE", "close", 1] };

test("a price floor counts by what it asks, wherever every stock must pass it", () => {
  assert.equal(hasPriceFloor({}), false);
  assert.equal(hasPriceFloor({ filters: [floor] }), true);
  assert.equal(hasPriceFloor({ filters: [{ ...floor, expr: ["GT", "close", 3] }] }), true);
  assert.equal(hasPriceFloor({ filters: [{ name: "都要", mode: "all", conditions: [floor] }] }), true);
});

test("one that lets a stock through does not count: lower, switched off, or one of several to choose from", () => {
  assert.equal(hasPriceFloor({ filters: [{ ...floor, expr: ["GT", "close", 0.5] }] }), false);
  assert.equal(hasPriceFloor({ filters: [{ ...floor, enabled: false }] }), false);
  assert.equal(hasPriceFloor({ filters: [{ name: "任一", mode: "any", conditions: [floor] }] }), false);
});

test("adding it keeps the other conditions and takes a free name", () => {
  const spec: StrategySpec = { filters: [{ name: PRICE_FLOOR, expr: ["GT", "close", 0.5] }] };
  addPriceFloor(spec);
  assert.deepEqual(spec.filters?.[1], { name: `${PRICE_FLOOR} 2`, expr: ["GE", "close", 1] });
  assert.equal(spec.filters?.length, 2);
  assert.equal(hasPriceFloor(spec), true);
});
