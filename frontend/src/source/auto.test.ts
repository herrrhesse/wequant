import assert from "node:assert/strict";
import { test } from "node:test";
import type { AutoUpdateRests } from "../api/types.gen";
import { isToldEverywhere, restsText } from "./auto.ts";

const now = new Date(2026, 11, 31, 18, 0);
const at = (day: number, hour: number) => new Date(2026, 11, day, hour, 0).toISOString();
const said = (rests: Pick<AutoUpdateRests, "why"> & Partial<AutoUpdateRests>) => restsText({ kind: null, number: null, next_at: null, ...rests }, now);

test("stopped by BaoStock: what happened, and that a check which gets through brings it back", () => {
  assert.equal(
    said({ why: "source", kind: "taken_over" }),
    "别的程序也在用 BaoStock，WeQuant 的登录被它挤掉了。把那个程序停掉，再点“检查连接”。BaoStock 一次只让一个程序用，同一个网络里别的电脑、别的程序也算在一起。检查全部通过，自动更新就恢复。",
  );
  assert.match(said({ why: "source", kind: "blocked", number: "10001011" }), /拉黑了（10001011）。WeQuant 已经停下，不会自己再去连。等 BaoStock 自动放开以后再点“检查连接”/);
  for (const kind of ["blocked", "login_refused", "outdated", "taken_over"] as const) assert.doesNotMatch(said({ why: "source", kind }), /继续|\{/);
});

test("what passes by itself says when", () => {
  assert.equal(said({ why: "source", kind: "day_limit", next_at: at(32, 0) }), "今天问 BaoStock 的次数快到上限了，再多会被拉黑，所以先停在这里。明天 00:00 以后会自动再更新。");
  assert.equal(said({ why: "not_published", next_at: at(31, 19) }), "最新一天的行情，BaoStock 还没有公布，19:00 以后会自动再试。");
  assert.match(said({ why: "often", next_at: at(32, 0) }), /^今天已经自动开始过 3 次，明天 00:00 以后再自动更新。/);
});

test("on every page only what would leave the data old with nobody told", () => {
  const told = (["source", "unfinished", "often", "rolled_back", "damaged", "busy", "not_published", "cancelled"] as const).filter((why) => isToldEverywhere({ why }));
  assert.deepEqual(told, ["source", "unfinished", "often", "rolled_back", "damaged"]);
});
