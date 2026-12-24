// Run with `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { current, givesWay, isHere, jobView, stoppedFor } from "./jobstate.ts";
import type { JobInfo } from "./types.gen.ts";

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

test("the job at work, else the next in the queue, whatever the order they are listed in", () => {
  const job = (id: number, state: string, position: number | null = null) => ({ id, state, position }) as JobInfo;
  assert.equal(current([]), null);
  assert.equal(current([job(1, "succeeded"), job(2, "cancelled")]), null);
  assert.equal(current([job(1, "queued", 3), job(2, "queued", 1), job(3, "queued", 2), job(4, "failed")])?.id, 2);
  assert.equal(current([job(1, "queued", 1), job(2, "running")])?.id, 2);
});

test("the App's history and widening give way to an update; nothing else does, nor anything of the Python version's", () => {
  for (const kind of ["data_backfill", "data_extend"]) {
    assert.equal(givesWay({ kind, home: "/data" }), true);
    assert.equal(givesWay({ kind }), false);
    assert.equal(givesWay({ kind, home: null }), false);
  }
  for (const kind of ["data_build", "data_update", "backtest", "data_relocate"]) assert.equal(givesWay({ kind, home: "/data" }), false);
});

test("what stopped for the newest update and did not go on after it: until it is carried on, or the user updates again", () => {
  const job = (j: object) => ({ kind: "data_backfill", home: "/data", state: "failed", ended_at: null, ...j }) as JobInfo;
  const update = job({ id: 5, kind: "data_update", ended_at: "2026-12-24T10:00:00Z" });
  const history = job({ id: 4, ended_at: "2026-12-24T10:00:01Z" });
  const none = new Set<number>();
  const ids = (jobs: JobInfo[], past = none, here = "/data") => stoppedFor(jobs, here, past)?.stopped.map((j) => j.id) ?? null;
  assert.deepEqual(ids([update, history]), [4]);
  assert.equal(stoppedFor([update, history], "/data", none)?.update.id, 5);
  // Whatever became of the update itself, in this folder or another one, and both kinds at once.
  assert.deepEqual(ids([{ ...update, state: "succeeded" }, history]), [4]);
  assert.deepEqual(ids([update, { ...history, home: "/old" }, job({ id: 6, kind: "data_extend", ended_at: update.ended_at })]), [4, 6]);
  // It went on and failed later, it had failed before, the user stopped it, it still goes on.
  for (const change of [{ ended_at: "2026-12-24T10:00:20Z" }, { ended_at: "2026-12-24T09:59:59Z" }, { state: "cancelled" }, { state: "running", ended_at: null }])
    assert.equal(ids([update, { ...history, ...change } as JobInfo]), null, JSON.stringify(change));
  // Carried on in its own folder; another folder's is not that.
  assert.equal(ids([update, history, job({ id: 7, state: "queued" })]), null);
  assert.deepEqual(ids([update, history, job({ id: 7, state: "queued", home: "/old" })]), [4]);
  // Updated again, WeQuant opened again, another folder's update.
  assert.equal(ids([update, history, job({ id: 8, kind: "data_update", state: "queued" })]), null);
  assert.equal(ids([update, history], new Set([4, 5])), null);
  assert.equal(ids([update, history], none, "/old"), null);
});
