// Jobs that save the data piece by piece, long before they end, and what the pages show of each piece. An update after a
// long time takes 250 days at most at a time in the App and saves each part before it asks for the next: `last_day` is
// the day up to which the data are saved. The jobs are replayed in the browser (replayJobs.ts).
import type { Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { type Job, replay } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const update = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
const going = (page: Page) => bar(page).getByRole("status", { name: "正在更新" });

const REST = "更新完成：新增 46 个交易日，数据到 2027-03-01";

/** A page over data that end where `data.day` says, an update being due while `data.due`; an update started from it runs.
 * texts: what each says once it is done, by its id (81 the first where there is no other job), REST when not given. */
async function open(page: Page, jobs: Job[], data: { day: string; due: boolean }, texts: Record<number, string> = {}) {
  const read = { times: 0 };
  await page.route("**/api/data_status", async (r) => {
    read.times += 1;
    const status = await (await r.fetch()).json();
    await r.fulfill({ json: { ...status, last_trade_date: data.day, update_due: data.due } });
  });
  await page.route("**/api/jobs_result", (r) =>
    r.fulfill({ json: { ok: true, status: "updated", text: texts[r.request().postDataJSON().id as number] ?? REST, data_version: 2, data_version_name: "20261225.1", previous_version: 1, days: ["2026-12-25"], waiting: null, proposed: 0, unresolved: 0, issues: {}, indexes: {}, problems: [], requests: 9, joined: 0 } }),
  );
  const home = await homeOf(page);
  await replay(page, jobs, () => ({ id: 81 + jobs.length, kind: "data_update", home, fraction: 0.1, params: { day: "2026-01-12" } }));
  await page.goto("#/");
  return read;
}
/** The job is at this day by now, and has saved the data up to `last_day` (none yet: ""). */
const at = (job: Job, day: string, last_day: string, fraction: number) =>
  Object.assign(job, { fraction, params: last_day ? { day, last_day } : { day } });

test("every page reads the data again at each part an update saves, the first one too, and at nothing else it says", async ({ page }) => {
  const jobs: Job[] = [];
  const data = { day: "2026-01-09", due: true };
  const read = await open(page, jobs, data);
  await expect(bar(page)).toContainText("2026-01-09");
  await update(page).click();
  await expect(going(page)).toBeVisible();
  const before = read.times;
  // A day further, nothing saved yet.
  at(jobs[0]!, "2026-06-01", "", 0.2);
  await expect(bar(page)).toContainText("20%");
  expect(read.times).toBe(before);
  data.day = "2026-12-25";
  at(jobs[0]!, "2026-12-28", "2026-12-25", 0.7);
  await expect(bar(page)).toContainText("2026-12-25");
  expect(read.times).toBe(before + 1);
  at(jobs[0]!, "2027-01-29", "2026-12-25", 0.8);
  await expect(bar(page)).toContainText("80%");
  expect(read.times).toBe(before + 1);
  // It does not say it all the time: that is no news either.
  at(jobs[0]!, "2027-01-29", "", 0.82);
  await expect(bar(page)).toContainText("82%");
  at(jobs[0]!, "2027-02-10", "2026-12-25", 0.84);
  await expect(bar(page)).toContainText("84%");
  await page.waitForTimeout(300);
  expect(read.times).toBe(before + 1);
  data.day = "2027-03-01";
  at(jobs[0]!, "2027-03-02", "2027-03-01", 0.9);
  await expect(bar(page)).toContainText("2027-03-01");
  expect(read.times).toBe(before + 2);
});

test("the history fills in some years at a time: read again once it is at the next ones, not when it first says its years nor when it goes on after waiting", async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: await homeOf(page), fraction: 0.01 }];
  const read = await open(page, jobs, { day: "2026-12-23", due: false });
  const at = async (params: NonNullable<Job["params"]>, percent: number, times: number) => {
    Object.assign(jobs[0]!, { params, fraction: percent / 100 });
    await expect(bar(page).getByRole("status", { name: "后台补齐历史" })).toContainText(`${percent}%`);
    await page.waitForTimeout(300);
    expect(read.times).toBe(times);
  };
  await at({}, 2, 1);
  await at({ first_year: 2020, last_year: 2022 }, 10, 1);
  await at({ first_year: 2020, last_year: 2022 }, 20, 1);
  await at({ first_year: 2017, last_year: 2019 }, 30, 2);
  // It stops for an update, say: it does not name its years while it waits.
  await at({}, 31, 2);
  await at({ first_year: 2017, last_year: 2019 }, 32, 2);
  await at({ first_year: 2014, last_year: 2016 }, 50, 3);
});

test("a page opened while an update has saved a part already reads the data once", async ({ page }) => {
  const jobs: Job[] = [{ id: 81, kind: "data_update", home: await homeOf(page), fraction: 0.7, params: { day: "2027-01-05", last_day: "2026-12-25" } }];
  const read = await open(page, jobs, { day: "2026-12-25", due: true });
  await expect(going(page)).toBeVisible();
  await expect(bar(page)).toContainText("70%");
  await page.waitForTimeout(500);
  expect(read.times).toBe(1);
});

for (const [name, why] of [
  ["cancelled", "任务中途停下了"],
  ["cut short by an error", "连不上 BaoStock，请检查网络，过一会儿再试"],
] as const)
  test(`an update ${name} after a part was saved: the backend's sentence stays whole beside the button, on every page`, doesNotNeed("screen"), async ({ page }) => {
    const text = `已经更新到 2026-12-25，后面还有 46 个交易日没有更新（${why}），再更新一次会从那里接着`;
    const jobs: Job[] = [];
    const data = { day: "2026-01-09", due: true };
    await open(page, jobs, data, { 81: text });
    await update(page).click();
    await expect(going(page)).toBeVisible();
    data.day = "2026-12-25";
    Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:00:00Z" });
    await expect(bar(page).getByText(text, { exact: true })).toBeVisible();
    await expect(bar(page)).not.toContainText("没有留下结果");
    await expect(bar(page)).not.toContainText("更新失败");
    await expect(update(page)).toBeEnabled();
    for (const elsewhere of ["#/data", "#/strategy?view=list"]) {
      await page.goto(elsewhere);
      await expect(bar(page).getByText(text, { exact: true })).toBeVisible();
    }
    // Opened again, WeQuant says how far the data are and offers the rest.
    await page.reload();
    await expect(bar(page)).toContainText("2026-12-25");
    await expect(update(page)).toBeEnabled();
    await page.waitForTimeout(300);
    await expect(bar(page)).not.toContainText("46 个交易日");
  });

test("the sentence is said also to who was on another page when the update ended; not once the rest is updated", doesNotNeed("screen"), async ({ page }) => {
  const text = "已经更新到 2026-12-25，后面还有 46 个交易日没有更新（任务中途停下了），再更新一次会从那里接着";
  const second = "已经更新到 2027-01-29，后面还有 21 个交易日没有更新（任务中途停下了），再更新一次会从那里接着";
  const jobs: Job[] = [];
  const data = { day: "2026-01-09", due: true };
  await open(page, jobs, data, { 81: text, 82: second });
  await update(page).click();
  await expect(going(page)).toBeVisible();
  await page.goto("#/strategy?view=list");
  await expect(going(page)).toBeVisible();
  data.day = "2026-12-25";
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:00:00Z" });
  await expect(bar(page)).toContainText("2026-12-25");
  await expect(bar(page).getByText(text, { exact: true })).toBeVisible();
  await update(page).click();
  await expect(going(page)).toBeVisible();
  await expect(bar(page)).not.toContainText("46 个交易日");
  // That one is cut short too: from then on it is the one said.
  data.day = "2027-01-29";
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:05:00Z" });
  await expect(bar(page).getByText(second, { exact: true })).toBeVisible();
  await page.goto("#/data");
  await expect(bar(page).getByText(second, { exact: true })).toBeVisible();
  await expect(bar(page)).not.toContainText("46 个交易日");
  await page.goto("#/strategy?view=list");
  await update(page).click();
  await expect(going(page)).toBeVisible();
  Object.assign(data, { day: "2027-03-01", due: false });
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:10:00Z" });
  await expect(bar(page).getByText(REST, { exact: true })).toBeVisible();
  await expect(update(page)).toHaveCount(0);
  await page.goto("#/data");
  await expect(page.getByRole("region", { name: "数据范围" })).toBeVisible();
  await page.waitForTimeout(300);
  await expect(bar(page)).toContainText("2027-03-01");
  await expect(bar(page)).not.toContainText("个交易日没有更新");
});

test("an update that left nothing is not said again once there is a new day to update, neither where it was started nor on another page", async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: await homeOf(page), fraction: 0.4 }];
  const data = { day: "2026-12-22", due: true };
  await open(page, jobs, data);
  await update(page).click();
  await expect(going(page)).toBeVisible();
  Object.assign(data, { day: "2027-03-01", due: false });
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:00:00Z" });
  await expect(bar(page).getByText(REST, { exact: true })).toBeVisible();
  await expect(update(page)).toHaveCount(0);
  // The next day the history is filled in, and the data are read again.
  data.due = true;
  Object.assign(jobs[1]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-25T10:00:00Z" });
  for (const elsewhere of ["", "#/data"]) {
    if (elsewhere) await page.goto(elsewhere);
    await expect(update(page)).toBeEnabled();
    await page.waitForTimeout(300);
    await expect(bar(page)).not.toContainText("更新完成");
  }
});

for (const [state, more] of [
  ["failed", { params: { reason: "连不上 BaoStock" }, error: { exit: 4, name: "UNREACHABLE", message: "x", detail: [], complete: true } }],
  ["cancelled", {}],
] as const)
  test(`an update that ${state === "failed" ? "failed" : "was cancelled"} with nothing saved is not said to who was on another page: only that there are days to update`, async ({ page }) => {
    const jobs: Job[] = [];
    await open(page, jobs, { day: "2026-12-22", due: true });
    await update(page).click();
    await expect(going(page)).toBeVisible();
    await page.goto("#/data");
    await expect(going(page)).toBeVisible();
    Object.assign(jobs[0]!, { state, stage: state, ended_at: "2026-12-24T10:00:00Z", ...more });
    await expect(update(page)).toBeEnabled();
    await page.waitForTimeout(300);
    await expect(bar(page).getByRole("status", { name: "上次更新" })).toHaveCount(0);
    await expect(bar(page)).not.toContainText(/更新失败|更新完成/);
  });
