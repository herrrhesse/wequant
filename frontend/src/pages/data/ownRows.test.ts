// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { ownNote } from "./ownRows.ts";

const row = (kind: string, detail: object | null) => ({ table: "bars", code: "600001.SH", date: "2024-01-02", kind, action: "", detail: detail && JSON.stringify(detail), source: "own" });

test("a row of the user's file is named by file and line, with what is wrong in it", () => {
  assert.equal(ownNote(row("own_row_dropped", { file: "日线.csv", line: 11, text: "open=停牌" })), "日线.csv 第 11 行 open=停牌");
  assert.equal(ownNote(row("own_price_order", { file: "日线.csv", line: 13 })), "日线.csv 第 13 行");
});

test("why a stock does not go on; nothing for a reason not known, for no detail and for another kind", () => {
  assert.equal(ownNote(row("own_not_joined", { reason: "no_factor" })), "没有复权因子");
  assert.equal(ownNote(row("own_not_joined", { reason: "new" })), "");
  assert.equal(ownNote(row("own_row_dropped", null)), "");
  assert.equal(ownNote(row("limit_breach", { file: "日线.csv", line: 11 })), "");
});
