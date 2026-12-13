// Run with `npm test`. Synthetic paths only.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { FolderCheck } from "../../api/folderCheck.ts";
import { folderView, switchFirst } from "./folder.ts";

const GB = 1024 ** 3;
const check = (kind: FolderCheck["kind"], more: Partial<FolderCheck> = {}): FolderCheck => ({
  path: "/home/u/WeQuant", kind, why: null, free_bytes: 50 * GB, data_bytes: null, has_dirs: false, ...more,
});
const view = (c: FolderCheck | null, more: Partial<Parameters<typeof folderView>[0]> = {}) =>
  folderView({ check: c, source: "baostock", current: false, hasData: false, need: null, ...more });

test("a missing folder, the default included, is made on the next step: no block, and the step switches to it first", () => {
  const v = view(check("missing"), { current: true });
  assert.equal(v.blocked, "");
  assert.match(v.facts, /还不存在，下一步时会新建/);
  assert.match(v.facts, /50\.00 GB 可用/);
  assert.equal(switchFirst(check("missing"), true), true);
  assert.equal(switchFirst(check("empty"), true), false);
  assert.equal(switchFirst(check("empty"), false), true);
});

test("building or importing needs a new or empty folder: the backend's reason for any other, a sentence of ours without one", () => {
  const why = "这是 Python 版 WeQuant 的数据文件夹，桌面版读不了。（后端）";
  assert.equal(view(check("python_data", { why })).blocked, why);
  assert.match(view(check("python_data")).blocked, /Python 版/);
  assert.match(view(check("incomplete")).blocked, /不完整或格式对不上/);
  assert.match(view(check("other")).blocked, /已经有别的文件/);
  assert.match(view(check("app_data", { data_bytes: 2 * GB })).blocked, /已经有数据/);
  assert.match(view(check("app_data", { data_bytes: 2 * GB })).facts, /已经有一份 WeQuant 数据（2\.00 GB）/);
  assert.match(view(check("empty"), { current: true, hasData: true }).blocked, /已经有数据/);
  assert.equal(view(check("empty")).blocked, "");
  assert.equal(view(check("empty"), { source: "import" }).blocked, "");
});

test("using data that is there needs the desktop app's data", () => {
  const existing = { source: "existing" as const };
  assert.equal(view(check("app_data"), existing).blocked, "");
  assert.match(view(check("python_data"), existing).blocked, /Python 版/);
  assert.match(view(check("incomplete", { why: "格式旧了，需要重新建库。" }), existing).blocked, /格式旧了/);
  for (const kind of ["missing", "empty", "other"] as const) assert.match(view(check(kind), existing).blocked, /没有 WeQuant 数据/);
});

test("a disk smaller than the build's estimate warns without blocking; nothing when either is unknown", () => {
  const small = check("empty", { free_bytes: 1 * GB });
  assert.match(view(small, { need: 3 * GB }).warning, /只剩 1\.00 GB，这次预计要占约 3\.00 GB/);
  assert.equal(view(small, { need: 3 * GB }).blocked, "");
  assert.equal(view(small, { need: null }).warning, "");
  assert.equal(view(check("empty", { free_bytes: null }), { need: 3 * GB }).warning, "");
  assert.equal(view(check("empty"), { need: 3 * GB }).warning, "");
  assert.equal(view(small, { need: 3 * GB, source: "import" }).warning, "");
  assert.equal(view(check("other", { free_bytes: 1 * GB }), { need: 3 * GB }).warning, "");
});

test("no check yet says nothing; unknown free space leaves that sentence out", () => {
  assert.deepEqual(view(null), { facts: "", blocked: "", warning: "" });
  assert.doesNotMatch(view(check("empty", { free_bytes: null })).facts, /可用/);
});
