// The API token (P0). Playwright adds no token here: the page reads it from GET /api/token itself and sends it with
// every request, the event stream and the download link carry it in their URL, and a token the server refuses (the
// page held a wrong one, or the server restarted with a new one) is read again without reloading the page.
import type { APIResponse, Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

const TOKEN = process.env.WEQUANT_TOKEN ?? "";
test.skip(!withApi || !TOKEN, "needs the serves npm run e2e starts with WEQUANT_TOKEN");
test.describe.configure({ mode: "serial" });
// Chrome logs each refused request (403) as a console error; refusals are what these tests make on purpose.
test.use({ extraHTTPHeaders: {}, allowConsole: [/status of 403/] });

const spec = {
  pool: { index: "000300.SH", exclude_st: true },
  filters: [],
  factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }],
  top_n: 3,
};
const refusal = (code: string) => ({ exit: 2, name: "USAGE", message: code, detail: [{ code, message: code, loc: [], path: [], position: null, hint: null }], complete: true });
const code = async (r: APIResponse) => [r.status(), (await r.json()).detail[0].code];
const dataLoaded = (page: Page) => expect(page.getByRole("region", { name: "存储位置" })).toContainText("交易日历");

/** From now on the server acts as restarted with the token next: GET /api/token answers next, a request carrying next
 * reaches the real server with the real token in its header (which the server reads before ?token=), and any other API
 * request is refused as wrong_token. The URLs it sees, in order. */
async function restart(page: Page, next: string): Promise<string[]> {
  const seen: string[] = [];
  await page.route("**/api/**", (route) => {
    const request = route.request();
    const url = new URL(request.url());
    seen.push(request.url());
    if (url.pathname.endsWith("/api/token")) return route.fulfill({ json: { token: next } });
    const given = request.headers()["x-wequant-token"] ?? url.searchParams.get("token");
    if (given !== next) return route.fulfill({ status: 403, json: refusal("wrong_token") });
    return route.continue({ headers: { ...request.headers(), "x-wequant-token": TOKEN } });
  });
  return seen;
}

/** Statuses of the job event streams the page opens, with the token in their URL. */
function streams(page: Page): number[] {
  const seen: number[] = [];
  page.on("response", (r) => {
    if (/\/api\/jobs\/\d+\/events\?token=/.test(r.url())) seen.push(r.status());
  });
  return seen;
}

/** Run the strategy id as a background job from the backtest page, until its run opens. */
async function backtest(page: Page, id: string) {
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(id);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 90_000 });
}

let saved = "";
let exported = { name: "", buffer: Buffer.alloc(0) };

test("a request without the token, with a wrong one, or a write that is not JSON is refused", doesNotNeed("@upload"), async ({ request }) => {
  expect(await code(await request.post("api/labels", { data: {} }))).toEqual([403, "wrong_token"]);
  expect(await code(await request.post("api/labels", { data: {}, headers: { "X-WeQuant-Token": "wrong" } }))).toEqual([403, "wrong_token"]);
  const text = { "X-WeQuant-Token": TOKEN, "Content-Type": "text/plain" };
  expect(await code(await request.post("api/labels", { data: "{}", headers: text }))).toEqual([415, "wrong_content_type"]);
  expect(await code(await request.put("api/imports/x.wqrun", { data: Buffer.from("x") }))).toEqual([403, "wrong_token"]);
  expect((await request.get("api/token")).headers()["access-control-allow-origin"]).toBeUndefined();
});

test("the page finds the token itself: data loads, a backtest follows its job's events, a run exports and imports", async ({ page, request }) => {
  const opened = streams(page);
  await page.goto("#/data");
  await dataLoaded(page);
  const headers = { "X-WeQuant-Token": TOKEN };
  saved = (await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-token-${Date.now()}` }, headers })).json()).id;
  await backtest(page, saved);
  expect(opened).toContain(200);

  const list = page.getByRole("region", { name: "运行记录" });
  const download = page.waitForEvent("download");
  await list.locator("tbody tr").first().getByRole("button", { name: "导出" }).click();
  const name = (await download).suggestedFilename();
  expect(name).toMatch(/\.wqrun$/);
  exported = { name, buffer: (await import("node:fs")).readFileSync(await (await download).path()) };
  const upload = page.waitForResponse((r) => r.url().includes("/api/imports/") && r.request().method() === "PUT");
  await page.locator('input[type=file][accept=".wqrun"]').setInputFiles({ ...exported, mimeType: "application/octet-stream" });
  expect((await upload).status()).toBe(200);
  await expect(list.getByRole("status")).toBeVisible();
});

test("a wrong token the page holds is read again, without a reload", async ({ page }) => {
  let reads = 0;
  await page.route("**/api/token", (route) => (++reads === 1 ? route.fulfill({ json: { token: "corrupted" } }) : route.continue()));
  await page.goto("#/data");
  await dataLoaded(page);
  expect(reads).toBe(2);
});

test("after the server restarts with a new token the page carries on without a reload: data, a job's events, an export and an import", async ({ page }) => {
  await page.goto("#/data");
  await dataLoaded(page);
  await page.evaluate(() => Object.assign(window, { stayed: true }));
  const seen = await restart(page, "restarted");
  const opened = streams(page);
  await page.getByRole("navigation", { name: "主导航" }).getByRole("link", { name: "回测" }).click();
  await backtest(page, saved);
  expect(opened).toContain(200);
  // The link carries the token read after the restart. Chrome sends a download past the routes, so the real server
  // refuses this simulated token; the file itself was checked in the test before.
  const download = page.waitForEvent("download");
  await page.getByRole("region", { name: "运行记录" }).locator("tbody tr").first().getByRole("button", { name: "导出" }).click();
  expect(new URL((await download).url()).searchParams.get("token")).toBe("restarted");
  expect(seen.some((u) => u.includes("/api/runs_export"))).toBe(true);
  await restart(page, "restarted-again"); // the upload is the first request to meet the new token
  const upload = page.waitForResponse((r) => r.url().includes("/api/imports/") && r.request().method() === "PUT" && r.status() === 200);
  await page.locator('input[type=file][accept=".wqrun"]').setInputFiles({ ...exported, mimeType: "application/octet-stream" });
  await upload;
  expect(await page.evaluate(() => (window as unknown as { stayed?: boolean }).stayed)).toBe(true);
});
