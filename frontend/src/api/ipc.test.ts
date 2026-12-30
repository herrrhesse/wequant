// Run with `npm test`. The IPC transport over a scripted invoke, listen and dialogs (no Tauri here). Synthetic bodies
// only (D20).
import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { isDeepStrictEqual } from "node:util";
import { ApiError, backendState, isErrorBody, Unreachable } from "./http.ts";
import { fileName } from "./fileName.ts";
import { ipcTransport, JOB_EVENT, suggestedName, type Tauri } from "./ipc.ts";
import { Cancelled, Failed } from "./transport.ts";
import type { ErrorBody, JobInfo } from "./types.gen";

/** An ErrorBody as src-tauri/src/ops.rs writes it. */
const failure = (exit: number, name: string, code: string) =>
  ({ exit, name, message: code, detail: [{ code, message: code, loc: [], path: [], position: null, hint: null }], complete: true }) as ErrorBody;

const job = (id: number, state: JobInfo["state"], seq: number) => ({ id, state, seq, kind: "backtest", fraction: 0 }) as JobInfo;

/** The raw bytes of a JSON text, as Tauri gives the page an answer the app sends raw. */
const bytes = (text: string) => new TextEncoder().encode(text).buffer;

/** Tauri scripted: invoke answers with answer() (a throw is a rejection), op as src-tauri/src/ops.rs answers: a result
 * as the raw bytes of its JSON text (a string is that text, kept as it is), an ErrorBody as its JSON text; listen keeps
 * the handler until unlistened. */
function fake(answer: (command: string, args: Record<string, unknown>) => unknown, options: { listen?: () => Promise<void> } = {}) {
  const invoked: [string, Record<string, unknown>][] = [];
  const dialogs: [string, Record<string, unknown>][] = [];
  const handlers = new Set<(event: { payload: unknown }) => void>();
  let unlistened = 0;
  let chosen: string | null = null;
  const tauri: Tauri = {
    invoke: async (command, args) => {
      invoked.push([command, args]);
      if (command !== "op") return answer(command, args);
      let value: unknown;
      try {
        value = await answer(command, args);
      } catch (e) {
        throw isErrorBody(e) ? JSON.stringify(e) : e;
      }
      return bytes(typeof value === "string" ? value : JSON.stringify(value));
    },
    listen: async (event, handler) => {
      assert.equal(event, JOB_EVENT);
      await options.listen?.();
      handlers.add(handler);
      return () => {
        handlers.delete(handler);
        unlistened++;
      };
    },
    open: async (o) => (dialogs.push(["open", o]), chosen),
    openMany: async (o) => (dialogs.push(["openMany", o]), chosen === null ? null : chosen.split("|")),
    save: async (o) => (dialogs.push(["save", o]), chosen),
  };
  const emit = (payload: unknown) => [...handlers].forEach((h) => h({ payload }));
  return { tauri, invoked, dialogs, emit, choose: (path: string | null) => (chosen = path), listening: () => handlers.size, unlistened: () => unlistened };
}

/** Let the pending promise callbacks run. */
const settle = () => new Promise((ok) => setImmediate(ok));

test("a call is invoke('op', {name, request}) and resolves with its answer", async () => {
  const f = fake(() => ({ book: 1 }));
  assert.deepEqual(await ipcTransport(f.tauri).call("runs_show", { id: "r1" }), { book: 1 });
  assert.deepEqual(f.invoked, [["op", { name: "runs_show", request: { id: "r1" } }]]);
});

test("a result is read from the bytes of its JSON text: its maps keep the text's key order, as over HTTP", async () => {
  // Not sorted, as the Python version's models write them; the page shows such maps in this order.
  const text = '{"counts":{"kind":{"st":3,"delisted":5,"merged":1}},"metrics":{"sharpe":1.5,"annual_return":0.12,"alpha":0},"name":"策略"}';
  const encoded = new TextEncoder().encode(text);
  const shifted = new Uint8Array(encoded.length + 2);
  shifted.set(encoded, 2);
  // An ArrayBuffer, a view into a larger one, or numbers (Tauri writes the answer into a script when its IPC protocol
  // is blocked).
  for (const raw of [encoded.buffer, shifted.subarray(2), Array.from(encoded)]) {
    const f = fake(() => undefined);
    f.tauri.invoke = async () => raw;
    const got = (await ipcTransport(f.tauri).call("data_delistings", {})) as unknown as {
      counts: { kind: Record<string, number> };
      metrics: Record<string, number>;
    };
    assert.deepEqual(Object.keys(got.counts.kind), ["st", "delisted", "merged"]);
    assert.deepEqual(Object.keys(got.metrics), ["sharpe", "annual_return", "alpha"]);
    assert.equal(JSON.stringify(got), text);
  }
});

test("an ErrorBody is an ApiError with the status wequant serve gives its exit; any other failure is no backend", async () => {
  const cases: [number, string, number][] = [
    [2, "USAGE", 422],
    [3, "NOT_FOUND", 404],
    [4, "UNREACHABLE", 503],
    [5, "LOCKED", 409],
    [70, "INTERNAL", 500],
    [130, "INTERRUPTED", 499],
    [1, "PROBLEMS", 500],
  ];
  for (const [exit, name, status] of cases) {
    const body = failure(exit, name, "not_ported");
    const t = ipcTransport(
      fake(() => {
        throw body;
      }).tauri,
    );
    await assert.rejects(t.call("labels", {}), (e) => e instanceof ApiError && e.status === status && isDeepStrictEqual(e.body, body) && e.operation === "labels");
    assert.equal(backendState.get(), false);
  }
  const refused = ipcTransport(
    fake(() => {
      throw "Command op not allowed by ACL";
    }).tauri,
  );
  await assert.rejects(refused.call("labels", {}), (e) => e instanceof Unreachable && e.operation === "labels");
  assert.equal(backendState.get(), true); // the App shows its full-page notice
  for (const other of ['{"detail":"not an ErrorBody"}', "[]"]) {
    const t = ipcTransport({ ...fake(() => undefined).tauri, invoke: () => Promise.reject(other) });
    await assert.rejects(t.call("labels", {}), (e) => e instanceof Unreachable, other);
  }
  await ipcTransport(fake(() => ({})).tauri).call("labels", {});
  assert.equal(backendState.get(), false);
});

test("an operation the app does not know is its USAGE unknown_operation, as `wq op` says: a 422, not HTTP's 404 no_route", async () => {
  // Nothing in the page treats no_route apart from other errors, so the body goes to the page as it came.
  const body = failure(2, "USAGE", "unknown_operation");
  const t = ipcTransport(
    fake(() => {
      throw body;
    }).tauri,
  );
  await assert.rejects(t.call("op_from_a_newer_page" as "labels", {}), (e) => e instanceof ApiError && e.status === 422 && e.body.detail?.[0]?.code === "unknown_operation");
  assert.equal(backendState.get(), false); // the app answered: no full-page notice
});

test("an aborted call rejects with the signal's reason, tells the app that nobody waits for it, and drops the late answer", async () => {
  let answer: (v: unknown) => void = () => undefined;
  const f = fake((command) => (command === "op_unwanted" ? null : new Promise((ok) => (answer = ok))));
  const t = ipcTransport(f.tauri);
  const controller = new AbortController();
  const pending = t.call("labels", {}, controller.signal);
  const other = t.call("labels", {}, new AbortController().signal);
  controller.abort();
  await assert.rejects(pending, (e) => e instanceof Error && e.name === "AbortError");
  const [first, second] = f.invoked.map(([, args]) => args.call as number);
  assert.deepEqual(f.invoked, [
    ["op", { name: "labels", request: {}, call: first }],
    ["op", { name: "labels", request: {}, call: second }],
    ["op_unwanted", { call: first }],
  ]);
  assert.notEqual(first, second);
  answer({});
  await other;
  await assert.rejects(t.call("labels", {}, controller.signal), (e) => e instanceof Error && e.name === "AbortError");
});

test("a job: its state now from jobs_show, then its own events, newest only, until it has finished", async () => {
  const f = fake((_, args) => (args.name === "jobs_show" ? job(7, "running", 3) : {}));
  const seen: number[] = [];
  const stop = ipcTransport(f.tauri).follow(7, (j) => seen.push(j.seq));
  await settle();
  assert.deepEqual(f.invoked, [["op", { name: "jobs_show", request: { id: 7 } }]]);
  assert.deepEqual(seen, [3]);
  f.emit(job(8, "running", 9)); // another job
  f.emit(job(7, "running", 2)); // older than what the page has
  f.emit(job(7, "running", 4));
  f.emit(job(7, "succeeded", 5));
  await settle();
  assert.deepEqual(seen, [3, 4, 5]);
  assert.equal(f.unlistened(), 1);
  assert.equal(f.listening(), 0);
  stop();
  await settle();
  assert.equal(f.unlistened(), 1);
});

test("a job's events can come before jobs_show answers; an older answer is dropped", async () => {
  let show: (j: JobInfo) => void = () => undefined;
  const f = fake(() => new Promise((ok) => (show = ok)));
  const seen: number[] = [];
  ipcTransport(f.tauri).follow(7, (j) => seen.push(j.seq));
  await settle();
  f.emit(job(7, "running", 6));
  show(job(7, "running", 5));
  await settle();
  assert.deepEqual(seen, [6]);
});

test("stopping stops listening, also when it comes before listening has begun", async () => {
  const f = fake(() => job(7, "running", 1));
  const stop = ipcTransport(f.tauri).follow(7, () => undefined);
  await settle();
  stop();
  await settle();
  assert.deepEqual([f.listening(), f.unlistened()], [0, 1]);

  let begin: () => void = () => undefined;
  const g = fake(() => job(7, "running", 1), { listen: () => new Promise((ok) => (begin = ok)) });
  const seen: number[] = [];
  ipcTransport(g.tauri).follow(7, (j) => seen.push(j.seq))();
  begin();
  await settle();
  assert.deepEqual([g.listening(), g.unlistened(), g.invoked.length, seen.length], [0, 1, 0, 0]);
});

test("without job events (listening refused) jobs_show is polled until the job has finished", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const states = [job(7, "running", 1), job(7, "running", 2), job(7, "failed", 3)];
    const f = fake(() => states.shift());
    f.tauri.listen = async () => {
      throw "event.listen not allowed";
    };
    const seen: string[] = [];
    ipcTransport(f.tauri).follow(7, (j) => seen.push(j.state));
    await settle();
    for (let i = 0; i < 3; i++) {
      mock.timers.tick(800);
      await settle();
    }
    assert.deepEqual(seen, ["running", "running", "failed"]);
    assert.equal(f.invoked.length, 3);
  } finally {
    mock.timers.reset();
  }
});

test("an export asks where with the save dialog and the op writes there; a closed dialog is Cancelled", async () => {
  const f = fake(() => ({ path: "/home/u/r1.wqrun", bytes: 9 }));
  const t = ipcTransport(f.tauri);
  f.choose("/home/u/r1.wqrun");
  await t.exportFile("runs_export", { id: "r1" });
  assert.deepEqual(f.dialogs, [["save", { title: "导出回测存档", defaultPath: "r1.wqrun", filters: [{ name: "WeQuant 回测存档", extensions: ["wqrun"] }] }]]);
  assert.deepEqual(f.invoked, [["op", { name: "runs_export", request: { id: "r1", path: "/home/u/r1.wqrun" } }]]);
  f.choose(null);
  await assert.rejects(t.exportFile("strategy_export", { ids: ["a"] }), (e) => e instanceof Cancelled);
  assert.equal(f.invoked.length, 1);
});

test("an import asks for the file with the open dialog and the op reads its path; a closed dialog is Cancelled", async () => {
  const f = fake(() => ({ data_version: 4 }));
  const t = ipcTransport(f.tauri);
  f.choose("C:\\Users\\u\\v4.wqver");
  assert.deepEqual(await t.importFile("data_import"), { data_version: 4 });
  assert.deepEqual(f.dialogs, [["open", { title: "导入数据版本", filters: [{ name: "WeQuant 数据版本", extensions: ["wqver"] }] }]]);
  assert.deepEqual(f.invoked, [["op", { name: "data_import", request: { path: "C:\\Users\\u\\v4.wqver" } }]]);
  f.choose(null);
  await assert.rejects(t.importFile("runs_import"), (e) => e instanceof Cancelled);
  assert.equal(f.invoked.length, 1);
});

test("the file dialog for several files gives their paths; a closed one is Cancelled", async () => {
  const f = fake(() => ({}));
  const t = ipcTransport(f.tauri);
  const asked = { title: "选择", filter: { name: "CSV 表格", extensions: ["csv"] } };
  f.choose("/d/a.csv|/d/b.csv");
  assert.deepEqual(await t.pickFiles(asked), ["/d/a.csv", "/d/b.csv"]);
  assert.deepEqual(f.dialogs, [["openMany", { title: "选择", filters: [asked.filter] }]]);
  f.choose(null);
  await assert.rejects(t.pickFiles(asked), (e) => e instanceof Cancelled);
});

test("the folder dialog opens in the folder the page starts from", async () => {
  const f = fake(() => ({}));
  const t = ipcTransport(f.tauri);
  f.choose("/data/wq");
  assert.equal(await t.pickFolder({ title: "选择数据存放的文件夹", start: "/home/u/.wequant" }), "/data/wq");
  f.choose(null);
  assert.equal(await t.pickFolder({ title: "t", start: "" }), null);
  assert.deepEqual(f.dialogs, [
    ["open", { title: "选择数据存放的文件夹", defaultPath: "/home/u/.wequant", directory: true }],
    ["open", { title: "t", defaultPath: undefined, directory: true }],
  ]);
});

test("a text the page made goes to save_text with its file name; a closed dialog is Cancelled, a failed write Failed", async () => {
  let answer: unknown = "/home/u/bars.csv";
  const f = fake(() => {
    if (answer instanceof Error) throw answer.message;
    return answer;
  });
  const t = ipcTransport(f.tauri);
  await t.saveText("bars.csv", "code,date\n");
  assert.deepEqual(f.invoked, [["save_text", { fileName: "bars.csv", text: "code,date\n" }]]);
  assert.deepEqual(f.dialogs, []); // the app opens the dialog itself: the page names no path
  answer = null;
  await assert.rejects(t.saveText("bars.csv", "x"), (e) => e instanceof Cancelled);
  answer = new Error("没有权限写入 /root/bars.csv");
  await assert.rejects(t.saveText("bars.csv", "x"), (e) => e instanceof Failed && e.message === "没有权限写入 /root/bars.csv");
});

test("the save dialog suggests the backend's own file names, as far as the request tells them", () => {
  assert.equal(suggestedName("runs_export", { id: "20261107-ab12" }), "20261107-ab12.wqrun");
  assert.equal(suggestedName("data_export", { data_version: 12 }), "v12.wqver");
  assert.equal(suggestedName("data_export", {}), "数据版本.wqver");
  const day = new Date(2026, 0, 5);
  assert.equal(suggestedName("runs_table_export", { id: "r1", table: "orders" }, "动量-订单.csv"), "动量-订单.csv");
  assert.equal(suggestedName("strategy_export", { ids: ["a", "b"] }, undefined, day), "策略-2026-01-05.json");
  assert.equal(suggestedName("strategy_export", { ids: ["a"] }, "20 日动量", day), "20 日动量.json");
  assert.equal(suggestedName("strategy_export", { ids: ["a"] }, "???", day), "策略-2026-01-05.json");
});

test("a strategy's name as a file name: what Windows refuses goes, a long one is cut between characters", () => {
  assert.equal(fileName('a\\b/c:d*e?f"g<h>i|j\n'), "abcdefghij");
  assert.equal(fileName(" 动量 v1.5. . "), "动量 v1.5");
  assert.equal(fileName(" . "), "");
  assert.equal(fileName("nul"), "");
  assert.equal(fileName("NUL.旧"), "");
  assert.equal(fileName("null"), "null");
  assert.equal(fileName("策".repeat(100)), "策".repeat(66)); // 198 bytes
  assert.equal(fileName("🐻".repeat(80)), "🐻".repeat(50));
});
