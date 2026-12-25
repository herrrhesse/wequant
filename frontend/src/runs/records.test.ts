import assert from "node:assert/strict";
import { test } from "node:test";
import { noRerun, noVersionName, unreadableRuns } from "./records.ts";

test("why a run cannot be run again: from Python first, then the rules changed since, else its data is gone", () => {
  assert.equal(noRerun({ rerunnable: true }), null);
  assert.equal(noRerun({ rerunnable: false }), "gone");
  assert.equal(noRerun({ rerunnable: false, outdated: true }), "outdated");
  assert.equal(noRerun({ rerunnable: false, from_python: true }), "python");
  assert.equal(noRerun({ rerunnable: false, from_python: true, outdated: true }), "python");
});

test("a data version without a name: deleted in the Python version, not known in the app, neither before it is known which answers", () => {
  assert.equal(noVersionName(false), "已清理");
  assert.equal(noVersionName(true), "不知道");
  assert.equal(noVersionName(null), "—");
});

test("the files that do not open as a run; none from Python, which leaves the field out", () => {
  const file = { file: "a.wqrun", id: null, code: "bad_name", bytes: 1, modified_at: null, hint: "" };
  assert.deepEqual(unreadableRuns({ total: 0, offset: 0, limit: 5, rows: [], unreadable: [file] }), [file]);
  assert.deepEqual(unreadableRuns({ total: 0, offset: 0, limit: 5, rows: [] }), []);
  assert.deepEqual(unreadableRuns(undefined), []);
});
