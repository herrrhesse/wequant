import assert from "node:assert/strict";
import { test } from "node:test";
import type { StrategySpec } from "../api/types.gen";
import { blank } from "./model.ts";
import { sectionStates } from "./sections.ts";

const said = (spec: StrategySpec, locs: (string | number)[][] = []) => sectionStates(spec, locs).map((s) => `${s.id}${s.used ? " used" : ""}${s.wrong ? ` ${s.wrong} wrong` : ""}`);

test("a section is in use once something is set in it; scope and trading always are; a switched-off one is not", () => {
  assert.deepEqual(said(blank()), ["scope used", "filters", "factors", "trade used", "sell", "market"]);
  const c = { name: "a", expr: ["GT", "close", 1] };
  const full = { ...blank(), filters: [{ name: "g", conditions: [c] }], factors: [c], sell: { cooldown_days: 3 }, market: { index: "000300.SH", expr: { text: "C>1" } } } as unknown as StrategySpec;
  assert.ok(sectionStates(full, []).every((s) => s.used));
  const off = { ...blank(), filters: [{ ...c, enabled: false }, { name: "g", enabled: false, conditions: [c] }, { name: "h", conditions: [{ ...c, enabled: false }] }], factors: [{ ...c, enabled: false }], sell: { sell_when: { ...c, enabled: false }, cooldown_days: 0 }, market: { index: "000300.SH", expr: { text: "C>1" }, enabled: false } } as unknown as StrategySpec;
  assert.deepEqual(said(off), said(blank()));
});

test("what is wrong is counted in the section where it is corrected; of the strategy as a whole, in none", () => {
  assert.deepEqual(said(blank(), [["filters", 0, "expr"], ["filters", 1], ["max_weight"], ["universe"], []]), ["scope used 1 wrong", "filters 2 wrong", "factors", "trade used 1 wrong", "sell", "market"]);
});
