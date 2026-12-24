// 扩大数据范围 on the data page: what it says of the disk before it starts, and what is said once it is done or refused. The
// estimates, the jobs and the room on the disk are answered in the browser, so the tests hold against both versions; only
// the desktop app's backend says how much a widening takes, and has more to say of what it did.
import type { Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { type Job, refusal, replay, unreadable, UNREADABLE } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const GB = 1024 ** 3;
const card = (page: Page) => page.getByRole("region", { name: "数据范围" });
const choices = (page: Page) => card(page).getByRole("group", { name: "要补进来的股票" });
const cost = (page: Page) => card(page).getByRole("status", { name: "扩大范围的预计耗时" });
const start = (page: Page) => card(page).getByRole("button", { name: "开始扩大" });
const said = (page: Page) => card(page).getByRole("note", { name: "这次扩大的说明" });
const DONE = "数据范围已经扩大，所有页面已经换成新的数据。";

interface Given {
  /** What the disk still holds. */
  free?: number;
  /** Of every widening's estimate: the App's bytes, how many stocks, and whether the data holds them all. */
  bytes?: number;
  stocks?: number;
  covered?: boolean;
  seconds?: number;
  /** The data has a wider layer that does not reach back to its first day. */
  layered?: boolean;
  /** What a widening that is done came to; days: of each version it made. */
  result?: { days: readonly number[]; text?: string };
}

/** The data page of 沪深300 since 2023, where the widening can be chosen; given may be changed as the test goes. */
async function open(page: Page, given: Given = {}) {
  await page.route("**/api/data_status", async (r) => {
    const status = await (await r.fetch()).json();
    const layer = { all: false, indexes: ["000300.SH"], stocks: [], label: "沪深300", since: "2023-01-02" };
    const wider = { all: false, indexes: ["000300.SH", "000905.SH"], stocks: [], label: "沪深300 + 中证500", since: "2024-01-02" };
    await r.fulfill({ json: { ...status, scope: { ...status.scope, first_date: "2023-01-02", layers: given.layered ? [wider, layer] : [layer] } } });
  });
  // The data folder's room: folder_check has it in the App, fs_list in Python.
  for (const op of ["folder_check", "fs_list"])
    await page.route(`**/api/${op}`, async (r) => {
      const response = await r.fetch();
      await r.fulfill(response.ok() && given.free !== undefined ? { json: { ...(await response.json()), free_bytes: given.free } } : { response });
    });
  await page.route("**/api/data_extend_estimate", (r) => {
    const { scope } = r.request().postDataJSON() as { scope: object };
    const { bytes, covered = false, stocks = covered ? 0 : 712, seconds = 5400 } = given;
    return r.fulfill({ json: { scope, covered, stocks, requests: stocks * 2 + 2, seconds, since: "2023-01-02", ...(bytes === undefined ? {} : { bytes }) } });
  });
  await page.route("**/api/jobs_result", (r) => {
    const { days = [], ...text } = given.result ?? {};
    const segments = days.map((n, i) => ({ status: "built", version: i + 2, version_name: `20261223.${i + 2}`, first: "2023-01-02", last: "2026-12-23", days: n, requests: 2, seconds: 1 }));
    return r.fulfill({ json: { status: days.length ? "built" : "covered", segments, layers: [], added: 5, pool_id: null, ...text } });
  });
  const jobs: Job[] = [];
  const { started } = await replay(page, jobs, ({ kind, request }) => ({ id: 70 + jobs.length, kind, request }));
  await page.goto("#/data?extend=1");
  await expect(choices(page).getByRole("button", { name: /^沪深全部/ })).toBeVisible();
  return { jobs, started };
}

test("before it starts, a widening says how much of the disk it takes and how much there is; too little warns without blocking", async ({ page }) => {
  const given: Given = { free: 50 * GB, bytes: 1.2 * GB };
  await open(page, given);
  await expect(cost(page)).toHaveText("要补约 712 只股票的数据，补到 2023-01-02，预计约 1.5 小时，要占约 1.20 GB 的硬盘（还有 50.00 GB 可用）。从最近的年份往前补，每补完一段就能用上。");
  const warning = card(page).getByRole("note", { name: "磁盘空间" });
  await expect(warning).toHaveCount(0);
  // On the way there are two versions of the data: room for twice as much is asked for.
  given.free = 2.4 * GB;
  await page.reload();
  await expect(cost(page)).toContainText("（还有 2.40 GB 可用）");
  await expect(warning).toHaveCount(0);
  for (const free of [2.3, 1]) {
    given.free = free * GB;
    await page.reload();
    await expect(warning).toHaveText(`所在磁盘只剩 ${free.toFixed(2)} GB，空间可能不够：扩大的时候新旧两份数据会同时在，最好留出约 2.40 GB。可以先腾出一些空间，或者少选一些股票。`);
    await expect(cost(page)).toContainText("要占约 1.20 GB 的硬盘");
    await expect(start(page)).toBeEnabled();
  }
  // What the data holds takes no room.
  Object.assign(given, { covered: true, bytes: 0 });
  await page.reload();
  await expect(cost(page)).toHaveText("选的股票都已经在数据里，不用再下载。");
  await expect(warning).toHaveCount(0);
  await expect(start(page)).toBeDisabled();
});

test("a backend that does not estimate the room (Python) is not made to say anything of it", async ({ page }) => {
  await open(page, { free: 1 });
  await expect(cost(page)).toHaveText("要补约 712 只股票的数据，补到 2023-01-02，预计约 1.5 小时。从最近的年份往前补，每补完一段就能用上。");
  await expect(card(page).getByRole("note", { name: "磁盘空间" })).toHaveCount(0);
});

test("no stock to fetch now, though the data does not hold what was chosen (one not listed yet, say): it is said that the data only takes note of it, with the time only from a minute on, and it can be started", async ({ page }) => {
  const text = "现在没有要补的行情，数据范围已经记下；这个范围里以后新上市的股票，更新时会收进来";
  const given: Given = { free: 1, bytes: 0, stocks: 0, seconds: 180, result: { days: [0], text } };
  const { jobs, started } = await open(page, given);
  await expect(cost(page)).toHaveText("现在没有要下载的，点一下只把范围记下来，预计约 3 分钟；以后上市了，更新时会收进来。");
  given.seconds = 59;
  await page.reload();
  await expect(cost(page)).toHaveText("现在没有要下载的，点一下只把范围记下来，以后上市了，更新时会收进来。");
  for (const name of [/^沪深全部/, /^中证500/]) {
    await expect(choices(page).getByRole("button", { name })).toContainText("现在没有要下载的");
    await expect(choices(page).getByRole("button", { name })).toBeEnabled();
  }
  await expect(card(page).getByRole("note", { name: "磁盘空间" })).toHaveCount(0);
  await start(page).click();
  await expect(card(page).locator(".job-bar")).toBeVisible();
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  await expect(said(page)).toHaveText(text);
  await expect(card(page).getByText(DONE)).toHaveCount(0);
  expect(started).toEqual([{ kind: "data_extend", request: { scope: { all: true, indexes: [], stocks: [] }, pool_name: null } }]);
});

test("what a widening has to say once it is done is said whole, also to who comes back to the page later, until WeQuant is opened again", doesNotNeed("screen"), async ({ page }) => {
  const text = "2 只股票 BaoStock 没有数据，没有加进来：600001.SH、600002.SH。北京的 1 只没有加进来：830799.BJ。这份名单没有存成股票池：磁盘满了。〔后端〕";
  const given: Given = { result: { days: [243, 242], text } };
  const { jobs } = await open(page, given);
  await start(page).click();
  await expect(card(page).locator(".job-bar")).toContainText("40%");
  // The user is elsewhere when it ends.
  await page.goto("#/strategy?view=list");
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText("40%");
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  await expect(page.getByRole("region", { name: "数据状态" })).not.toContainText("40%");
  await page.goto("#/data");
  await expect(card(page).getByText(DONE)).toBeVisible();
  await expect(said(page)).toHaveText(text);
  await page.reload();
  await expect(card(page)).toContainText("有日线的股票");
  await expect(card(page).getByRole("button", { name: "扩大数据范围…" })).toBeEnabled();
  await page.waitForTimeout(300);
  await expect(card(page).getByText(DONE)).toHaveCount(0);
  await expect(said(page)).toHaveCount(0);
  // Nor once the page is left and come back to: by then the jobs that had ended before are known.
  await page.goto("#/strategy?view=list");
  await expect(page.getByRole("region", { name: "数据状态" })).toBeVisible();
  await page.goto("#/data");
  await expect(card(page)).toContainText("有日线的股票");
  await page.waitForTimeout(300);
  await expect(card(page).getByText(DONE)).toHaveCount(0);
  await expect(said(page)).toHaveCount(0);
});

test("what it has to say is said also while another part of the data is still to be filled in", async ({ page }) => {
  const text = "1 只股票 BaoStock 没有数据，没有加进来：600001.SH。〔后端〕";
  const { jobs } = await open(page, { layered: true, result: { days: [243], text } });
  await start(page).click();
  await expect(card(page).locator(".job-bar")).toBeVisible();
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  await expect(said(page)).toHaveText(text);
  await expect(card(page)).toContainText("沪深300 + 中证500已补到 2024-01-02，更早的部分还没补。");
  await expect(card(page).getByText(DONE)).toHaveCount(0);
});

for (const [name, result, words] of [
  ["with nothing more to say", { days: [243, 0] }, null],
  ["with nothing to fetch, which the backend says", { days: [], text: "现在没有要下载的。〔后端〕" }, "现在没有要下载的。〔后端〕"],
  ["with nothing to fetch, which nobody says", { days: [] }, "这次没有要下载的股票。"],
] as const)
  test(`a widening that ends ${name}: only one that fetched is said to have widened the data`, async ({ page }) => {
    const { jobs } = await open(page, { result });
    await start(page).click();
    await expect(card(page).locator(".job-bar")).toBeVisible();
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    if (words) await expect(card(page).getByText(words, { exact: true })).toBeVisible();
    await expect(card(page).getByText(DONE)).toHaveCount(result.days.length ? 1 : 0);
    await expect(said(page)).toHaveCount("text" in result ? 1 : 0);
    // Said once: the page's own words only where the backend has none.
    await expect(card(page).getByText(/没有要下载的/)).toHaveCount(words ? 1 : 0);
    // Another one is chosen: what the last one did is not in the way.
    await card(page).getByRole("button", { name: "扩大数据范围…" }).click();
    await expect(choices(page)).toBeVisible();
    if (words) await expect(card(page).getByText(words, { exact: true })).toHaveCount(0);
    await expect(card(page).getByText(DONE)).toHaveCount(0);
  });

test.describe("refused", () => {
  test.use({ allowConsole: [/status of 4(04|22)/] });
  const WHY = "名单里都是北京的股票，WeQuant 只支持沪深的股票，没有可以加进来的。〔后端〕";

  test("stocks that cannot be added: the estimate says the backend's reason, and it does not start", async ({ page }) => {
    await open(page);
    await page.route("**/api/data_extend_estimate", (r) => r.fulfill({ status: 422, json: refusal(2, "USAGE", "bad_scope", WHY) }));
    await page.reload();
    await expect(card(page).getByRole("alert")).toContainText(WHY);
    await expect(start(page)).toBeDisabled();
  });

  test("a widening that cannot start says why where it was asked for, and what was chosen stays", async ({ page }) => {
    const { started } = await open(page);
    await page.route("**/api/jobs_start", (r) => r.fulfill({ status: 422, json: refusal(2, "USAGE", "bad_scope", WHY) }));
    await start(page).click();
    await expect(card(page).getByRole("alert")).toContainText(WHY);
    await expect(choices(page).getByRole("button", { name: /^沪深全部/ })).toHaveAttribute("aria-pressed", "true");
    await expect(start(page)).toBeEnabled();
    expect(started).toEqual([]);
  });

  test("a widening whose result does not read says so, not that it did something", async ({ page }) => {
    const { jobs } = await open(page);
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    await start(page).click();
    await expect(card(page).locator(".job-bar")).toBeVisible();
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await expect(card(page).getByRole("alert")).toContainText(UNREADABLE);
    await expect(card(page).getByText(DONE)).toHaveCount(0);
  });
});
