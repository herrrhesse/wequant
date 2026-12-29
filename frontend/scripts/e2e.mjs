// `npm run e2e`: build, make a demo home, start `wequant serve` on it, run Playwright, then stop everything.
// Two shapes (WQ_E2E_MODE):
//   release (default with an API): `wequant serve` hosts the built dist itself; the browser talks to serve only.
//   dev: `vite preview` serves dist and proxies /api to serve, as during development.
// Without WQ_SERVE_CMD only the smoke test runs, on vite preview. Nothing is hard-coded: commands, paths and ports come from the environment
// (or frontend/.env.e2e.local, KEY=VALUE lines), with the defaults below.
//   WQ_UV            uv binary                       (default: /home/sure/micromamba/envs/quant/bin/uv, else `uv`)
//   WQ_DEMO_HOME     demo home directory             (default: ../../wequant_frontend_dev/demo-home, outside git)
//   WQ_DEMO_CMD      command that writes the demo home into a new directory; {home} and {uv} are replaced
//                    (default: {uv} run --frozen python -m tools.demo_home --out {home}; "none" keeps the home as is)
//   WQ_SERVE_CMD     command that serves the API; {home}, {port} and {uv} are replaced
//                    (default: {uv} run --frozen wequant serve --home {home} --port {port}; "none": smoke only)
//   WQ_API_PORT      API port                        (default: a free port, apart from a dev serve on 8731)
//   WQ_WEB_PORT      vite preview port, dev shape    (default: a free port)
//   WQ_E2E_MODE      release | dev                   (default: release)
//   WEQUANT_TOKEN    the API token every serve takes (default: a new random one), which Playwright sends
//   WQ_BACKEND       python | rust                   (default: python)
//   WQ_WQ            the wq binary, rust backend     (default: wq in the debug folder of $CARGO_TARGET_DIR, else of
//                                                    ../target, which the run builds first: see WQ_BUILD_WQ)
//   WQ_BUILD_WQ      0: take that wq as it is        (default, rust backend with no WQ_WQ: cargo build -p wq-cli
//                                                    first, so a run never takes a wq older than the source; a few
//                                                    seconds when it is up to date. CI builds it in a step of its own)
// The rust backend: `wq demo` makes the data (a failure fails the run, it never falls back to Python) and
// scripts/wq-bridge.mjs answers the pages from `wq serve-stdin` on it, release shape only. The Python demo home is made
// too, for the tests that show the App one or read a run Python made.
// Each bridge is a fake App: a settings file of its own and two folders of the App's own (--settings, --protected,
// all in the sandbox). The first-run bridge names no data root, so wq finds it as the App does, in a home folder of
// the sandbox (HOME, USERPROFILE), never the user's own.
// A test calling an operation the Rust version does not compute yet is skipped (e2e/fixtures.ts, e2e/ops.json); the
// run ends with how many ran and were skipped and the operations missed most (also in $GITHUB_STEP_SUMMARY). A run
// against Python records the operations each passing test called into e2e/ops.json.
// The serve gets its own settings folder (XDG_CONFIG_HOME, APPDATA on Windows) beside the demo home, so the data folder
// and first-run choices the tests make never reach the user's own settings; the tests' scratch folders sit there too.
// In the release shape a second serve runs on an empty folder (WQ_EMPTY_URL) for the first-run setup.
// No run reaches BaoStock. Python: e2e/no-baostock, whose baostock only raises, comes first on the PYTHONPATH of every
// program the run starts, and so of the workers a serve starts for its jobs; the run stops when Python finds another
// baostock. The Rust version: the run stops unless wq says that it cannot connect (`wq source-check`); the updates of
// e2e/update-rust.spec.ts ask `wq fake-baostock`, on this computer.
import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { appendFileSync, cpSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { basename, delimiter, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repo = resolve(root, "..");
const local = resolve(root, ".env.e2e.local");
const fileEnv = existsSync(local)
  ? Object.fromEntries(
      readFileSync(local, "utf8")
        .split("\n")
        .map((l) => l.trim())
        .filter((l) => l && !l.startsWith("#") && l.includes("="))
        .map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]),
    )
  : {};
const env = { ...fileEnv, ...process.env };
env.WEQUANT_TOKEN ||= randomBytes(24).toString("base64url"); // every serve and Playwright inherit it
const uvDefault = "/home/sure/micromamba/envs/quant/bin/uv";

const given = new Set();
/** A port nothing listens on now, never one given before in this run: the server it was given to may not listen yet
 * (Python takes a second), and the system may offer it again. */
async function freePort() {
  for (;;) {
    const port = await new Promise((ok, fail) => {
      const srv = createServer();
      srv.once("error", fail);
      srv.listen(0, "127.0.0.1", () => {
        const { port } = srv.address();
        srv.close(() => ok(String(port)));
      });
    });
    if (given.has(port)) continue;
    given.add(port);
    return port;
  }
}
const cfg = {
  uv: env.WQ_UV ?? (existsSync(uvDefault) ? uvDefault : "uv"),
  home: resolve(root, env.WQ_DEMO_HOME ?? "../../wequant_frontend_dev/demo-home"),
  demo: env.WQ_DEMO_CMD === "none" ? "" : (env.WQ_DEMO_CMD ?? "{uv} run --frozen python -m tools.demo_home --out {home}"),
  serve: env.WQ_SERVE_CMD === "none" ? "" : (env.WQ_SERVE_CMD ?? "{uv} run --frozen wequant serve --home {home} --port {port}"),
  apiPort: env.WQ_API_PORT ?? (await freePort()),
  webPort: env.WQ_WEB_PORT ?? (await freePort()),
  mode: env.WQ_E2E_MODE ?? "release",
  backend: env.WQ_BACKEND === "rust" ? "rust" : "python",
  wq: env.WQ_WQ ? resolve(root, env.WQ_WQ) : resolve(env.CARGO_TARGET_DIR ? resolve(repo, env.CARGO_TARGET_DIR) : resolve(repo, "target"), "debug", `wq${process.platform === "win32" ? ".exe" : ""}`),
  // A wq named by WQ_WQ is someone's own build: cargo build -p wq-cli would not make it.
  buildWq: env.WQ_BACKEND === "rust" && !env.WQ_WQ && env.WQ_BUILD_WQ !== "0",
};
const rust = cfg.backend === "rust";
if (rust && cfg.mode === "dev") throw new Error("WQ_BACKEND=rust runs the release shape only");
const logs = resolve(root, "e2e-logs");
const opsFile = resolve(root, "e2e/ops.json");
const recordFile = resolve(logs, "ops-record.jsonl");
const skipFile = resolve(logs, "rust-skips.jsonl");
const reportFile = resolve(logs, "report.json");
const quote = (path) => `"${path}"`;
const noBaostock = resolve(root, "e2e/no-baostock");
env.PYTHONPATH = [noBaostock, env.PYTHONPATH].filter(Boolean).join(delimiter);
/** The bridge to wq, as WQ_SERVE_CMD is to `wequant serve`: on the App data directory its settings file names, as the
 * App has it once the user chose one, or (app null) on its default one; a fake App's settings file and own folders. */
const bridgeCmd = (app, port, settings, protectedDirs) => {
  if (app) writeFileSync(settings, JSON.stringify({ home: app }));
  return `node ${quote(resolve(root, "scripts/wq-bridge.mjs"))} --wq ${quote(cfg.wq)}${app ? ` --exports ${quote(app)}` : ""} --imports ${quote(resolve(sandbox, "uploads"))} --port ${port} --static ${quote(resolve(root, "dist"))} -- --settings ${quote(settings)}${protectedDirs.map((d) => ` --protected ${quote(d)}`).join("")}`;
};

/** cargo: where rustup puts it (CARGO_HOME, else ~/.cargo), which the PATH of a shell that is not a login shell may
 * lack; else whatever cargo the PATH has. */
function cargoBin() {
  const installed = resolve(env.CARGO_HOME ?? resolve(homedir(), ".cargo"), "bin", `cargo${process.platform === "win32" ? ".exe" : ""}`);
  return existsSync(installed) ? installed : "cargo";
}

/** The wq the run takes, built from the source as it is now: an older wq would answer for operations as they were. */
function buildWq() {
  const cargo = cargoBin();
  log(`$ ${cargo} build -p wq-cli  (WQ_BUILD_WQ=0 takes ${cfg.wq} as it is)`);
  const r = spawnSync(cargo, ["build", "-p", "wq-cli"], { cwd: repo, stdio: "inherit", env });
  if (r.error) throw new Error(`no cargo to build wq (${r.error.message}): install Rust, or build wq yourself and set WQ_BUILD_WQ=0 or WQ_WQ`);
  if (r.status !== 0) throw new Error(`cargo build -p wq-cli failed (${r.status})`);
}

/** The operations the Rust version computes, as `wq ops` lists them (every operation by name, with whether it is
 * ported). Without a wq binary, null: against Python the not-ported tests then skip, saying why; against the Rust
 * version the run stops. A wq that cannot list them stops the run either way. */
function portedOps() {
  if (!existsSync(cfg.wq)) {
    if (cfg.backend === "rust") throw new Error(`no wq at ${cfg.wq}: build it (cargo build -p wq-cli) or set WQ_WQ`);
    return null;
  }
  const r = spawnSync(cfg.wq, ["ops"], { encoding: "utf8" });
  let listed = null;
  try {
    listed = r.status === 0 ? JSON.parse(r.stdout) : null;
  } catch {
    // said below
  }
  if (!Array.isArray(listed)) throw new Error(`${cfg.wq} ops did not list the operations (exit ${r.status}): ${(r.stderr || r.stdout).trim().slice(0, 300)}; rebuild it (cargo build -p wq-cli) or set WQ_WQ`);
  const ported = listed.filter((o) => o.ported).map((o) => o.name);
  const routes = ["@download", "@upload", ...(ported.includes("jobs_show") ? ["@job_events"] : [])]; // the bridge's own, over them
  return [...ported, ...routes].sort();
}

/** Stops the run unless wq says that it cannot connect to BaoStock: only a released desktop app may. */
function checkNoRealServer() {
  const r = spawnSync(cfg.wq, ["source-check"], { encoding: "utf8" });
  if (r.status !== 0 || !/^\{"real_server":false\}\s*$/.test(r.stdout)) throw new Error(`the tests could reach BaoStock: ${cfg.wq} source-check said ${`${r.stdout}${r.stderr}`.trim().slice(0, 300) || r.error?.message} (exit ${r.status})`);
}

const readLines = (file) => (existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []);

/** The operations each passing test called, merged into e2e/ops.json: added to what the file lists for it, never taken
 * away, since a test may call an operation only some runs (a refetch, a race of two answers); tests not run keep their
 * entries. To list a test afresh, delete its entry before the run. */
function mergeRecorded() {
  const lines = readLines(recordFile);
  if (!lines.length) return;
  const all = existsSync(opsFile) ? JSON.parse(readFileSync(opsFile, "utf8")) : {};
  for (const { test, ops } of lines) all[test] = [...new Set([...(all[test] ?? []), ...ops])].sort();
  const sorted = Object.fromEntries(Object.keys(all).sort().map((k) => [k, all[k]]));
  writeFileSync(opsFile, `${JSON.stringify(sorted, null, 1)}\n`);
  log(`e2e/ops.json: ${lines.length} tests recorded, ${Object.keys(sorted).length} listed`);
}

/** The tests a run skipped, counted by file and reason (the reason test.skip gives), from Playwright's JSON report. */
function skipsByReason() {
  if (!existsSync(reportFile)) return [];
  const counts = new Map();
  const walk = (suite) => {
    for (const spec of suite.specs ?? [])
      for (const t of spec.tests ?? []) {
        if (t.status !== "skipped") continue;
        const reason = t.annotations?.find((a) => a.type === "skip")?.description || "(no reason given)";
        const key = `${spec.file}: ${reason}`;
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
    for (const child of suite.suites ?? []) walk(child);
  };
  for (const suite of JSON.parse(readFileSync(reportFile, "utf8")).suites ?? []) walk(suite);
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}

/** How the run against Python went, with every skip counted by reason: printed, and in the job summary on CI. */
function pythonSummary() {
  const stats = existsSync(reportFile) ? JSON.parse(readFileSync(reportFile, "utf8")).stats : null;
  const n = stats ? stats.expected + stats.unexpected + stats.flaky + stats.skipped : 0;
  const skips = skipsByReason();
  const lines = [
    "## e2e against Python",
    "",
    stats ? `Tests: ${n}. Passed ${stats.expected + stats.flaky}, failed ${stats.unexpected}; skipped ${stats.skipped}.` : "Tests: no report (Playwright did not finish).",
  ];
  if (skips.length) lines.push("", "Skipped, by file and reason:", ...skips.map(([key, k]) => `- ${k} × ${key}`));
  const text = lines.join("\n");
  console.log(`\n${text}\n`);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
}

/** How the run against the Rust version went: printed, and in the job summary on CI. */
function rustSummary(ported) {
  const stats = existsSync(reportFile) ? JSON.parse(readFileSync(reportFile, "utf8")).stats : null;
  const entries = readLines(skipFile);
  const skipped = entries.filter((e) => e.missing);
  const stale = entries.filter((e) => e.stale);
  const without = entries.filter((e) => e.without);
  const missed = new Map();
  for (const e of skipped) for (const op of e.missing) missed.set(op, (missed.get(op) ?? 0) + 1);
  const top = [...missed].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 12);
  const n = stats ? stats.expected + stats.unexpected + stats.flaky + stats.skipped : 0;
  const lines = [
    "## e2e against the Rust version",
    "",
    `Operations it computes (${ported.length}, from wq ops): ${ported.join(", ") || "none"}`,
    "",
    stats
      ? `Tests: ${n}. Passed ${stats.expected + stats.flaky}, failed ${stats.unexpected}; skipped ${stats.skipped}, of which ${skipped.length} for operations not in the Rust version yet.`
      : "Tests: no report (Playwright did not finish).",
    "",
    `Missed most (tests that need it): ${top.map(([op, k]) => `${op} ${k}`).join(" · ") || "none"}`,
  ];
  if (without.length) {
    const spared = new Map();
    for (const e of without) for (const op of e.without) spared.set(op, (spared.get(op) ?? 0) + 1);
    const ops = [...spared].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([op, k]) => `${op} ${k}`);
    lines.push("", `Run without operations they call and do not need (doesNotNeed; fs_list where folder_check answers in its place): ${without.length} tests; ${ops.join(" · ")}`);
  }
  // The other skips, as against Python (those for missing operations are counted above).
  const other = skipsByReason().filter(([key]) => !key.includes(": not in the Rust version yet: "));
  if (other.length) lines.push("", "Skipped for other reasons, by file and reason:", ...other.map(([key, k]) => `- ${k} × ${key}`));
  const listed = stale.filter((e) => e.listed);
  const unlisted = stale.filter((e) => !e.listed);
  const named = (es) => es.map((e) => `${e.test} (${e.stale.join(", ")})`).join("; ");
  if (listed.length) lines.push("", `Failed after an answer of not_ported, an operation e2e/ops.json does not list for them (refresh it: npm run e2e against Python): ${named(listed)}`);
  if (unlisted.length) lines.push("", `Failed after an answer of not_ported, not listed in e2e/ops.json (a new test, or one that runs against the Rust version only): ${named(unlisted)}`);
  const text = lines.join("\n");
  console.log(`\n${text}\n`);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
}
// Beside the demo home and named after it (another demo home gets its own), outside git; emptied on every run.
const sandbox = resolve(dirname(cfg.home), `${basename(cfg.home)}-sandbox`);
const settingsDir = resolve(sandbox, "settings");
const scratch = resolve(sandbox, "folders");
const settingsOf = (dir) => (process.platform === "win32" ? { APPDATA: dir } : { XDG_CONFIG_HOME: dir });
const isolated = settingsOf(settingsDir);
// A second serve on a folder without data, with settings of its own, for the first-run setup (release shape only).
const emptyHome = resolve(sandbox, "empty-home");
const emptySettings = resolve(sandbox, "settings-empty");
// Demo homes holding part of the stocks (S2.11 data scope), each with a serve and settings of its own (release shape
// only): made by the demo generator's --scope, for the Rust version exported to the App's format; a generator without it
// leaves them out and their tests skip.
const SCOPED = [
  { name: "layered", flag: "--scope layered", env: "WQ_LAYERED_URL" },
  { name: "csi300", flag: "--scope csi300", env: "WQ_CSI300_URL" },
];
const fillWith = (cmd, home, port) => cmd.replaceAll("{home}", home).replaceAll("{port}", port).replaceAll("{uv}", cfg.uv);
const fill = (cmd) => fillWith(cmd, cfg.home, cfg.apiPort);
const children = [];
/** One of SCOPED as the demo generator makes it, "" when it has no such data. */
function scopedHome(s) {
  if (cfg.mode === "dev" || !cfg.demo || env.WQ_DEMO_CMD) return "";
  const home = resolve(sandbox, `${s.name}-home`);
  log(`$ ${fillWith(cfg.demo, home, "")} ${s.flag}`);
  const made = spawnSync(`${fillWith(cfg.demo, home, "")} ${s.flag}`, { cwd: repo, shell: true, stdio: "ignore", env });
  if (made.status === 0) return home;
  log(`no ${s.name} demo home (the generator has no ${s.flag}): its tests skip`);
  return "";
}
const started = Date.now();
const log = (m) => console.log(`[e2e ${((Date.now() - started) / 1000).toFixed(1)}s] ${m}`);

function run(cmd, cwd) {
  log(`$ ${cmd}`);
  const r = spawnSync(cmd, { cwd, shell: true, stdio: "inherit", env });
  if (r.status !== 0) throw new Error(`failed (${r.status}): ${cmd}`);
}

/** Stops the run unless importing baostock, as a serve and its workers would, gives the stand-in's error. */
function checkNoBaostock() {
  const r = spawnSync(`${quote(cfg.uv)} run --frozen python -c "import baostock"`, { cwd: repo, shell: true, encoding: "utf8", env: { ...env, PYTHONIOENCODING: "utf-8" } });
  if (r.status === 0 || !r.stderr.includes("测试里不许连接 BaoStock")) throw new Error(`the tests could reach BaoStock: Python does not take baostock from ${noBaostock} (exit ${r.status}): ${r.stderr.trim().slice(-300)}`);
}

/** Background process; its output goes to e2e-logs/<name>.log, not the test report (Playwright empties test-results
 * when it starts, so the logs live beside it; CI uploads the folder when a run fails).
 * Windows: not detached. A detached shell has no console, so the programs it starts (uv, python, node) get consoles
 * of their own and write there, leaving the log empty; stopAll ends the tree with taskkill /T anyway. Python writes
 * through (PYTHONUNBUFFERED): taskkill /F gives it no chance to flush, which would lose the access log. */
function start(name, cmd, cwd, extra = {}) {
  log(`& ${cmd}  (log: e2e-logs/${name}.log)`);
  mkdirSync(resolve(root, "e2e-logs"), { recursive: true });
  const out = openSync(resolve(root, `e2e-logs/${name}.log`), "w");
  const windows = process.platform === "win32";
  const child = spawn(cmd, { cwd, shell: true, stdio: ["ignore", out, out], env: { ...env, PYTHONUNBUFFERED: "1", ...extra }, detached: !windows, windowsHide: true });
  children.push(child);
  return child;
}

async function waitFor(url, ms = 60_000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    try {
      const r = await fetch(url);
      if (r.status < 500) return;
    } catch {
      // not up yet
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`timed out waiting for ${url}`);
}

function stopAll() {
  for (const c of children) {
    try {
      // Windows has no process groups: taskkill stops the shell and everything it started.
      if (process.platform === "win32") spawnSync("taskkill", ["/pid", String(c.pid), "/T", "/F"], { stdio: "ignore" });
      else process.kill(-c.pid, "SIGTERM");
    } catch {
      // already gone
    }
  }
}
process.on("SIGINT", () => {
  stopAll();
  process.exit(130);
});

let code = 1;
const scopedUrls = {};
try {
  run("npm run build --silent -- --logLevel warn", root);
  if (cfg.demo) {
    // The generator wants a new directory; the demo home is disposable test data outside git.
    rmSync(cfg.home, { recursive: true, force: true });
    run(fill(cfg.demo), repo);
  }
  rmSync(sandbox, { recursive: true, force: true });
  mkdirSync(settingsDir, { recursive: true });
  mkdirSync(scratch, { recursive: true });
  for (const f of [recordFile, skipFile, reportFile]) rmSync(f, { force: true });
  mkdirSync(logs, { recursive: true });
  if (cfg.buildWq) buildWq();
  else if (rust) log(`wq taken as it is: ${cfg.wq} (${env.WQ_WQ ? "WQ_WQ" : "WQ_BUILD_WQ=0"})`);
  const ported = portedOps();
  let empty = "";
  let emptyFolder = emptyHome; // the data folder in use there
  const rustEnv = {};
  if (!ported) log(`no wq at ${cfg.wq}: the tests of not-ported operations skip (cargo build -p wq-cli to run them)`);
  if (rust) {
    checkNoRealServer();
    const app = resolve(sandbox, "app-home");
    run(`${quote(cfg.wq)} demo ${quote(app)}`, repo);
    const fresh = resolve(sandbox, "app-fresh"); // as made: a test that changes the data takes a copy of its own
    cpSync(app, fresh, { recursive: true });
    // The App's own folders (program, settings): refused as data roots with what is inside them.
    const own = ["app-program", "app-config"].map((d) => resolve(sandbox, d));
    for (const d of own) mkdirSync(d, { recursive: true });
    const userHome = resolve(sandbox, "user-home");
    mkdirSync(userHome, { recursive: true });
    emptyFolder = resolve(userHome, "WeQuant"); // the App's default one, not made yet
    mkdirSync(emptySettings, { recursive: true });
    const settingsFile = resolve(sandbox, "app-settings.json");
    const emptySettingsFile = resolve(sandbox, "app-settings-empty.json");
    cfg.serve = bridgeCmd(app, cfg.apiPort, settingsFile, own);
    const chosen = { ...isolated, WEQUANT_HOME: "" }; // which would go before the settings
    start("bridge", cfg.serve, root, chosen);
    const emptyPort = await freePort();
    const home = { HOME: userHome, USERPROFILE: userHome, WEQUANT_HOME: "" };
    start("bridge-empty", bridgeCmd(null, emptyPort, emptySettingsFile, own), root, { ...settingsOf(emptySettings), ...home });
    empty = `http://127.0.0.1:${emptyPort}/`;
    Object.assign(rustEnv, { WQ_UV: cfg.uv, WQ_RUST_WQ: cfg.wq, WQ_RUST_APP_HOME: app, WQ_RUST_APP_FRESH: fresh, WQ_RUST_USER_HOME: userHome, WQ_RUST_SETTINGS_EMPTY: emptySettingsFile, WQ_RUST_PROTECTED: own.join(delimiter) });
    for (const s of SCOPED) {
      if (s.name === "layered") continue; // no operation of the App makes such data: its test skips
      const home = resolve(sandbox, `${s.name}-app`);
      run(`${quote(cfg.wq)} demo ${quote(home)} ${s.flag}`, repo);
      const port = await freePort();
      start(`bridge-${s.name}`, bridgeCmd(home, port, resolve(sandbox, `app-settings-${s.name}.json`), own), root, chosen);
      scopedUrls[s.env] = `http://127.0.0.1:${port}/`;
    }
    await waitFor(`http://127.0.0.1:${cfg.apiPort}/`);
    await waitFor(empty);
    for (const url of Object.values(scopedUrls)) await waitFor(url);
    log(`rust: ${ported.length} operations ported (wq ops): ${ported.join(", ")}`);
  } else if (cfg.serve) {
    checkNoBaostock();
    start("serve", fill(cfg.serve), repo, isolated);
    if (cfg.mode !== "dev") {
      mkdirSync(emptyHome, { recursive: true });
      mkdirSync(emptySettings, { recursive: true });
      const emptyPort = await freePort();
      start("serve-empty", fillWith(cfg.serve, emptyHome, emptyPort), repo, settingsOf(emptySettings));
      empty = `http://127.0.0.1:${emptyPort}/`;
    }
    for (const s of SCOPED) {
      const home = scopedHome(s);
      if (!home) continue;
      const settings = resolve(sandbox, `settings-${s.name}`);
      mkdirSync(settings, { recursive: true });
      const port = await freePort();
      start(`serve-${s.name}`, fillWith(cfg.serve, home, port), repo, settingsOf(settings));
      scopedUrls[s.env] = `http://127.0.0.1:${port}/`;
    }
    await waitFor(`http://127.0.0.1:${cfg.apiPort}/`);
    if (empty) await waitFor(empty);
    for (const url of Object.values(scopedUrls)) await waitFor(url);
  }
  let web = `http://127.0.0.1:${cfg.apiPort}/`;
  if (!cfg.serve || cfg.mode === "dev") {
    start("preview", `npx vite preview --strictPort --port ${cfg.webPort}`, root, cfg.serve ? { WQ_API_PORT: cfg.apiPort } : { WQ_API_PORT: "" });
    web = `http://127.0.0.1:${cfg.webPort}/`;
  }
  await waitFor(web);
  // The same build with no backend behind it, for the "backend not running" test.
  const noApiPort = await freePort();
  start("preview-noapi", `npx vite preview --strictPort --port ${noApiPort}`, root, { WQ_API_PORT: "" });
  const noApi = `http://127.0.0.1:${noApiPort}/`;
  await waitFor(noApi);
  log(`testing ${web} (${cfg.serve ? cfg.mode : "smoke"})`);
  const args = process.argv.slice(2).join(" ");
  const r = spawnSync(`npx playwright test --reporter=list,json ${args}`, {
    cwd: root,
    shell: true,
    stdio: "inherit",
    env: {
      ...env,
      WQ_WEB_URL: web, WQ_API_PORT: cfg.apiPort, WQ_API: cfg.serve ? "1" : "", WQ_NOAPI_URL: noApi, WQ_E2E_MODE: cfg.serve ? cfg.mode : "smoke",
      WQ_DEMO_HOME: cfg.home, WQ_SERVE_CMD: rust ? cfg.serve : fill(cfg.serve), WQ_E2E_SCRATCH: scratch, WQ_EMPTY_URL: empty, WQ_EMPTY_HOME: empty ? emptyFolder : "", ...scopedUrls,
      // A serve of another command (a packaged one takes no PYTHONPATH) is not known to be kept from BaoStock.
      WQ_NO_BAOSTOCK: !rust && cfg.serve && !env.WQ_SERVE_CMD ? "1" : "",
      WQ_BACKEND: cfg.backend, PLAYWRIGHT_JSON_OUTPUT_NAME: reportFile, ...(ported ? { WQ_PORTED: ported.join(",") } : {}),
      ...(rust ? { WQ_SKIP_LOG: skipFile, ...rustEnv } : cfg.serve ? { WQ_OPS_RECORD: recordFile } : {}),
    },
  });
  code = r.status ?? 1;
  if (rust) rustSummary(ported);
  else {
    mergeRecorded();
    pythonSummary();
  }
} catch (e) {
  console.error(String(e));
} finally {
  stopAll();
  log(`done, exit ${code}`);
  process.exit(code);
}
