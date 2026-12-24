// What the desktop app does without for now (src/api/later.ts), against what the Rust version has (`wq ops`).
import { LATER } from "../src/api/later";
import { expect, PORTED, PORTED_KNOWN, test } from "./fixtures";

test.skip(!PORTED_KNOWN, "no wq for the operations the Rust version computes (wq ops; cargo build -p wq-cli)");

test("the operations put off in the app are not there yet: once one is, its name goes from src/api/later.ts, and the pages show it", () => {
  expect(LATER.filter((op) => PORTED.has(op))).toEqual([]);
});
