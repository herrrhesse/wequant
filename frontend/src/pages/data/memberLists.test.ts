// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { listKinds, listNote, noMembers } from "./memberLists.ts";

const row = (kind: string, detail: object | string | null, date = "2026-01-05") => ({ table: "index_members", code: "000300.SH", date, kind, action: "flagged", detail: typeof detail === "object" && detail ? JSON.stringify(detail) : (detail as string | null), source: "" });

test("a list with too few or too many stocks: how many it has, and how many the index has", () => {
  assert.equal(listNote(row("member_count_off", { check: "count", members: 296, nominal: 300 })), "实际 296 只，应有 300 只");
  assert.equal(listNote(row("member_count_off", { check: "count", members: 512, nominal: 500 })), "实际 512 只，应有 500 只");
});

test("days without a list to use: which, why, and what the index holds then", () => {
  const note = (detail: object) => listNote(row("members_unusable", detail));
  assert.equal(note({ check: "empty", kept: true, last: "2026-01-07" }), "2026-01-05 到 2026-01-07，名单是空的，沿用上一份名单");
  assert.equal(note({ check: "date", kept: false, last: "2026-01-07", updateDate: "x" }), "2026-01-05 到 2026-01-07，名单里的更新日期读不出来，这段时间没有成分股");
  assert.equal(note({ check: "empty", kept: true, last: "2026-01-05" }), "名单是空的，沿用上一份名单"); // that day only
});

test("what a row's detail does not have is not said, nor anything of another kind", () => {
  assert.equal(listNote(row("members_unusable", { check: "date", updateDate: "x" })), "名单里的更新日期读不出来");
  for (const detail of [null, "", "not JSON", "3", "null", {}, { check: "count", members: "296", nominal: 300 }]) {
    assert.equal(listNote(row("member_count_off", detail)), "");
    assert.equal(listNote(row("members_unusable", detail === null || typeof detail === "string" ? detail : {})), "");
  }
  assert.equal(listNote(row("limit_breach", { check: "count", members: 296, nominal: 300 })), "");
});

test("no stocks at all: only where the row says there was no list before", () => {
  const of = (detail: object | null, kind = "members_unusable") => noMembers(row(kind, detail));
  assert.deepEqual([of({ check: "empty", kept: false, last: "2026-01-07" }), of({ check: "empty", kept: true, last: "2026-01-07" }), of({ check: "date" }), of(null), of({ kept: false }, "limit_breach")], [true, false, false, false, false]);
});

test("how many rows are of the two kinds", () => {
  const count = (kind: string, rows: number, action = "flagged") => ({ table: "index_members", kind, action, rows });
  assert.deepEqual([...listKinds([count("member_count_off", 2), count("invalid_member_code", 4), count("members_unusable", 1), count("member_count_off", 1, "x")], new Map())], [["member_count_off", 3], ["members_unusable", 1]]);
  assert.deepEqual([...listKinds([count("member_count_off", 2), count("members_unusable", 1)], new Map([["member_count_off", 2]]))], [["members_unusable", 1]]);
  assert.equal(listKinds([], new Map()).size, 0);
});
