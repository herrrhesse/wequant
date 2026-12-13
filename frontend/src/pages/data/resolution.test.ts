// Run with `npm test`. Synthetic values only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { fieldNames, suggestion } from "./resolution.ts";

const vocab = [
  { form: "close", description: "收盘价，不复权：和固定价位比较（例如低于 5 元）用它" },
  { form: "amount", description: "成交额，单位元；个别日子可能没有" },
  { form: "preclose", description: "交易所公布的前收盘价，不复权" },
  { form: ["DIV", "volume", 100], description: "成交量，单位手（100 股），和通达信一致" },
  { form: "volume", description: "成交量，单位股" },
];

test("a column's name is the start of formula_vocab's description; a field written as a formula names nothing", () => {
  const names = fieldNames(vocab as never);
  assert.equal(names.get("close"), "收盘价");
  assert.equal(names.get("amount"), "成交额");
  assert.equal(names.get("preclose"), "交易所公布的前收盘价");
  assert.equal(names.get("volume"), "成交量");
  assert.equal(names.size, 4);
});

test("the suggestion says what each documented take does, with the columns by name; codes not named stay as they are", () => {
  const names = fieldNames(vocab as never);
  assert.equal(suggestion("seed", ["close", "amount"], names), "保留本地原有的数据（收盘价、成交额）");
  assert.equal(suggestion("null", ["amount"], names), "成交额记为空，K 线保留（成交额）");
  assert.equal(suggestion("no_bar", [], names), "这一天不生成 K 线");
  assert.equal(suggestion("undetermined", ["preclose"], names), "还不能判断，需要更多证据（交易所公布的前收盘价）");
  assert.equal(suggestion("mystery", ["close", "turnover"], names), "采用 mystery（收盘价、turnover）");
  assert.equal(suggestion("baostock", ["close"], new Map()), "采用 BaoStock 的数据（close）");
});
