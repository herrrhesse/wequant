// What a test may do without against the Rust version (e2e/notNeeded.ts): only not_ported, only of what it names, and
// only while that is not ported.
import assert from "node:assert/strict";
import { test } from "node:test";
import { doesNotNeed, notNeeded, unexplained, type Logged } from "../../e2e/notNeeded.ts";

const refused = "Failed to load resource: the server responded with a status of 422 (Unprocessable Entity)";
const broke = "Failed to load resource: the server responded with a status of 500 (Internal Server Error)";
const annotations = [doesNotNeed("screen", "@job_events").annotation].flat() as { type: string; description?: string }[];

test("a test names the operations it does not need; a ported one is none of them, nor what other annotations say", () => {
  assert.deepEqual(notNeeded(annotations, new Set()), ["screen", "@job_events"]);
  assert.deepEqual(notNeeded(annotations, new Set(["screen"])), ["@job_events"]);
  assert.deepEqual(notNeeded([{ type: "skip", description: "screen" }, { type: "fixme" }], new Set()), []);
});

test("each answer of not_ported to an operation named takes the 422 logged for it", () => {
  const errors: Logged[] = [{ text: refused, op: "screen" }, { text: refused, op: "screen" }];
  assert.deepEqual(unexplained(errors, new Map([["screen", 2]]), ["screen"]), []);
});

test("left: another refusal of the same operation, its other errors, other operations, and what is about no request", () => {
  assert.deepEqual(unexplained([{ text: refused, op: "screen" }, { text: refused, op: "screen" }], new Map([["screen", 1]]), ["screen"]), [refused]);
  assert.deepEqual(unexplained([{ text: broke, op: "screen" }], new Map([["screen", 1]]), ["screen"]), [broke]);
  assert.deepEqual(unexplained([{ text: refused, op: "explain" }], new Map([["explain", 1]]), ["screen"]), [refused]);
  assert.deepEqual(unexplained([{ text: refused, op: null }, { text: "TypeError: x", op: null }], new Map([["screen", 2]]), ["screen"]), [refused, "TypeError: x"]);
});
