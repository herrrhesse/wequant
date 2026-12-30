import assert from "node:assert/strict";
import { test } from "node:test";
import { csv, csvName, hundred } from "./csv.ts";

test("every value is written whole, what is missing is empty, and text stays text", () => {
  const table = { head: ["代码", "名称", "综合分", "触顶"], rows: [["600036.SH", "招商,银行", hundred(0.9831460674157303), true], ["000001.SZ", '平安"银行"', null, false], ["=1+1", "-ST", 0.1 + 0.2, undefined]] };
  assert.equal(csv(table), '代码,名称,综合分,触顶\r\n600036.SH,"招商,银行",98.314606741573,是\r\n000001.SZ,"平安""银行""",,\r\n\'=1+1,\'-ST,0.30000000000000004,\r\n');
});

test("a hundred times a value has no tail of its own", () => {
  assert.equal(hundred(0.07), 7);
  assert.equal(hundred(-0.035), -3.5);
  assert.equal(hundred(null), null);
  assert.equal(hundred(Number.NaN), null);
});

test("the file is named after the strategy, without what Windows refuses", () => {
  assert.equal(csvName("动量/反转", "选股", "2026-01-05"), "动量反转-选股-2026-01-05.csv");
  assert.equal(csvName(null, "订单"), "订单.csv");
  assert.equal(csvName(""), "表格.csv");
});
