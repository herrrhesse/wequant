// `npm run e2e`: builds the pages and wq, makes demo data (`wq demo`), answers the pages from it
// (scripts/wq-bridge.mjs, over `wq serve-stdin`), runs Playwright, then stops everything. What follows goes to
// Playwright: `npm run e2e -- data.spec.ts`. Settings, from the environment or frontend/.env.e2e.local (KEY=VALUE lines):
//   WQ_E2E_DIR      where the run's folder, e2e-sandbox, is made (default: ../../wequant_frontend_dev, outside git)
//   WQ_WQ           a wq of your own                           (default: wq in the debug folder of $CARGO_TARGET_DIR,
//                                                              else of ../target, which the run builds first)
//   WQ_BUILD_WQ     0: takes that wq as it is                  (CI builds it in a step of its own)
//   WEQUANT_TOKEN   the API token every bridge takes and Playwright sends (default: a new random one)
// Each bridge is a fake App: a settings file of its own and two folders of the App's own (--settings, --protected), all
// in e2e-sandbox, which every run makes anew. One has the demo data; one names no data root, for the first-run setup,
// so wq finds it as the App does, in a home folder of the sandbox (HOME, USERPROFILE), never the user's own; one has
// the stocks of 沪深300 alone.
// No run reaches BaoStock: it stops unless wq says that it cannot connect (`wq source-check`). The tests that really
// build or update ask `wq fake-baostock`, on this computer (e2e/ownApp.ts).
import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { appendFileSync, cpSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { delimiter, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repo = resolve(root, "..");
const windows = process.platform === "win32";
const exe = windows ? ".exe" : "";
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
env.WEQUANT_TOKEN ||= randomBytes(24).toString("base64url"); // every bridge and Playwright inherit it
const wq = env.WQ_WQ ? resolve(root, env.WQ_WQ) : resolve(repo, env.CARGO_TARGET_DIR ?? "target", "debug", `wq${exe}`);
const sandbox = resolve(root, env.WQ_E2E_DIR ?? "../../wequant_frontend_dev", "e2e-sandbox");
const at = (...names) => resolve(sandbox, ...names);
const logs = resolve(root, "e2e-logs");
const reportFile = resolve(logs, "report.json");

const started = Date.now();
const log = (m) => console.log(`[e2e ${((Date.now() - started) / 1000).toFixed(1)}s] ${m}`);
const quote = (path) => `"${path}"`;

function run(cmd, cwd) {
  log(`$ ${cmd}`);
  const r = spawnSync(cmd, { cwd, shell: true, stdio: "inherit", env });
  if (r.status !== 0) throw new Error(`failed (${r.status}): ${cmd}`);
}

const given = new Set();
/** A port nothing listens on now, never one given before in this run: the server it was given to may not listen yet, and
 * the system may offer it again. */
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

/** The wq the run takes, built from the source as it is now unless it is someone's own: an older one would answer for
 * operations as they were. cargo is where rustup puts it, which the PATH of a shell that is not a login shell may lack;
 * else whatever cargo the PATH has. */
function buildWq() {
  if (env.WQ_WQ || env.WQ_BUILD_WQ === "0") return log(`wq taken as it is: ${wq}`);
  const installed = resolve(env.CARGO_HOME ?? resolve(homedir(), ".cargo"), "bin", `cargo${exe}`);
  run(`${quote(existsSync(installed) ? installed : "cargo")} build --locked -p wq-cli`, repo);
}

/** What `wq` answers. */
function ask(...args) {
  const r = spawnSync(wq, args, { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`${wq} ${args.join(" ")} (exit ${r.status}): ${r.error?.message ?? (r.stderr || r.stdout).trim().slice(0, 300)}`);
  return JSON.parse(r.stdout);
}

const children = [];
/** Background process; its output goes to e2e-logs/<name>.log, not the test report (Playwright empties test-results
 * when it starts, so the logs live beside it; CI uploads the folder when a run fails).
 * Windows: not detached. A detached shell has no console, so the programs it starts get consoles of their own and write
 * there, leaving the log empty; stopAll ends the tree with taskkill /T anyway. */
function start(name, cmd, extra = {}) {
  log(`& ${cmd}  (log: e2e-logs/${name}.log)`);
  const out = openSync(resolve(logs, `${name}.log`), "w");
  children.push(spawn(cmd, { cwd: root, shell: true, stdio: ["ignore", out, out], env: { ...env, ...extra }, detached: !windows, windowsHide: true }));
}

function stopAll() {
  for (const c of children) {
    try {
      // Windows has no process groups: taskkill stops the shell and everything it started.
      if (windows) spawnSync("taskkill", ["/pid", String(c.pid), "/T", "/F"], { stdio: "ignore" });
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

/** Opens a fake App on this data folder, or (null) on none: its address. */
async function openApp(name, data, own, extra = {}) {
  const settings = at(`${name}-settings.json`);
  if (data) writeFileSync(settings, JSON.stringify({ home: data }));
  const port = await freePort();
  const args = ["--wq", quote(wq), ...(data ? ["--exports", quote(data)] : []), "--imports", quote(at("uploads")), "--port", port, "--static", quote(resolve(root, "dist"))];
  // No WEQUANT_HOME: it would go before the settings.
  start(name, `node ${quote(resolve(root, "scripts/wq-bridge.mjs"))} ${args.join(" ")} -- --settings ${quote(settings)}${own.map((d) => ` --protected ${quote(d)}`).join("")}`, { WEQUANT_HOME: "", ...extra });
  const url = `http://127.0.0.1:${port}/`;
  await waitFor(url);
  return { url, settings };
}

/** How the run went, with every skip counted by file and reason: printed, and in the job summary on CI. */
function summary() {
  if (!existsSync(reportFile)) return log("no report: Playwright did not finish");
  const { stats, suites } = JSON.parse(readFileSync(reportFile, "utf8"));
  const skips = new Map();
  const walk = (suite) => {
    for (const spec of suite.specs ?? [])
      for (const t of spec.tests ?? []) {
        if (t.status !== "skipped") continue;
        const key = `${spec.file}: ${t.annotations?.find((a) => a.type === "skip")?.description || "(no reason given)"}`;
        skips.set(key, (skips.get(key) ?? 0) + 1);
      }
    for (const child of suite.suites ?? []) walk(child);
  };
  for (const suite of suites ?? []) walk(suite);
  const passed = stats.expected + stats.flaky;
  const lines = ["## e2e", "", `Tests: ${passed + stats.unexpected + stats.skipped}. Passed ${passed}, failed ${stats.unexpected}, skipped ${stats.skipped}.`, "", ...[...skips].map(([key, n]) => `- ${n} × ${key}`)];
  const text = lines.join("\n");
  console.log(`\n${text}\n`);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
}

let code = 1;
try {
  run("npm run build --silent -- --logLevel warn", root);
  buildWq();
  if (ask("source-check").real_server !== false) throw new Error(`the tests could reach BaoStock: ${wq} source-check does not say that it cannot`);
  const ported = ask("ops").filter((o) => o.ported).map((o) => o.name);

  rmSync(sandbox, { recursive: true, force: true });
  for (const d of ["folders", "app-program", "app-config", "user-home", "user-settings"]) mkdirSync(at(d), { recursive: true });
  mkdirSync(logs, { recursive: true });
  rmSync(reportFile, { force: true });
  run(`${quote(wq)} demo ${quote(at("app-home"))}`, repo);
  run(`${quote(wq)} demo ${quote(at("csi300-home"))} --scope csi300`, repo);
  cpSync(at("app-home"), at("app-fresh"), { recursive: true }); // as made: a test that changes the data takes a copy

  const own = [at("app-program"), at("app-config")]; // refused as data roots, with what is inside them
  const app = await openApp("app", at("app-home"), own);
  const csi300 = await openApp("csi300", at("csi300-home"), own);
  const userHome = at("user-home");
  const empty = await openApp("empty", null, own, { HOME: userHome, USERPROFILE: userHome, [windows ? "APPDATA" : "XDG_CONFIG_HOME"]: at("user-settings") });
  // The same build with no backend behind it, for the "backend not running" test.
  const noApiPort = await freePort();
  start("no-api", `npx vite preview --strictPort --port ${noApiPort}`, { WQ_API_PORT: "" });
  const noApi = `http://127.0.0.1:${noApiPort}/`;
  await waitFor(noApi);

  log(`testing ${app.url}`);
  const r = spawnSync(`npx playwright test --reporter=list,json ${process.argv.slice(2).join(" ")}`, {
    cwd: root,
    shell: true,
    stdio: "inherit",
    env: {
      ...env,
      PLAYWRIGHT_JSON_OUTPUT_NAME: reportFile,
      WQ_PORTED: ported.join(","),
      WQ_WEB_URL: app.url,
      WQ_EMPTY_URL: empty.url,
      WQ_CSI300_URL: csi300.url,
      WQ_NOAPI_URL: noApi,
      WQ_RUST_WQ: wq,
      WQ_RUST_APP_HOME: at("app-home"),
      WQ_RUST_APP_FRESH: at("app-fresh"),
      WQ_RUST_USER_HOME: userHome,
      WQ_RUST_SETTINGS_EMPTY: empty.settings,
      WQ_RUST_PROTECTED: own.join(delimiter),
      WQ_EMPTY_HOME: resolve(userHome, "WeQuant"), // the App's default data folder, not made yet
      WQ_E2E_SCRATCH: at("folders"),
    },
  });
  code = r.status ?? 1;
  summary();
} catch (e) {
  console.error(String(e));
} finally {
  stopAll();
  log(`done, exit ${code}`);
  process.exit(code);
}
