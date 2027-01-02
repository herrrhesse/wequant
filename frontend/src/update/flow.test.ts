// Run with `npm test`. The update flow over fake app functions and a clock the test moves.
import assert from "node:assert/strict";
import { test } from "node:test";
import { tx } from "../text.ts";
import { type Busy, type Checked, createUpdates, DAY, type Failure, HOUR, POLL, type Progress, shown } from "./flow.ts";

const RELEASE = { version: "0.2.0", notes: "修好了回测页的一个问题", date: "2026-12-20T08:00:00Z" };
const LATEST: Checked = { current: "0.1.0", os: "linux", update: null };
const FOUND: Checked = { ...LATEST, update: RELEASE };
const OFFLINE: Failure = { code: "network", message: "error sending request" };
const NONE: Busy = { count: 0, kinds: [] };
const BACKTEST: Busy = { count: 1, kinds: ["backtest"] };

/** Every pending promise callback has run. */
const settle = () => new Promise((ok) => setImmediate(ok));

/** The app's functions as the test sets them, a clock it moves, and what was asked of them. */
function app() {
  const world = {
    now: 0,
    answer: FOUND as Checked | Failure,
    jobs: NONE as Busy | Error,
    /** Answers to the next job questions, before `jobs`. */
    nextJobs: [] as Busy[],
    yes: true,
    downloadFails: null as Failure | null,
    installFails: null as Failure | null,
    /** What the download waits for before it is done. */
    slow: null as Promise<void> | null,
    checks: 0,
    downloads: [] as string[],
    installs: [] as string[],
    questions: [] as string[],
    progress: null as ((p: Progress) => void) | null,
    timers: [] as { ms: number; due: number; fn: () => void; on: boolean }[],
  };
  const updates = createUpdates({
    check: async () => {
      world.checks += 1;
      const a = world.answer;
      if ("code" in a) throw a;
      return a;
    },
    download: async (version, progress) => {
      world.downloads.push(version);
      world.progress = progress;
      await world.slow;
      if (world.downloadFails) throw world.downloadFails;
    },
    install: (version) => {
      world.installs.push(version);
      return world.installFails ? Promise.reject(world.installFails) : new Promise<void>(() => undefined); // the app restarts
    },
    busy: async () => {
      const next = world.nextJobs.shift();
      if (next) return next;
      if (world.jobs instanceof Error) throw world.jobs;
      return world.jobs;
    },
    confirm: async (question) => {
      world.questions.push(question);
      return world.yes;
    },
    now: () => world.now,
    every: (ms, fn) => {
      const timer = { ms, due: world.now + ms, fn, on: true };
      world.timers.push(timer);
      return () => {
        timer.on = false;
      };
    },
  });
  /** Move the clock on by ms, running each timer when it is due. */
  const pass = async (ms: number) => {
    const end = world.now + ms;
    for (;;) {
      const next = world.timers.filter((t) => t.on && t.due <= end).sort((a, b) => a.due - b.due)[0];
      if (!next) break;
      world.now = next.due;
      next.due += next.ms;
      next.fn();
      await settle();
    }
    world.now = end;
    await settle();
  };
  return { world, updates, pass };
}

test("at start a newer version shows at the foot of the page with its notes, and 以后再说 hides it", async () => {
  const { updates } = app();
  updates.start();
  await settle();
  assert.deepEqual(shown(updates.get()), RELEASE);
  assert.equal(updates.get().current, "0.1.0");
  updates.putOff();
  assert.equal(shown(updates.get()), null);
});

test("a check of its own that fails says nothing; nothing shows", async () => {
  const { world, updates } = app();
  world.answer = OFFLINE;
  updates.start();
  await settle();
  assert.equal(world.checks, 1);
  assert.equal(shown(updates.get()), null);
  assert.deepEqual(updates.get().manual, { kind: "idle" });
  assert.deepEqual(updates.get().install, { kind: "idle" });
});

test("while the app stays open it checks again a day after its last check, and an hour after a failed one", async () => {
  const { world, updates, pass } = app();
  world.answer = LATEST;
  updates.start();
  await settle();
  await pass(DAY - HOUR);
  assert.equal(world.checks, 1);
  world.answer = FOUND;
  await pass(HOUR);
  assert.equal(world.checks, 2);
  assert.deepEqual(shown(updates.get()), RELEASE);
  world.answer = OFFLINE;
  await pass(DAY);
  assert.equal(world.checks, 3);
  await pass(HOUR);
  assert.equal(world.checks, 4);
  assert.deepEqual(shown(updates.get()), RELEASE, "a failed check keeps the version found");
});

test("关于's 检查更新 always answers: up to date, a newer version, or why it failed", async () => {
  const { world, updates } = app();
  world.answer = LATEST;
  const checking = updates.checkNow();
  assert.deepEqual(updates.get().manual, { kind: "checking" });
  await checking;
  assert.deepEqual(updates.get().manual, { kind: "latest", current: "0.1.0" });
  world.answer = FOUND;
  await updates.checkNow();
  assert.deepEqual(updates.get().manual, { kind: "found", release: RELEASE });
  world.answer = OFFLINE;
  await updates.checkNow();
  assert.deepEqual(updates.get().manual, { kind: "failed", failure: OFFLINE });
});

test("a version put off shows again when 关于 finds it", async () => {
  const { updates } = app();
  updates.start();
  await settle();
  updates.putOff();
  await updates.checkNow();
  assert.deepEqual(shown(updates.get()), RELEASE);
});

/** A download the test ends. */
function held() {
  let end: () => void = () => undefined;
  const slow = new Promise<void>((ok) => (end = ok));
  return { slow, end: () => end() };
}

test("安装 downloads first, showing how far it is, and asks only once the package is there", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  const { slow, end } = held();
  world.slow = slow;
  void updates.install();
  await settle();
  assert.deepEqual(world.downloads, ["0.2.0"]);
  assert.deepEqual(updates.get().install, { kind: "downloading", progress: null });
  const progress = { downloaded: 512, total: 2048, again: false };
  world.progress!(progress);
  assert.deepEqual(updates.get().install, { kind: "downloading", progress });
  assert.deepEqual([world.questions, world.installs], [[], []], "neither asked nor installed while it downloads");
  end();
  await settle();
  assert.deepEqual(world.questions, [tx.update.question("0.2.0", "linux", false)]);
  assert.match(world.questions[0]!, /^WeQuant 0\.2\.0 已经下载好。现在安装吗？/);
  assert.deepEqual(world.installs, ["0.2.0"]);
  assert.deepEqual(updates.get().install, { kind: "installing" });
});

test("a job started while it downloads holds the install back; it asks once the job has ended", async () => {
  const { world, updates, pass } = app();
  updates.start();
  await settle();
  const { slow, end } = held();
  world.slow = slow;
  void updates.install();
  await settle();
  world.jobs = BACKTEST;
  end();
  await settle();
  assert.deepEqual(updates.get().install, { kind: "waiting", busy: BACKTEST });
  assert.deepEqual([world.questions, world.installs], [[], []]);
  world.jobs = NONE;
  await pass(POLL);
  assert.deepEqual(world.installs, ["0.2.0"]);
  assert.deepEqual(world.downloads, ["0.2.0"], "not downloaded again");
});

test("a failed download says why, and nothing is asked or installed; 重试 downloads again", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.downloadFails = OFFLINE;
  await updates.install();
  assert.deepEqual(updates.get().install, { kind: "failed", failure: OFFLINE });
  assert.deepEqual([world.questions, world.installs], [[], []]);
  world.downloadFails = null;
  void updates.install();
  await settle();
  assert.deepEqual([world.downloads, world.installs], [["0.2.0", "0.2.0"], ["0.2.0"]]);
});

test("installing asks first: no means nothing is installed, yes installs the version found", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.yes = false;
  await updates.install();
  assert.deepEqual(world.questions, [tx.update.question("0.2.0", "linux", false)]);
  assert.deepEqual(world.installs, []);
  assert.deepEqual(updates.get().install, { kind: "idle" });
  world.yes = true;
  void updates.install();
  await settle();
  assert.deepEqual(world.installs, ["0.2.0"]);
});

test("while a job runs nothing is installed; once the jobs have ended it asks again", async () => {
  const { world, updates, pass } = app();
  updates.start();
  await settle();
  world.jobs = BACKTEST;
  await updates.install();
  assert.deepEqual(updates.get().install, { kind: "waiting", busy: BACKTEST });
  assert.deepEqual(world.downloads, ["0.2.0"], "downloaded while the job runs");
  assert.deepEqual(world.questions, [], "not asked while the job runs");
  await pass(POLL * 3);
  assert.deepEqual(updates.get().install, { kind: "waiting", busy: BACKTEST });
  // Not listed is not ended: it waits on.
  world.jobs = new Error("backend down");
  await pass(POLL * 3);
  assert.deepEqual(updates.get().install, { kind: "waiting", busy: BACKTEST });
  assert.deepEqual(world.questions, []);
  world.jobs = NONE;
  await pass(POLL);
  assert.deepEqual(world.questions, [tx.update.question("0.2.0", "linux", true)]);
  assert.match(world.questions[0]!, /^后台任务已经结束。/);
  assert.deepEqual(world.installs, ["0.2.0"]);
});

test("不等了 stops waiting for the jobs: nothing is asked or installed when they end", async () => {
  const { world, updates, pass } = app();
  updates.start();
  await settle();
  world.jobs = BACKTEST;
  await updates.install();
  updates.stopWaiting();
  assert.deepEqual(updates.get().install, { kind: "idle" });
  world.jobs = NONE;
  await pass(POLL * 3);
  assert.deepEqual(world.questions, []);
  assert.deepEqual(world.installs, []);
});

test("a job started while the question was open holds the install back", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.nextJobs = [NONE];
  world.jobs = BACKTEST;
  await updates.install();
  assert.equal(world.questions.length, 1);
  assert.deepEqual(world.installs, []);
  assert.deepEqual(updates.get().install, { kind: "waiting", busy: BACKTEST });
});

test("jobs that cannot be listed hold the install back, and say so", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.jobs = new Error("backend down");
  await updates.install();
  assert.deepEqual(world.questions, []);
  assert.deepEqual(world.installs, []);
  assert.deepEqual(updates.get().install, { kind: "failed", failure: { code: "jobs_unknown", message: "backend down" } });
});

test("a failed install says why; 重试 asks again, 以后再说 hides it", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.installFails = { code: "signature", message: "The signature verification failed" };
  await updates.install();
  assert.deepEqual(updates.get().install, { kind: "failed", failure: world.installFails });
  assert.deepEqual(shown(updates.get()), RELEASE);
  await updates.install();
  assert.equal(world.questions.length, 2);
  updates.putOff();
  assert.deepEqual(updates.get().install, { kind: "idle" });
  assert.equal(shown(updates.get()), null);
});

test("the app's own refusal while a job runs waits for the jobs too", async () => {
  const { world, updates } = app();
  updates.start();
  await settle();
  world.installFails = { code: "jobs_running", message: "1 job(s) queued or running" };
  await updates.install();
  assert.equal(updates.get().install.kind, "waiting");
});
