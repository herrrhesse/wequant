// 打开时自动更新 in the desktop app. What the backend decides and the jobs are replayed here (replayJobs.ts); that WeQuant,
// opened with it on, really updates by itself is in update-rust.spec.ts.
import type { Page } from "@playwright/test";
import { asApp } from "./asApp";
import { expect, test } from "./fixtures";
import { type Job, refusal, replay } from "./replayJobs";

test.use({ allowConsole: [/status of 422/] });

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const card = (page: Page) => page.getByRole("region", { name: "自动更新行情" });
const turn = (page: Page) => card(page).getByRole("switch", { name: "打开时自动更新" });
const update = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
const rests = (page: Page) => card(page).getByRole("status", { name: "自动更新停着" });

interface Auto {
  on: boolean;
  start: boolean;
  rests?: object;
}

/** The App with days to update, what it says of the automatic update, which a test changes as it goes, and its jobs. */
async function open(page: Page, auto: Auto, hash = "#/data") {
  const says = { auto, due: true };
  const jobs: Job[] = [];
  await asApp(page, () => "");
  await page.route("**/api/data_status", async (r) => {
    const status = await (await r.fetch()).json();
    return r.fulfill({ json: { ...status, update_due: says.due, auto_update: says.auto } });
  });
  const saved: object[] = [];
  await page.route("**/api/settings_update", async (r) => {
    const { auto_update: on } = r.request().postDataJSON() as { auto_update: boolean };
    saved.push(r.request().postDataJSON());
    says.auto = { on, start: on && says.due };
    return r.fulfill({ json: await (await page.request.post("api/settings_show", { data: {} })).json() });
  });
  const asked = await replay(page, jobs, () => {
    says.auto = { on: true, start: false };
    return { id: 901, kind: "data_update", auto: true, fraction: 0.4, stage: "update_calendar" };
  });
  await page.goto(hash);
  await expect(bar(page)).toContainText("本地最新交易日");
  return { says, jobs, saved, asked };
}

test("off, it starts nothing and is turned on beside 更新到今天: the update then starts at once and says that it did so by itself; cancelled, it does not start again", async ({ page }) => {
  const { says, saved, asked, jobs } = await open(page, { on: false, start: false }, "#/strategy?view=list");
  await expect(update(page)).toBeEnabled();
  expect(asked.started).toEqual([]);
  await bar(page).getByRole("button", { name: "以后自动更新" }).click();
  await expect(bar(page).getByRole("status", { name: "正在更新" })).toContainText("正在自动更新行情 · ");
  await page.goto("#/data");
  await expect(turn(page)).toBeChecked();
  expect(saved).toEqual([{ auto_update: true }]);
  expect(asked.started).toEqual([{ kind: "data_update", request: {}, auto: true }]);
  says.auto = { on: true, start: false, rests: { why: "cancelled", kind: null, number: null, next_at: null } };
  await bar(page).getByRole("button", { name: "取消" }).click();
  await expect(rests(page)).toHaveText("你取消了这一次，等下一个交易日再自动更新。现在就要，点“更新到今天”。");
  await expect(update(page)).toBeEnabled();
  expect(jobs).toHaveLength(1);
  // Turned off, nothing is said to rest.
  await turn(page).click({ force: true });
  await expect(turn(page)).not.toBeChecked();
  await expect(rests(page)).toHaveCount(0);
  expect(asked.started).toHaveLength(1);
});

test("told to start and refused after all: nothing is said, and it is not asked for again and again", async ({ page }) => {
  let refused = 0;
  await page.clock.install();
  const { says } = await open(page, { on: true, start: false }, "#/strategy?view=list");
  await page.route("**/api/jobs_start", (r) => {
    refused++;
    return r.fulfill({ status: 422, json: refusal(2, "USAGE", "no_job_queue", "另一个 WeQuant 正在运行后台任务") });
  });
  says.auto = { on: true, start: true };
  await page.clock.fastForward("02:00");
  await page.evaluate(() => void window.dispatchEvent(new Event("focus")));
  await expect.poll(() => refused).toBe(1);
  await page.waitForTimeout(500);
  expect(refused).toBe(1);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(update(page)).toBeEnabled();
  // Later it is tried again.
  await page.clock.fastForward("11:00");
  await expect.poll(() => refused).toBe(2);
});

test("stopped by BaoStock: every page says that it rests, the data page why; a check that gets through brings it back", async ({ page }) => {
  const { says, asked } = await open(page, { on: true, start: false, rests: { why: "source", kind: "blocked", number: "10001011", next_at: null } }, "#/strategy?view=list");
  says.due = false;
  await bar(page).getByRole("link", { name: "自动更新停着，看原因 ›" }).click();
  await expect(rests(page)).toContainText("BaoStock 把你的网络地址拉黑了（10001011）。");
  await expect(bar(page).getByRole("link", { name: "自动更新停着，看原因 ›" })).toHaveCount(0);
  await page.route("**/api/source_check", (r) => {
    says.auto = { on: true, start: false };
    return r.fulfill({ json: { steps: ["name", "port", "login", "request"].map((step) => ({ step, ok: true, seconds: 0.2 })) } });
  });
  await card(page).getByRole("button", { name: "检查连接" }).click();
  await expect(card(page).getByRole("status", { name: "检查连接的结果" })).toContainText("BaoStock 现在能用，可以下载。");
  await expect(rests(page)).toHaveCount(0);
  expect(asked.started).toEqual([]);
});
