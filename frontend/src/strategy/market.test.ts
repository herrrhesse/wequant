import assert from "node:assert/strict";
import { test } from "node:test";
import type { MarketReading, StrategySpec } from "../api/types.gen.ts";
import { aboveMa, bands, conditionWords, maDays, runWords, setMarket, startMarket, stateWords } from "./market.ts";

const day = (over: Partial<MarketReading>): MarketReading => ({ index: "000300.SH", name: "沪深300", text: "C > MA(C, 60)", period: "day", otherwise: "no_buys", holds: false, reason: null, action: "no_buys", ...over });

test("the sentence of the form is read back from its formula; another formula is not taken for it", () => {
  assert.equal(maDays(aboveMa(60)), 60);
  assert.equal(maDays({ text: " close>ma(CLOSE,120) " }), 120);
  assert.equal(maDays({ text: "C > MA(C, 60)", period: "week" }), null);
  assert.equal(maDays({ text: "C > MA(C, 60) AND V > 0" }), null);
  assert.equal(maDays(["GT", "close", 3000]), null);
});

test("what a day's condition says: nothing when met, else why and what the strategy does for it", () => {
  assert.equal(stateWords(null), "");
  assert.equal(stateWords(day({ holds: true, action: null })), "");
  assert.equal(stateWords(day({})), "大盘条件不满足：沪深300没有收在 60 日均线之上，下一个交易日不买新的，手里的照常。");
  assert.equal(stateWords(day({ otherwise: "sell_all", action: "sell_all", text: "C > REF(C, 20)" })), "大盘条件不满足：沪深300不满足 C > REF(C, 20)，下一个交易日全部卖出。");
  assert.equal(stateWords(day({ action: null })), "大盘条件不满足：沪深300没有收在 60 日均线之上。这天不是调仓日，到下一个调仓日收盘再看。");
  assert.equal(stateWords(day({ holds: null, reason: "too_few_bars", action: "no_buys" })), "大盘条件算不出来：沪深300的日线还不够长。所以不买新的，也不因此卖出。");
});

test("a run's: the days looked at by what it does, and those it could not be computed on", () => {
  const run = { ...day({}), days: 36, not_met: 12, periods: [], unknown: { days: 3, start: "2024-01-02", end: "2024-03-20" } };
  assert.equal(runWords(run), "大盘条件：沪深300收盘在 60 日均线之上，不满足时不买新的。看了 36 个调仓日，12 个不满足，3 个算不出来（2024-01-02 至 2024-03-20），那时也没有买。");
  assert.match(runWords({ ...run, otherwise: "sell_all", not_met: 0, unknown: null }), /不满足时全部卖出。看了 36 个交易日，都满足。$/);
  assert.equal(conditionWords(day({ period: "week" })), "沪深300收盘在 60 周均线之上");
});

test("a span is shaded to the day after it, one before or after the run's days not at all", () => {
  const dates = ["2024-01-02", "2024-01-03", "2024-01-04", "2024-01-05"];
  assert.deepEqual(bands(dates, [{ start: "2024-01-03", end: "2024-01-03" }, { start: "2024-01-05", end: "2024-01-08" }, { start: "2023-01-03", end: "2023-02-01" }]), [[1, 2], [3, 3]]);
});

test("switched off, the strategy is as one that never had it", () => {
  const spec: StrategySpec = { top_n: 10 };
  setMarket(spec, startMarket("000300.SH"));
  assert.ok("market" in spec);
  setMarket(spec, null);
  assert.deepEqual(spec, { top_n: 10 });
});
