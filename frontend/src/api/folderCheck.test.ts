// Run with `npm test`. Synthetic paths only.
import assert from "node:assert/strict";
import { test } from "node:test";
import { buildSpace, fromListings } from "./folderCheck.ts";
import { ApiError } from "./http.ts";
import type { BuildEstimate, Listing } from "./types.gen";

const listing = (path: string, parent: string | null, dirs: Listing["dirs"] = [], free = 5_000): Listing => ({ path, parent, free_bytes: free, dirs });
const dir = (path: string, home = false, size: number | null = null) => ({ name: path.split("/").pop()!, path, is_wequant_home: home, size_bytes: size });
const failed = (status: number, code: string) =>
  new ApiError(status, { exit: status === 404 ? 3 : 2, name: "X", message: code, detail: [{ code, message: code }], complete: true }, "fs_list");

test("wequant serve's listings read as the folder check: data, empty, other folders, not there", () => {
  const parent = listing("/d", "/", [dir("/d/data", true, 1234), dir("/d/new"), dir("/d/full")]);
  assert.deepEqual(fromListings("/d/data", listing("/d/data", "/d", [dir("/d/data/versions")]), parent, null), {
    path: "/d/data", kind: "app_data", why: null, free_bytes: 5_000, data_bytes: 1234, has_dirs: true,
  });
  assert.equal(fromListings("/d/new", listing("/d/new", "/d"), parent, null)?.kind, "empty");
  const full = fromListings("/d/full", listing("/d/full", "/d", [dir("/d/full/x")]), parent, null);
  assert.equal(full?.kind, "other");
  assert.equal(full?.data_bytes, null);
  assert.deepEqual(fromListings("/d/gone", undefined, undefined, failed(404, "no_directory")), {
    path: "/d/gone", kind: "missing", why: null, free_bytes: null, data_bytes: null, has_dirs: false,
  });
});

test("a refused listing is no check (the caller shows the error); a root has no parent to wait for", () => {
  assert.equal(fromListings("/x", undefined, undefined, failed(422, "no_access")), null);
  assert.equal(fromListings("/x", undefined, undefined, null), null);
  assert.equal(fromListings("/", listing("/", null), undefined, null)?.kind, "empty");
});

test("the build's space is the App-only bytes and history_bytes, null when the backend gives none", () => {
  const est = { stocks: 1, days: 2, seconds: 3, already: 0 } as unknown as BuildEstimate;
  assert.equal(buildSpace(est), null);
  assert.equal(buildSpace(undefined), null);
  assert.equal(buildSpace({ ...est, bytes: null, history_bytes: 5 }), null);
  assert.deepEqual(buildSpace({ ...est, bytes: 9 }), { build: 9, history: null });
  assert.deepEqual(buildSpace({ ...est, bytes: 9, history_bytes: 90 }), { build: 9, history: 90 });
});
