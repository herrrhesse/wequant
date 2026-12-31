// Run with `npm test`: what the pages say of a download that waits for BaoStock or was stopped by it.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { SourceState } from "../api/types.gen";
import { clock, daysText, heardAt, keptText, missingText, stops, waits } from "./trouble.ts";

/** Local times, as the page shows them. */
const at = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute);
const NOW = at(30, 10, 30);
const trouble = (kind: string, more: Partial<SourceState> = {}): SourceState => ({ kind: kind as SourceState["kind"], number: null, next_at: null, until: null, tries: 1, ...more });

const KINDS = ["no_network", "no_connection", "no_answer", "garbled", "server_error", "blocked", "login_full", "login_refused", "outdated", "taken_over", "day_limit", "too_many_missing", "bad_request"];

test("a time today, tomorrow and later", () => {
  assert.equal(clock(at(30, 10, 35).toISOString(), NOW), "10:35");
  assert.equal(clock(at(31, 0, 5).toISOString(), NOW), "明天 00:05");
  assert.equal(clock(new Date(2027, 0, 2, 9, 30).toISOString(), NOW), "01-02 09:30");
});

test("a job that waits: why, when it asks again and until when; WeQuant's own pause has no end to name", () => {
  const waiting = trouble("server_error", { number: "10005001", next_at: at(30, 10, 35).toISOString(), until: at(30, 22, 20).toISOString(), tries: 3 });
  assert.deepEqual(waits(waiting, NOW), { why: "BaoStock 自己出了错（10005001）", when: "10:35 再试（已经试了 3 次），最晚试到 22:20", meanwhile: "不用管它，到时候会自己再试" });
  assert.equal(waits(waiting, at(30, 10, 36))!.when, "正在再试一次…");
  assert.equal(waits(trouble("many_logins", { next_at: at(30, 10, 40).toISOString(), until: at(30, 22).toISOString(), tries: 4 }), NOW)!.when, "10:40 接着连");
  assert.equal(waits(trouble("of_a_newer_version"), NOW), null);
});

test("a pause of some seconds names no time; the first one is not said before its try is late", () => {
  const source = trouble("no_answer", { next_at: at(30, 10, 31).toISOString() });
  assert.equal(heardAt({ stage: "start", source }), at(30, 10, 31).getTime() + 3000);
  assert.equal(heardAt({ stage: "start", source: { ...source, tries: 2 } }), null);
  assert.equal(heardAt({ stage: "source_wait", source }), null);
  assert.deepEqual(waits({ ...source, tries: 2 }, NOW, true), { why: "BaoStock 没有回答", when: "马上再试（已经试了 2 次）", meanwhile: "" });
});

test("each kind has words of its own once it has stopped, with BaoStock's number only where there is one", () => {
  const said = KINDS.map((kind) => stops(trouble(kind), null, NOW)!);
  for (const [i, { happened, todo }] of said.entries()) assert.doesNotMatch(happened + todo, /[{}]|undefined|null|（）/, KINDS[i]);
  assert.equal(new Set(said.map((s) => s.happened)).size, KINDS.length);
  assert.equal(new Set(said.map((s) => s.todo)).size, KINDS.length);
  assert.match(stops(trouble("blocked", { number: "10001011" }), null, NOW)!.happened, /^BaoStock 把你的网络地址拉黑了（10001011）。/);
  assert.equal(stops(trouble("of_a_newer_version"), null, NOW), null);
});

test("the day's limit says when to go on; too many stocks missing says how many of how many", () => {
  assert.match(stops(trouble("day_limit", { next_at: at(31, 0).toISOString() }), null, NOW)!.todo, /^明天 00:00 以后再点“继续”/);
  const missing = { stocks: [], count: 37 };
  const kept = { stocks: 763, of: 800, first_day: null, last_day: null };
  assert.equal(stops(trouble("too_many_missing", { missing }), kept, NOW)!.happened, "800 只股票里有 37 只没有取到行情，缺得太多，没有做成数据。");
});

test("what is there all the same", () => {
  const none = { stocks: null, of: null, first_day: null, last_day: null };
  assert.equal(keptText("data_build", { ...none, stocks: 1234, of: 5418 }), "已经下载好 1,234 只股票（一共 5,418 只），接着下载时不用重下。");
  assert.equal(keptText("data_build", { ...none, stocks: 300, of: 300 }), "300 只股票的行情都已经下载好，接着下载时不用重下。");
  assert.equal(keptText("data_build", { ...none, stocks: 0, of: 5418 }), "还没有下载好的股票。");
  assert.equal(keptText("data_update", { ...none, first_day: "2021-01-04", last_day: "2026-12-29" }), "数据从 2021-01-04 到 2026-12-29 都在，照常能用。");
  assert.equal(keptText("data_backfill", { stocks: 30, of: 800, first_day: "2021-01-04", last_day: "2026-12-29" }), "数据从 2021-01-04 到 2026-12-29 都在，照常能用；已经下载好 30 只股票（一共 800 只），接着下载时不用重下。");
  assert.equal(keptText("data_backfill", null), "已经下载的都在，接着下载时不用重下。");
});

test("the stocks left out are named, the first five of many", () => {
  const stock = (n: number) => ({ code: `60000${n}.SH`, name: n === 1 ? "甲" : null, first: "2026-12-01", last: "2026-12-29" });
  assert.equal(missingText({ stocks: [stock(1), stock(2)], count: 2 }), "有 2 只股票的行情没有取全：甲（600001.SH）、600002.SH。以后每次更新都会自动再取。");
  assert.match(missingText({ stocks: [1, 2, 3, 4, 5, 6].map(stock), count: 6 }), /600005\.SH 等。以后/);
  assert.equal(missingText(null), "");
  assert.equal(missingText({ stocks: [], count: 0 }), "");
});

test("an estimate of more than a day says so", () => {
  assert.equal(daysText(1), "");
  assert.equal(daysText(null), "");
  assert.match(daysText(3), /大约要分 3 天/);
});
