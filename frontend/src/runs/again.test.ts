// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import type { RunDetail } from "../api/types.gen";
import { sameSettings } from "./again.ts";

const made = { start: "2024-01-02", end: "2024-12-31", cash: 500_000, execution: { price: "close" }, data: { anomalies: "exclude_day" }, benchmark: null };
const run = (saved_as: { id: string; n: number }[]) => ({ ...made, id: "0a", saved_as, strategy: { top_n: 5 }, metrics_spec: { periods_per_year: 244 } }) as unknown as RunDetail;

test("everything a run was made with, and the strategy by the version saved then", () => {
  const all = { ...made, metrics: { periods_per_year: 244 }, save: true };
  assert.deepEqual(sameSettings(run([{ id: "s-1", n: 2 }, { id: "s-2", n: 1 }])), { ...all, saved: { id: "s-1", n: 2 } });
  assert.deepEqual(sameSettings(run([])), { ...all, strategy: { top_n: 5 } });
  assert.deepEqual(sameSettings({ ...run([]), name: "止损试验" }), { ...all, strategy: { top_n: 5 }, name: "止损试验" });
});
