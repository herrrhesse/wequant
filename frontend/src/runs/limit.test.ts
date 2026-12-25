import assert from "node:assert/strict";
import { test } from "node:test";
import { overLimit } from "./limit.ts";

const usage = (runs: number, free_runs: number, runs_kept?: string) => ({ runs, runs_limit: 100, free_runs, ...(runs_kept && { runs_kept }) });

test("over the limit: by how much, and whether what goes by itself is enough", () => {
  assert.equal(overLimit(usage(99, 0)), null);
  assert.equal(overLimit(usage(100, 0)), null);
  assert.deepEqual(overLimit(usage(130, 40)), { bytes: 30, then: "fits" });
  assert.deepEqual(overLimit(usage(130, 30)), { bytes: 30, then: "fits" });
  assert.deepEqual(overLimit(usage(130, 29)), { bytes: 30, then: "still" });
  assert.deepEqual(overLimit(usage(130, 0)), { bytes: 30, then: "none" });
});

test("nothing is said of the limit while nothing is cleaned up", () => {
  assert.equal(overLimit(usage(130, 0, "设置读不出来")), null);
});
