// Run with `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { isHere, jobView } from "./jobstate.ts";

test("a cancelled job leaves the page ready to start again, with no progress shown", () => {
  assert.deepEqual(jobView({ state: "running" }), { active: true, canStart: false, cancelled: false });
  assert.deepEqual(jobView({ state: "cancelled" }), { active: false, canStart: true, cancelled: true });
});

test("queued counts as in progress; no job, success and failure allow a new start", () => {
  assert.equal(jobView({ state: "queued" }).canStart, false);
  for (const j of [null, { state: "succeeded" as const }, { state: "failed" as const }]) assert.equal(jobView(j).canStart, true);
});

test("a job is the folder in use's when it names that one or none; one of another folder, or of one not known yet to be it, is not", () => {
  assert.equal(isHere({}, "/data"), true);
  assert.equal(isHere({ home: null }, null), true);
  assert.equal(isHere({ home: "/data" }, "/data"), true);
  assert.equal(isHere({ home: "/old" }, "/data"), false);
  assert.equal(isHere({ home: "/data" }, null), false);
});
