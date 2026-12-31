import assert from "node:assert/strict";
import { test } from "node:test";
import type { SourceCheck } from "../api/types.gen";
import { checkLines, checkSays } from "./check.ts";

type Step = SourceCheck["steps"][number];
const NOW = new Date(2026, 11, 30, 10, 30);
const passed = (step: Step["step"], seconds = 0.2): Step => ({ step, ok: true, seconds, kind: null, number: null, hint: null });
const failed = (step: Step["step"], kind: Step["kind"], number: string | null = null): Step => ({ step, ok: false, seconds: 1, kind, number, hint: "〔后端〕" });
const of = (...steps: Step[]): SourceCheck => ({ steps, busy: null });

test("all four steps passed: BaoStock can be used, and a slow answer is said to be one", () => {
  const good = of(passed("name"), passed("port"), passed("login"), passed("request", 0.34));
  assert.deepEqual(checkLines(good).map((line) => line.said), ["通过", "通过", "通过", "0.3 秒答完"]);
  assert.deepEqual(checkSays(good, NOW), { ok: true, happened: "BaoStock 现在能用，可以下载。", todo: "" });
  assert.match(checkSays(of(passed("name"), passed("port"), passed("login"), passed("request", 12)), NOW).happened, /很慢/);
});

test("the steps after the one that failed were not looked at, and the way on is to look again", () => {
  const cut = of(passed("name"), failed("port", "no_connection"));
  assert.deepEqual(checkLines(cut).map((line) => line.state), ["ok", "failed", "skipped", "skipped"]);
  const { ok, happened, todo } = checkSays(cut, NOW);
  assert.equal(ok, false);
  assert.equal(happened, "找得到 BaoStock 的服务器，但是连不上。");
  assert.match(todo, /再点“检查连接”/);
});

test("no kind of trouble promises to go on with a download", () => {
  for (const kind of ["no_network", "no_connection", "no_answer", "garbled", "server_error", "blocked", "login_full", "login_refused", "outdated", "taken_over", "many_logins", "day_limit", "bad_request"] as const) {
    const { happened, todo } = checkSays(of(failed("login", kind, "10001011")), NOW);
    assert.ok(happened && todo, kind);
    assert.doesNotMatch(happened + todo, /继续|接着下|已经停下|\{/, kind);
  }
});
