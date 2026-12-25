// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { errorKinds, errorsFirst } from "./issues.ts";

const label = (code: string, level: string | null) => ({ code, level, label: code, help: "", table: "bars", state: false, anomaly: null });
const LABELS = [label("bad", "error"), label("worse", "error"), label("odd", "suspicious"), label("noted", "notice"), label("plain", null)];
const count = (kind: string, rows: number, action = "flagged") => ({ table: "bars", kind, action, rows });
const row = (kind: string, code: string, date = "2024-03-01", table = "bars") => ({ table, code, date, kind, action: "flagged", detail: null, source: "" });

test("errors are the kinds of that level and those the labels do not have; one kind's actions are added up", () => {
  const counts = [count("bad", 2), count("bad", 3, "corrected"), count("odd", 4), count("noted", 5), count("plain", 6), count("from_later", 7)];
  assert.deepEqual([...errorKinds(counts, LABELS)], [["bad", 5], ["from_later", 7]]);
});

test("without the labels no kind is called an error", () => {
  assert.equal(errorKinds([count("bad", 2)], undefined).size, 0);
});

test("errors come first, in the backend's order across the kinds, then the rest as it was", () => {
  const first = [row("odd", "000001.SZ"), row("bad", "000002.SZ"), row("noted", "000003.SZ")];
  const byKind = new Map([["bad", [row("bad", "000002.SZ"), row("bad", "600030.SH")]], ["worse", [row("worse", "000002.SZ", "2024-02-01"), row("worse", "300001.SZ")]]]);
  const all = errorsFirst(first, new Set(["bad", "worse"]), new Set(), byKind, 200);
  assert.deepEqual(all.map(({ row: r, error }) => [r.kind, r.code, error]), [
    ["worse", "000002.SZ", true],
    ["bad", "000002.SZ", true],
    ["worse", "300001.SZ", true],
    ["bad", "600030.SH", true],
    ["odd", "000001.SZ", false],
    ["noted", "000003.SZ", false],
  ]);
});

test("at most so many errors are listed; those of a kind that was not read are the ones among the first rows", () => {
  const first = [row("bad", "000002.SZ"), row("odd", "000003.SZ"), row("bad", "000004.SZ"), row("bad", "000005.SZ")];
  assert.deepEqual(errorsFirst(first, new Set(["bad"]), new Set(), new Map(), 2).map(({ row: r }) => r.code), ["000002.SZ", "000004.SZ", "000003.SZ"]);
});

test("the kinds to be seen next follow the errors, not marked as such, and are not listed twice", () => {
  const first = [row("odd", "000001.SZ"), row("list", "000300.SH"), row("bad", "600030.SH")];
  const all = errorsFirst(first, new Set(["bad"]), new Set(["list"]), new Map([["list", [row("list", "000300.SH"), row("list", "000905.SH")]]]), 200);
  assert.deepEqual(all.map(({ row: r, error }) => [r.code, error]), [["600030.SH", true], ["000300.SH", false], ["000905.SH", false], ["000001.SZ", false]]);
});

test("next come first the days on which an index holds no stock, however late their row", () => {
  const list = (code: string, date: string, kept?: boolean) => ({ ...row("members_unusable", code, date, "index_members"), detail: kept === undefined ? null : JSON.stringify({ check: "empty", kept, last: date }) });
  const first = [list("000300.SH", "2024-01-02", true), list("000300.SH", "2024-02-01"), list("000905.SH", "2024-03-01", false)];
  const dates = (limit: number) => errorsFirst(first, new Set(), new Set(["members_unusable"]), new Map(), limit).map(({ row: r }) => r.date);
  assert.deepEqual(dates(200), ["2024-03-01", "2024-01-02", "2024-02-01"]);
  assert.deepEqual(dates(1), ["2024-03-01"]);
});
