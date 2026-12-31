import assert from "node:assert/strict";
import { test } from "node:test";
import { lacks } from "./repair.ts";

const of = (count: number) => ({ stocks: [{ code: "600000.SH", name: "浦发银行", first: "2026-12-01", last: "2026-12-02" }], count });
const cost = { requests: 2, seconds: 8, calendar_days: 1 };

test("days that may still come and days BaoStock does not have are said apart", () => {
  assert.deepEqual(lacks({ ...cost, days: 0 }), { missing: "从头到尾没有缺的行情。", absent: "" });
  assert.deepEqual(lacks({ ...cost, days: 1234, missing: of(12) }), { missing: "有 12 只股票一共缺 1,234 天的行情：浦发银行（600000.SH） 等。", absent: "" });
  const { missing, absent } = lacks({ ...cost, days: 0, absent: of(1) });
  assert.equal(missing, "BaoStock 有的行情都在。");
  assert.match(absent, /^有 1 只股票缺了几天，那几天 BaoStock 自己也没有：/);
});
