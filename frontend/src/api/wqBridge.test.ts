// Run with `npm test`. scripts/wq-bridge.mjs, the e2e tests' HTTP face of the Rust version: which files it lets the
// browser download, and how it hands the operations to one `wq serve-stdin`, played by the program below.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { bridge } from "../../scripts/wq-bridge.mjs";

const base = mkdtempSync(join(tmpdir(), "wq-bridge-"));
const home = join(base, "home");
let server: ReturnType<typeof bridge>;
let port = 0;

/** Answers as `wq serve-stdin` does: `echo` with its arguments and the request; `slow` once `fast` was asked, after its
 * answer; `refuse` with an ErrorBody; `die` by ending with 7; jobs_show with the next change of job 5, which is asked for
 * twice before it changes, with job 6 that never ends (`asked`: how often), with not_ported of job 7, and no other. A
 * request nobody waits for any more it answers as stopped, and says which those are (`unwanted`). It writes a file when its
 * stdin closes. */
const FAKE = `
import { createInterface } from "node:readline";
import { writeFileSync } from "node:fs";
const say = (id, exit, body) => console.log(JSON.stringify({ id, exit, body: JSON.stringify(body) }));
const refused = (code) => ({ name: "USAGE", exit: 2, message: code, detail: [{ code }], complete: true });
const changes = [[1, "queued"], [1, "queued"], [2, "running"], [2, "running"], [3, "succeeded"], [4, "never asked for"]];
let slow = null;
let asked = 0;
const names = new Map();
const givenUp = [];
const show = {
  5: () => { const [seq, state] = changes.shift(); return [0, { id: 5, seq, state }]; },
  6: () => [0, { id: 6, seq: ++asked && 1, state: "running" }],
  7: () => [2, refused("not_ported")],
};
createInterface({ input: process.stdin }).on("line", (line) => {
  const { id, name, body, unwanted } = JSON.parse(line);
  if (unwanted) { givenUp.push(names.get(unwanted)); return say(unwanted, 130, { ...refused("stopped"), name: "INTERRUPTED" }); }
  names.set(id, name);
  if (name === "unwanted") say(id, 0, givenUp);
  if (name === "echo") say(id, 0, { args: process.argv.slice(2), body, pid: process.pid });
  if (name === "slow") slow = id;
  if (name === "fast") { say(id, 0, "fast"); say(slow, 0, "slow"); }
  if (name === "refuse") say(id, 2, refused("not_ported"));
  if (name === "die") process.exit(7);
  if (name === "asked") say(id, 0, asked);
  if (name === "jobs_show") say(id, ...(show[JSON.parse(body).id]?.() ?? [3, { ...refused("unknown_job"), name: "NOT_FOUND" }]));
}).on("close", () => writeFileSync(process.argv.at(-1), "closed"));
`;

/** GET path as it is written: fetch would resolve its "..". */
const get = (path: string, headers: Record<string, string> = {}) => ask("GET", path, headers);

const ask = (method: string, path: string, headers: Record<string, string> = {}, body = "") =>
  new Promise<{ status?: number; text: string; marked?: string }>((ok, fail) => {
    const asked = request({ host: "127.0.0.1", port, path, method, headers, agent: false }, (res) => {
      let text = "";
      res.setEncoding("utf8").on("data", (part: string) => (text += part));
      const marked = res.headers["x-wq-not-ported"] as string | undefined;
      res.on("end", () => ok({ status: res.statusCode, text, ...(marked ? { marked } : {}) }));
    });
    asked.on("error", fail).end(body);
  });

/** POST /api/name with the token: the status and what was answered. */
async function op(name: string, body = "{}") {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  const { status, text, marked } = await ask("POST", `/api/${name}`, { "x-wequant-token": token, "content-type": "application/json" }, body);
  return { status, marked, body: JSON.parse(text) as unknown };
}

/** The bridge over a new FAKE, at the port of the one before. */
async function restart() {
  if (server) await new Promise((ok) => server.close(ok));
  rmSync(join(base, "closed"), { force: true });
  server = bridge({ wq: [process.execPath, join(base, "wq.mjs")], home, imports: join(base, "uploads"), dist: base, port, extra: ["--settings", join(base, "closed")] }).listen(port, "127.0.0.1");
  await new Promise((ok) => server.once("listening", ok));
}

before(async () => {
  mkdirSync(join(home, "exports", "folder"), { recursive: true });
  for (const [name, text] of [["exports/动量.json", "{}"], ["exports/folder/deep.json", "deep"], ["secret.json", "secret"]] as const) writeFileSync(join(home, name), text);
  if (process.platform !== "win32") symlinkSync(join(home, "secret.json"), join(home, "exports", "link.json")); // Windows asks for a right to make one
  const free = createServer().listen(0, "127.0.0.1");
  await new Promise((ok) => free.once("listening", ok));
  port = (free.address() as AddressInfo).port; // the bridge names it in the hosts it answers
  await new Promise((ok) => free.close(ok));
  writeFileSync(join(base, "wq.mjs"), FAKE);
  await restart();
});

after(async () => {
  await new Promise((ok) => server.close(ok));
  rmSync(base, { recursive: true, force: true });
});

test("a connection is not closed between two requests of one test", async () => {
  const kept = await new Promise<string>((ok, fail) => {
    const asked = request({ host: "127.0.0.1", port, path: "/api/token", headers: { connection: "keep-alive" }, agent: false }, (res) => {
      ok(res.headers["keep-alive"] as string);
      res.destroy();
    });
    asked.on("error", fail).end();
  });
  assert.ok(Number(/^timeout=(\d+)/.exec(kept)?.[1]) > 240, kept); // the longest test's time, in seconds
});

test("an upload is kept as a file of its name in the folder for them, only one named as an export, with the token", async () => {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  const put = (name: string, headers = { "x-wequant-token": token }) => ask("PUT", `/api/imports/${name}`, headers, "a run");
  const kept = await put(encodeURIComponent("回测 1.wqrun"));
  const path = join(base, "uploads", "回测 1.wqrun");
  assert.deepEqual([kept.status, JSON.parse(kept.text)], [200, { path }]);
  assert.equal(readFileSync(path, "utf8"), "a run");
  for (const name of ["a.json", "%2E%2E%2Fa.wqrun", "%2Ftmp%2Fa.wqrun", "a%00.wqrun", "%.wqrun"]) assert.equal((await put(name)).status, 422, name);
  assert.equal((await put("b.wqrun", { "x-wequant-token": "wrong" })).status, 403);
  assert.deepEqual(readdirSync(join(base, "uploads")), ["回测 1.wqrun"]);
});

test("a download is a file of exports/ and nothing else", async () => {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  const asked = (name: string) => get(`/api/exports/${name}?token=${encodeURIComponent(token)}`);
  assert.deepEqual(await asked(encodeURIComponent("动量.json")), { status: 200, text: "{}" });
  const others = ["", ".", "none.json", "folder", "folder/deep.json", "link.json", "%"];
  const paths = ["../secret.json", "../exports/../secret.json", "folder/deep.json", join(home, "secret.json"), join(home, "exports", "动量.json"), "a\0b"];
  for (const name of [...others, ...paths.map(encodeURIComponent)]) {
    const { status, text } = await asked(name);
    assert.equal(status, 404, name);
    assert.doesNotMatch(text, /^(secret|deep)$/, name);
  }
});

test("a download needs the token", async () => {
  const path = `/api/exports/${encodeURIComponent("动量.json")}`;
  assert.equal((await get(path)).status, 403);
  assert.equal((await get(`${path}?token=wrong`)).status, 403);
});

test("wq is told of a request whose page goes away before it is answered, and of no other", async () => {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  assert.equal((await op("echo")).status, 200);
  const left = request({ host: "127.0.0.1", port, path: "/api/slow", method: "POST", headers: { "x-wequant-token": token, "content-type": "application/json" }, agent: false });
  left.on("error", () => undefined).end("{}");
  await new Promise((ok) => setTimeout(ok, 200)); // it is asked
  left.destroy();
  let told: unknown = [];
  for (let i = 0; i < 100 && (told as string[]).length === 0; i++) told = (await op("unwanted")).body;
  assert.deepEqual(told, ["slow"]);
});

test("one wq answers every operation, with the bridge's flags and the request as it came", async () => {
  const request = '{"名": 1.0}';
  const first = await op("echo", request);
  const args = ["serve-stdin", "--home", home, "--settings", join(base, "closed")];
  const { pid, ...said } = first.body as { pid: number };
  assert.deepEqual({ status: first.status, said }, { status: 200, said: { args, body: request } });
  assert.equal(((await op("echo")).body as { pid: number }).pid, pid);
});

test("each question gets its own answer, whichever wq answers first", async () => {
  const slow = op("slow");
  await new Promise((ok) => setTimeout(ok, 200));
  assert.equal((await op("fast")).body, "fast");
  assert.equal((await slow).body, "slow");
});

test("a refusal has its exit's status, and not_ported names the operation", async () => {
  const { status, marked } = await op("refuse");
  assert.deepEqual({ status, marked }, { status: 422, marked: "refuse" });
});

/** Where the events of job id are, the token with it. */
async function eventsOf(id: number) {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  return `/api/jobs/${id}/events?token=${encodeURIComponent(token)}`;
}

/** The events of job id: the status, and each event's seq and state. */
async function events(id: number) {
  const { status, text, marked } = await get(await eventsOf(id));
  if (status !== 200) return { status, marked };
  const jobs = text.split("\n\n").filter(Boolean).map((event) => {
    const data = /^event: job\ndata: (.*)$/.exec(event)?.[1];
    assert.ok(data, event);
    return JSON.parse(data) as { seq: number; state: string };
  });
  return { status, jobs: jobs.map((job) => [job.seq, job.state]) };
}

test("a job's events are its changes, each once, and end with the job", async () => {
  await restart();
  const jobs = [[1, "queued"], [2, "running"], [3, "succeeded"]];
  assert.deepEqual(await events(5), { status: 200, jobs });
  assert.deepEqual(await events(8), { status: 404, marked: undefined }, "a job there is not");
  assert.deepEqual(await events(7), { status: 422, marked: "@job_events" }, "not in the Rust version yet");
  assert.equal((await get("/api/jobs/5/events")).status, 403, "without the token");
});

test("a job is asked for as long as the page follows it", async () => {
  await restart();
  const page = request({ host: "127.0.0.1", port, path: await eventsOf(6), agent: false });
  page.on("error", () => undefined); // it goes away below
  await new Promise((ok) => page.on("response", (res) => res.once("data", ok)).end());
  page.destroy();
  await new Promise((ok) => setTimeout(ok, 300));
  const asked = (await op("asked")).body;
  await new Promise((ok) => setTimeout(ok, 500));
  assert.equal((await op("asked")).body, asked);
});

test("closing the bridge closes wq's stdin, as closing the App's window does", async () => {
  await restart();
  assert.equal(existsSync(join(base, "closed")), false);
  await new Promise((ok) => server.close(ok));
  for (let i = 0; i < 50 && !existsSync(join(base, "closed")); i += 1) await new Promise((ok) => setTimeout(ok, 100));
  assert.equal(readFileSync(join(base, "closed"), "utf8"), "closed");
  await restart();
});

test("once wq has ended, the questions it left and every later one are a 500 that says how it ended", async () => {
  await restart();
  const left = op("slow");
  await new Promise((ok) => setTimeout(ok, 200));
  for (const { status, body } of [await op("die"), await left, await op("echo")]) {
    assert.equal(status, 500);
    assert.match((body as { message: string }).message, /serve-stdin ended \(exit 7\)/);
  }
});
