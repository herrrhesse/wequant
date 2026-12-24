import assert from "node:assert/strict";
import test from "node:test";
import type { FolderCheck } from "../../api/types.gen.ts";
import { type Facts, innerOf, leftBehind, placeOf } from "./place.ts";

const GB = 1024 ** 3;
const check = (kind: FolderCheck["kind"], more: Partial<FolderCheck> = {}): FolderCheck => ({ path: "E:\\股票", kind, why: null, free_bytes: 120 * GB, data_bytes: null, has_dirs: false, ...more });
const place = (chosen: FolderCheck, more: Partial<Facts> = {}) => placeOf({ chosen, inner: null, current: "D:\\WeQuant", here: check("app_data"), last: "2026-12-23", broken: false, need: 3 * GB, ...more });
const copied = (of_current: boolean, whole: boolean, more: Partial<FolderCheck> = {}) =>
  check("unused_copy", { copy: { from: of_current ? "D:\\WeQuant" : "F:\\旧数据", of_current, whole }, data_bytes: 2 * GB, last_day: whole ? "2026-11-30" : undefined, ...more });
const INNER = "E:\\股票\\wequant-data";

test("a new or empty folder takes a copy, the default, or the data themselves", () => {
  for (const kind of ["missing", "empty"] as const)
    assert.deepEqual(place(check(kind)), { to: "E:\\股票", note: "要放过去约 3.00 GB，所在磁盘还有 120.00 GB 可用。", modes: ["copy", "move"], goesOn: false, short: {} });
  assert.equal(place(check("empty", { free_bytes: null })).note, "要放过去约 3.00 GB。");
  assert.equal(place(check("empty"), { need: null }).note, "要放过去多少，现在算不出来，所在磁盘还有 120.00 GB 可用。");
});

test("a disk that seems too small is said, not refused: a move on one disk needs no room", () => {
  const { short, modes } = place(check("empty", { free_bytes: GB }));
  assert.deepEqual(modes, ["copy", "move"]);
  assert.match(short.copy!, /只剩 1\.00 GB，可能放不下/);
  assert.match(short.move!, /在同一块盘上移动不用另外的空间/);
  assert.deepEqual(place(check("empty", { free_bytes: GB }), { need: null }).short, {});
  // What is there already of a copy begun before needs no room again.
  assert.deepEqual(place(copied(true, false, { free_bytes: 1.5 * GB })).short, {});
  assert.ok(place(copied(true, false, { free_bytes: 0.5 * GB })).short.copy);
});

test("a folder with other things in it, files alone too: the data go into a new one in it, whose whole path is said", () => {
  const chosen = check("other");
  assert.equal(innerOf(chosen), INNER);
  assert.equal(innerOf(check("empty")), null);
  const inner = (kind: FolderCheck["kind"], more: Partial<FolderCheck> = {}) => place(chosen, { inner: check(kind, { path: INNER, ...more }) });
  for (const kind of ["missing", "empty"] as const) {
    assert.equal(inner(kind).to, INNER);
    assert.deepEqual(inner(kind).modes, ["copy", "move"]);
    assert.match(inner(kind).note, /有别的东西，数据会放进里面新建的 wequant-data 文件夹/);
  }
  // What is in that one already decides: data are used, a copy goes on, anything else is in the way.
  assert.deepEqual([inner("app_data").to, inner("app_data").modes], [INNER, ["use"]]);
  const begun = inner("unused_copy", { copy: { from: "D:\\WeQuant", of_current: true, whole: false } });
  assert.deepEqual([begun.to, begun.goesOn], [INNER, true]);
  for (const kind of ["other", "python_data", "incomplete"] as const) {
    assert.deepEqual(inner(kind).modes, []);
    assert.match(inner(kind).note, /和里面的 wequant-data 都有别的东西/);
  }
  assert.match(place(chosen, { inner: check("app_data", { path: INNER }), current: INNER }).note, /现在的数据就在这里面的 wequant-data/);
  assert.deepEqual(place(chosen).modes, []); // not known yet
});

test("data in use elsewhere can only be used as they are; how far they go is said beside the ones in use", () => {
  const there = place(check("app_data", { data_bytes: GB, last_day: "2026-11-30" }));
  assert.deepEqual(there.modes, ["use"]);
  assert.equal(there.note, "这里已经有一份 WeQuant 数据（1.00 GB，到 2026-11-30；现在用的到 2026-12-23）。可以直接改用它，不能把现在的数据放进来。");
  assert.match(place(check("app_data", { last_day: "2026-11-30" }), { last: null }).note, /数据（到 2026-11-30）。/);
  assert.match(place(check("app_data")).note, /数据。可以/);
});

test("a copy never used: of the data in use it goes on, whole or not; another one is used if whole, else the user's to delete", () => {
  for (const whole of [false, true]) {
    const mine = place(copied(true, whole));
    assert.deepEqual([mine.to, mine.modes, mine.goesOn], ["E:\\股票", ["copy", "move"], true]);
    assert.match(mine.note, /^上次往这里复制没有做完。可以接着做/);
  }
  const other = place(copied(false, true));
  assert.deepEqual(other.modes, ["use"]);
  assert.match(other.note, /从 F:\\旧数据 复制来的完整数据（2\.00 GB，到 2026-11-30；现在用的到 2026-12-23）。可以直接改用它/);
  const cut = place(copied(false, false));
  assert.deepEqual(cut.modes, []);
  assert.match(cut.note, /从 F:\\旧数据 复制来、没有做完的数据，不能用，也不能接着做。.*自己删掉/);
});

test("data that do not open are taken along as they are; their own copy, where it is whole, is used instead", () => {
  const broken = { broken: true, last: null, here: check("incomplete") };
  for (const chosen of [check("empty"), copied(true, false)]) {
    assert.deepEqual(place(chosen, broken).modes, ["copy", "move"]);
    assert.match(place(chosen, broken).note, /可用。现在的数据打不开，会原样放过去，到了新位置也还是打不开。$/);
  }
  const mine = place(copied(true, true), broken);
  assert.deepEqual(mine.modes, ["use"]);
  assert.equal(mine.note, "这里有一份从 D:\\WeQuant 复制来的完整数据（2.00 GB，到 2026-11-30）。现在的数据打不开，可以直接改用它。");
  assert.deepEqual(place(check("app_data"), broken).modes, ["use"]);
});

test("what the backend finds in the folder in use decides whether it can be put elsewhere: only where there are no data it cannot", () => {
  const whole = { from: "F:\\旧数据", of_current: false, whole: true };
  const goes = (here: FolderCheck | null) => place(check("empty"), { here, broken: true });
  for (const here of [check("app_data"), check("incomplete"), check("unfinished_build"), check("unused_copy", { copy: whole }), null]) assert.deepEqual(goes(here).modes, ["copy", "move"], here?.kind);
  for (const here of [check("missing"), check("empty"), check("other"), check("python_data"), check("unused_copy", { copy: { ...whole, whole: false } })]) {
    assert.deepEqual(goes(here).modes, [], here.kind);
    assert.match(goes(here).note, /^现在的位置上没有数据，不能复制或移动。要改用别处的数据/);
  }
  // Data elsewhere can be used all the same.
  assert.deepEqual(place(check("app_data"), { here: check("missing"), broken: true }).modes, ["use"]);
});

test("the folder in use, or one in it, takes nothing; one that only begins with the same letters does", () => {
  assert.match(place(check("app_data", { path: "D:\\WeQuant" })).note, /这就是现在的数据文件夹/);
  for (const path of ["D:\\WeQuant\\新的", "d:\\wequant\\新的"]) assert.match(place(check("empty", { path })).note, /不能在现在的数据文件夹里面/);
  assert.deepEqual(place(check("empty", { path: "D:\\WeQuant 2" })).modes, ["copy", "move"]);
  assert.match(place(check("empty", { path: "/d/data/x" }), { current: "/d/data" }).note, /里面/);
  assert.deepEqual(place(check("empty", { path: "/d/Data/x" }), { current: "/d/data" }).modes, ["copy", "move"]);
});

test("data that cannot be used: why, as the backend says it", () => {
  assert.equal(place(check("incomplete", { why: "缺了 manifest.json。〔后端〕" })).note, "缺了 manifest.json。〔后端〕");
  assert.match(place(check("python_data")).note, /Python 版/);
  assert.deepEqual(place(check("incomplete")).modes, []);
});

test("files left in the old folder: first those to be looked at, a reason yet to come among them, then those that can be deleted", () => {
  const [look, same, half] = leftBehind([{ path: "e", why: "half_written" }, { path: "a", why: "same" }, { path: "b", why: "changed" }, { path: "c", why: "not_copied" }, { path: "d", why: "later" as "same" }]);
  assert.deepEqual([look!.look, look!.paths], [true, ["b", "c", "d"]]);
  assert.match(look!.text, /请先看一下再删/);
  assert.deepEqual([same!.look, same!.paths], [false, ["a"]]);
  assert.match(same!.text, /新位置里都有一样的，可以放心删掉/);
  assert.deepEqual([half!.look, half!.paths], [false, ["e"]]);
  assert.match(half!.text, /没有存完的临时文件，可以放心删掉/);
  assert.equal(leftBehind([{ path: "a", why: "same" }]).length, 1);
  assert.deepEqual(leftBehind([]), []);
});
