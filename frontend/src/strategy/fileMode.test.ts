// Run with `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { isModeOpen } from "./fileMode.ts";

test("a file says whether its strategy was made in the form or as code only in a wrapper with a mode", () => {
  assert.equal(isModeOpen('\uFEFF{"top_n": 5}', 1), true);
  assert.equal(isModeOpen('{"name": "a", "strategy": {"top_n": 5}}', 1), true);
  assert.equal(isModeOpen('{"name": "a", "mode": "code", "strategy": {"top_n": 5}}', 1), false);
  assert.equal(isModeOpen('[{"top_n": 5}, {"mode": "form", "strategy": {}}]', 1), true);
  assert.equal(isModeOpen('[{"top_n": 5}, {"mode": "form", "strategy": {}}]', 2), false);
  assert.equal(isModeOpen('[{"top_n": 5}]', 2), false);
  assert.equal(isModeOpen("{", 1), false);
});
