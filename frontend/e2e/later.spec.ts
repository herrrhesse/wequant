// What the desktop app does without for now (src/api/later.ts), against what the Rust version has (`wq ops`).
import { LATER } from "../src/api/later";
import { expect, PORTED, test } from "./fixtures";


test("the operations put off in the app are not there yet: once one is, its name goes from src/api/later.ts, and the pages show it", () => {
  // The backend has the import of one's own data; the setup page's steps for it come next, and take these two out.
  const waiting = ["data_own_check", "data_own_import"];
  expect(LATER.filter((op) => PORTED.has(op))).toEqual(waiting);
});
