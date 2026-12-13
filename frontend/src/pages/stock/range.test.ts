// Run with `npm test`. Synthetic dates only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { dateWindow } from "./range.ts";

const LAST = "2026-12-11";

test("without a focus day the range ends on the last trading day", () => {
  assert.deepEqual(dateWindow(12, LAST, "2000-01-04", null), { start: "2025-12-11", end: LAST });
  assert.deepEqual(dateWindow(3, LAST, "2000-01-04", null), { start: "2026-09-11", end: LAST });
});

test("a focus day long ago has about as many months before it as after it", () => {
  const w = dateWindow(12, LAST, "2000-01-04", "2025-06-03");
  assert.deepEqual(w, { start: "2024-12-03", end: "2025-12-03" });
  const w3 = dateWindow(36, LAST, "2000-01-04", "2010-03-01");
  assert.ok(w3.start! < "2008-09-15" && w3.end > "2011-08-15", JSON.stringify(w3));
});

test("a focus day near the end: the range ends on the last trading day and starts a span before it", () => {
  assert.deepEqual(dateWindow(12, LAST, "2000-01-04", LAST), { start: "2025-12-11", end: LAST });
  assert.deepEqual(dateWindow(12, LAST, "2000-01-04", "2026-10-01"), { start: "2025-12-11", end: LAST });
});

test("all the data whatever the focus", () => {
  assert.deepEqual(dateWindow(null, LAST, "2000-01-04", "2010-03-01"), { start: "2000-01-04", end: LAST });
  assert.deepEqual(dateWindow(null, LAST, null, null), { start: null, end: LAST });
});
