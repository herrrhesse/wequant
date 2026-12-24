// Run with `npm test`. Synthetic paths only.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { FolderCheck } from "../../api/folderCheck.ts";
import { folderView, switchFirst } from "./folder.ts";

const GB = 1024 ** 3;
const check = (kind: FolderCheck["kind"], more: Partial<FolderCheck> = {}): FolderCheck => ({
  path: "/home/u/WeQuant", kind, why: null, free_bytes: 50 * GB, data_bytes: null, has_dirs: false, ...more,
});
/** The space of a build of so many GB, and of the earlier history after it. */
const build = (gb: number, history: number | null = null) => ({ build: gb * GB, history: history === null ? null : history * GB });
const view = (c: FolderCheck | null, more: Partial<Parameters<typeof folderView>[0]> = {}) =>
  folderView({ check: c, source: "baostock", current: false, hasData: false, unfinished: false, space: null, years: 3, imports: true, backfill: false, ...more });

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

test("where nothing can be imported, only building is said to need an empty folder", () => {
  for (const kind of ["other", "app_data"] as const) {
    assert.match(view(check(kind)).blocked, /新建或导入需要一个空的文件夹/);
    assert.match(view(check(kind), { imports: false }).blocked, /已经有.*[。；]新建需要一个空的文件夹/);
  }
});

test("using data that is there needs the desktop app's data", () => {
  const existing = { source: "existing" as const };
  assert.equal(view(check("app_data"), existing).blocked, "");
  assert.match(view(check("app_data", { data_bytes: 2 * GB, last_day: "2026-12-23" })).facts, /已经有一份 WeQuant 数据（2\.00 GB，到 2026-12-23）。/);
  assert.match(view(check("app_data")).facts, /已经有一份 WeQuant 数据。/);
  // Copied from elsewhere and never used: whole, it is data like any other.
  const copied = (whole: boolean) => check("unused_copy", { copy: { from: "/d/old", of_current: false, whole } });
  assert.equal(view(copied(true), existing).blocked, "");
  assert.match(view(copied(true)).blocked, /已经有数据/);
  for (const source of [existing, {}, { source: "import" as const }]) assert.match(view(copied(false), source).blocked, /复制到一半.*还不能用/);
  assert.match(view(check("python_data"), existing).blocked, /Python 版/);
  assert.match(view(check("incomplete", { why: "格式旧了，需要重新建库。" }), existing).blocked, /格式旧了/);
  for (const kind of ["missing", "empty", "other"] as const) assert.match(view(check(kind), existing).blocked, /没有 WeQuant 数据/);
});

test("a disk smaller than the build's estimate warns without blocking; nothing when either is unknown", () => {
  const small = check("empty", { free_bytes: 1 * GB });
  assert.match(view(small, { space: build(3) }).warning, /只剩 1\.00 GB，这次预计要占约 3\.00 GB/);
  assert.equal(view(small, { space: build(3) }).blocked, "");
  assert.equal(view(small, { space: null }).warning, "");
  assert.equal(view(check("empty", { free_bytes: null }), { space: build(3) }).warning, "");
  assert.equal(view(check("empty"), { space: build(3) }).warning, "");
  assert.equal(view(small, { space: build(3), source: "import" }).warning, "");
  assert.equal(view(check("other", { free_bytes: 1 * GB }), { space: build(3) }).warning, "");
});

test("with the earlier history filled in, its space counts too, and the advice is what would help", () => {
  const free = check("empty", { free_bytes: 2 * GB });
  const said = (more: Parameters<typeof view>[1]) => view(free, more).warning;
  const room = "空间可能不够。可以换一个空间更大的磁盘上的文件夹，或者";
  const both = { backfill: true };
  // Without the history, or with one of unknown size, the build alone is measured.
  assert.equal(said({ space: build(1, 9) }), "");
  assert.equal(said({ space: build(1), ...both }), "");
  assert.equal(said({ space: build(3, 9) }), `所在磁盘只剩 2.00 GB，这次预计要占约 3.00 GB，${room}少建几年。`);
  assert.equal(said({ space: build(3), ...both }), `所在磁盘只剩 2.00 GB，这次预计要占约 3.00 GB，${room}少建几年。`);
  assert.equal(said({ space: build(3, 9), years: 1 }), `所在磁盘只剩 2.00 GB，这次预计要占约 3.00 GB，${room}少选一些股票。`);
  // The build has room and the history has not: fewer years would not help, the backfill brings them.
  for (const years of [1, 3, 5] as const)
    assert.equal(said({ space: build(1, 9), years, ...both }), `所在磁盘只剩 2.00 GB，建库加上补齐更早的历史预计要占约 10.00 GB，${room}先不补更早的历史。`);
  assert.equal(said({ space: build(3, 9), ...both }), `所在磁盘只剩 2.00 GB，建库加上补齐更早的历史预计要占约 12.00 GB，${room}不补更早的历史，并且少建几年。`);
  assert.equal(said({ space: build(3, 9), years: 1, ...both }), `所在磁盘只剩 2.00 GB，建库加上补齐更早的历史预计要占约 12.00 GB，${room}不补更早的历史，并且少选一些股票。`);
  // Just enough is enough.
  assert.equal(said({ space: build(0.5, 1.5), ...both }), "");
  assert.equal(view(free, { space: build(1, 9), ...both }).blocked, "");
});

test("a first build that stopped carries on in the folder in use, among its own files, and says what is downloaded again", () => {
  const stopped = { current: true, unfinished: true };
  const why = "这个文件夹里有别的文件，没有 WeQuant 数据。（后端）";
  for (const v of [view(check("other"), stopped), view(check("other", { why }), stopped)]) {
    assert.equal(v.blocked, "");
    assert.match(v.resumes, /^上次建库没有做完，会接着下载。当天已经下载的不会重下；隔了交易日，或者改了年数，行情要重新下载。$/);
  }
  assert.equal(switchFirst(check("other"), true), false);
  // The disk may still be too small for the rest of it.
  assert.match(view(check("other", { free_bytes: 1 * GB }), { ...stopped, space: build(3) }).warning, /空间可能不够/);
});

test("other files stay refused: in another folder, without a build that stopped, for an import, and data that may be got back", () => {
  const stopped = { current: true, unfinished: true };
  const refused = (v: ReturnType<typeof view>, why: RegExp) => {
    assert.match(v.blocked, why);
    assert.equal(v.resumes, "");
  };
  refused(view(check("other"), { ...stopped, current: false }), /已经有别的文件/);
  refused(view(check("other"), { ...stopped, unfinished: false }), /已经有别的文件/);
  refused(view(check("other"), { ...stopped, source: "import" }), /已经有别的文件/);
  refused(view(check("other"), { ...stopped, source: "existing" }), /没有 WeQuant 数据/);
  refused(view(check("other"), { ...stopped, hasData: true }), /已经有数据/);
  refused(view(check("incomplete", { why: "manifest.json 不见了，请先从备份恢复。" }), stopped), /从备份恢复/);
  refused(view(check("python_data"), stopped), /Python 版/);
  refused(view(check("app_data"), stopped), /已经有数据/);
  // An empty or missing folder has nothing to carry on from.
  for (const kind of ["empty", "missing"] as const) assert.deepEqual([view(check(kind), stopped).blocked, view(check(kind), stopped).resumes], ["", ""]);
});

test("the desktop app's unfinished build goes on in any folder, in the words of its years; no import goes in, and there is nothing to use yet", () => {
  const scope = { all: true, indexes: [], stocks: [] };
  const cut = check("unfinished_build", { years: 3, scope });
  for (const current of [true, false]) {
    const v = view(cut, { current });
    assert.deepEqual([v.blocked, v.resumes], ["", "上次建库没有做完，会接着下载，已经下载的不会重下。"]);
    assert.match(v.facts, current ? /这是现在的数据文件夹/ : /下一步时改用这个文件夹/);
    assert.equal(switchFirst(cut, current), !current);
  }
  assert.match(view(cut, { years: 5 }).resumes, /建的是最近 3 年。改了年数，行情要重新下载/);
  for (const known of [{}, { years: 3 as const }, { scope }]) assert.match(view(check("unfinished_build", known)).resumes, /读不出来，请重新选/);
  assert.match(view(cut, { source: "import" }).blocked, /不能导入到这里/);
  assert.match(view(cut, { source: "existing" }).blocked, /还没有能用的数据/);
  for (const source of ["import", "existing"] as const) assert.equal(view(cut, { source }).resumes, "");
  // The disk may still be too small for the rest of it.
  assert.match(view({ ...cut, free_bytes: 1 * GB }, { space: build(3) }).warning, /空间可能不够/);
});

test("no check yet says nothing; unknown free space leaves that sentence out", () => {
  assert.deepEqual(view(null), { facts: "", blocked: "", warning: "", resumes: "" });
  assert.doesNotMatch(view(check("empty", { free_bytes: null })).facts, /可用/);
});
