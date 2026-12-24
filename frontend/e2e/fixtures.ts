// Every e2e test fails when the browser console logged an error (F7 rule 6). Tests that need the API are skipped
// when `npm run e2e` runs without a backend (WQ_API unset).
//
// The operations each test calls (e2e/ops.json): a run against Python (`npm run e2e`) records, for every test that
// passes, the operations it called, the page's and its own (WQ_OPS_RECORD; scripts/e2e.mjs merges them into the
// file), and the kind of each job it really started, which is the name of the operation the job runs: not of a job the
// test answers itself. A run against the Rust version (WQ_BACKEND=rust) skips a test that calls an operation the Rust
// version does not compute yet (WQ_PORTED lists those it does), saying which, and logs it for the run's summary
// (WQ_SKIP_LOG). A test the file does not list yet runs; one that fails after an answer of not_ported is logged as the
// file being out of date: nothing is skipped quietly. A test that holds without the answer of an operation it calls says so
// (doesNotNeed, notNeeded.ts) and is not skipped for it; nor is one for an operation the page has another way for there
// (otherwise, notNeeded.ts). A test about failing operations themselves
// (everythingNotPorted) is never skipped: against Python, every operation the Rust version does not compute answers
// not_ported as it would there.
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { expect, test as base, type APIRequestContext, type APIResponse, type BrowserContext, type Response, type TestInfo } from "@playwright/test";
import { notNeeded, otherwise, unexplained, type Logged } from "./notNeeded";

const RECORD = process.env.WQ_OPS_RECORD ?? "";
const RUST = process.env.WQ_BACKEND === "rust";
const SKIP_LOG = process.env.WQ_SKIP_LOG ?? "";
/** The operations the Rust version computes (scripts/e2e.mjs reads them from wq). */
export const PORTED = new Set((process.env.WQ_PORTED ?? "").split(",").filter(Boolean));
/** Whether the run knows which operations the Rust version computes (`wq ops`; npm run e2e passes them). */
export const PORTED_KNOWN = process.env.WQ_PORTED !== undefined;
const MANIFEST = new URL("./ops.json", import.meta.url);
const manifest: Record<string, string[]> = RUST && existsSync(MANIFEST) ? JSON.parse(readFileSync(MANIFEST, "utf8")) : {};
const NOT_PORTED_HINT = "桌面版还没有这个功能，请先用 Python 版（wequant）";
/** The page with no backend behind it (backend-down tests): what it asks for reaches no backend, so is no operation. */
const NO_API = process.env.WQ_NOAPI_URL ? new URL(process.env.WQ_NOAPI_URL).host : "";

/** The operation of a request to the API: its name, @job_events / @download / @upload for the routes that are not
 * operations; null for anything else (the pages, /api/token). */
export function operationOf(url: string, method: string): string | null {
  const { host, pathname: path } = new URL(url, "http://x");
  if (NO_API && host === NO_API) return null;
  if (!path.startsWith("/api/") || path === "/api/token") return null;
  if (/^\/api\/jobs\/[^/]+\/events$/.test(path)) return "@job_events";
  if (path.startsWith("/api/exports/")) return "@download";
  if (path.startsWith("/api/imports/")) return "@upload";
  const name = /^\/api\/([a-z][a-z0-9_]*)$/.exec(path)?.[1];
  return name && method === "POST" ? name : null;
}

/** What the running test called, which answers were not_ported (the Rust bridge marks them), and how many of those each
 * operation gave the page (Chrome logs an error for each). */
const seen = { ops: new Set<string>(), notPorted: new Set<string>(), toPage: new Map<string, number>() };

/** Notes an answer: the operation it is of, and that one again when it was not_ported (marked: the bridge's header,
 * which gives a route beside the operations by its method and path). */
function note(op: string | null, marked: string | undefined): string | undefined {
  if (op) seen.ops.add(op);
  const notPorted = marked && (op ?? marked);
  if (notPorted) seen.notPorted.add(notPorted);
  return notPorted;
}

/** The operations a test may see answer not_ported: those it does not need, and those the page has another way for. */
const allowed = (testInfo: TestInfo): string[] =>
  RUST ? [...notNeeded(testInfo.annotations, PORTED), ...otherwise(manifest[testInfo.titlePath.join(" › ")] ?? [], PORTED)] : [];

/** The operation a jobs_start runs, if a server answered: an answer a test makes up (route.fulfill) has no date. */
function started(op: string | null, request: unknown, headers: Record<string, string>): string | null {
  const kind = op === "jobs_start" && "date" in headers ? (request as { kind?: unknown } | null)?.kind : null;
  return typeof kind === "string" ? kind : null;
}

type Send = (url: string, options?: { method?: string; data?: unknown }) => Promise<APIResponse>;

/** Calls a test makes itself (request, page.request) fire no browser events: they are seen here. */
function watch(api: APIRequestContext) {
  const marked = api as APIRequestContext & { __watched?: boolean };
  if (marked.__watched) return;
  marked.__watched = true;
  for (const [method, verb] of [["get", "GET"], ["post", "POST"], ["put", "PUT"], ["fetch", ""]] as const) {
    const original = (api[method] as Send).bind(api);
    (api as unknown as Record<string, Send>)[method] = async (url, options) => {
      const response = await original(url, options);
      const op = operationOf(response.url(), verb || options?.method || "GET");
      const kind = started(op, options?.data, response.headers());
      if (kind) seen.ops.add(kind);
      note(op, response.headers()["x-wq-not-ported"]);
      return response;
    };
  }
}

function watchContext(context: BrowserContext) {
  context.on("response", (r: Response) => {
    const op = operationOf(r.url(), r.request().method());
    const kind = op === "jobs_start" ? started(op, r.request().postDataJSON(), r.headers()) : null;
    if (kind) seen.ops.add(kind);
    const notPorted = note(op, r.headers()["x-wq-not-ported"]);
    if (notPorted) seen.toPage.set(notPorted, (seen.toPage.get(notPorted) ?? 0) + 1);
  });
  watch(context.request);
}

function log(entry: object) {
  if (SKIP_LOG) appendFileSync(SKIP_LOG, `${JSON.stringify(entry)}\n`);
}

export const test = base.extend<{ allowConsole: RegExp[]; consoleErrors: Logged[]; quietRoutes: void; everythingNotPorted: boolean; operations: void }>({
  everythingNotPorted: [false, { option: true }],
  // Skip (Rust) or record (Python); the stand-in for the Rust version's answers.
  operations: [
    async ({ context, everythingNotPorted }, use, testInfo) => {
      seen.ops.clear();
      seen.notPorted.clear();
      seen.toPage.clear();
      const key = testInfo.titlePath.join(" › ");
      const spared = allowed(testInfo);
      if (RUST && !everythingNotPorted) {
        const missing = (manifest[key] ?? []).filter((op) => !PORTED.has(op) && !spared.includes(op));
        if (missing.length) {
          log({ test: key, missing });
          testInfo.skip(true, `not in the Rust version yet: ${missing.join(", ")}`);
        }
        if (spared.length) log({ test: key, without: spared });
      }
      if (everythingNotPorted && !RUST) {
        await context.route("**/api/**", async (route) => {
          const request = route.request();
          const op = operationOf(request.url(), request.method());
          // The desktop app's own operation, which the page asks once fs_list is not ported: Python has none.
          if (op === "folder_check") return route.fulfill({ json: { path: request.postDataJSON().path, kind: "app_data", why: null, free_bytes: null, data_bytes: null, has_dirs: true } });
          if (op === null || PORTED.has(op)) return route.fallback();
          const message = `operation ${op} is not in the Rust version yet`;
          const detail = { code: "not_ported", message, loc: [], path: null, position: null, hint: NOT_PORTED_HINT };
          await route.fulfill({ status: 422, headers: { "x-wq-not-ported": op }, json: { name: "USAGE", exit: 2, message, detail: [detail], complete: true } });
        });
      }
      // A route of no use, there from the start. A context's first route turns Playwright's interception on, and it then
      // passes on no answer to what the page was asking at that moment, though Chrome logs its 422: counted, that would
      // be an error nobody explains (fixtures.spec.ts).
      await context.route("**/api/-", (route) => route.fallback());
      watchContext(context);
      await use();
      if (RECORD && !RUST && !everythingNotPorted && testInfo.status === "passed") appendFileSync(RECORD, `${JSON.stringify({ test: key, ops: [...seen.ops].sort() })}\n`);
      // A test that failed after an answer of not_ported: e2e/ops.json does not list that operation for it (yet).
      const others = [...seen.notPorted].filter((op) => !spared.includes(op)).sort();
      if (RUST && !everythingNotPorted && others.length && (testInfo.status !== testInfo.expectedStatus || spared.length))
        log({ test: key, stale: others, listed: key in manifest });
      if (spared.length) expect(others, "operations that answered not_ported, which the test does not say it can do without").toEqual([]);
    },
    { auto: true },
  ],
  request: async ({ request }, use) => {
    watch(request);
    await use(request);
  },
  // A replayed route can still be waiting for the real answer when a test ends and its page closes: those late
  // handlers are dropped quietly instead of failing the test that has already passed or failed on its own.
  quietRoutes: [
    async ({ page }, use) => {
      await use();
      await page.unrouteAll({ behavior: "ignoreErrors" });
    },
    { auto: true },
  ],
  // Nothing is allowed by default: a page sends nothing the backend refuses. A test that sends an invalid strategy on
  // purpose allows the 422 Chrome logs for it (the page locates it on the controls); the backend-down test allows the
  // 404 of /api.
  allowConsole: [[], { option: true }],
  consoleErrors: [
    async ({ page, allowConsole }, use, testInfo) => {
      const errors: Logged[] = [];
      const ignored = (text: string) => allowConsole.some((re) => re.test(text));
      page.on("console", (m) => {
        if (m.type() === "error" && !ignored(m.text())) errors.push({ text: m.text(), op: operationOf(m.location().url, "POST") });
      });
      page.on("pageerror", (e) => errors.push({ text: String(e), op: null }));
      await use(errors);
      expect(unexplained(errors, seen.toPage, allowed(testInfo)), "browser console errors").toEqual([]);
    },
    { auto: true },
  ],
});

export const withApi = !!process.env.WQ_API;
/** The run is against the Rust version (scripts/e2e.mjs, WQ_BACKEND=rust). */
export const rust = RUST;

export { expect };
