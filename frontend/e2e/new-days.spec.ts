// WeQuant left open for days: 更新到今天 appears by itself once there is a new day to update, and nothing else on the page
// changes for it. The page's clock is the test's; the jobs are replayed (replayJobs.ts), so it holds against both versions.
import type { Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { type Job, replay } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const update = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
const back = (page: Page) => page.evaluate(() => void window.dispatchEvent(new Event("focus")));

/** A page whose data are up to date, with what the data status says from now on, and how often what was asked. */
async function open(page: Page, hash = "#/data", jobs?: Job[]) {
  const says = { update_due: false, data_version: 0, broken: false };
  const asked = { status: 0, issues: 0, strategy: 0 };
  await page.clock.install();
  await page.route("**/api/data_status", async (r) => {
    asked.status += 1;
    if (says.broken) return r.abort();
    const status = await (await r.fetch()).json();
    await r.fulfill({ json: { ...status, update_due: says.update_due, data_version: status.data_version + says.data_version } });
  });
  page.on("request", (r) => {
    asked.issues += Number(r.url().endsWith("/api/data_issues"));
    asked.strategy += Number(r.url().endsWith("/api/strategy_show"));
  });
  if (jobs) await replay(page, jobs);
  await page.goto(hash);
  await expect(bar(page)).toContainText("本地最新交易日");
  if (hash === "#/data") await expect(page.getByRole("region", { name: "导入时的改动" })).toContainText("条");
  // A replayed job is asked for again and again.
  await (jobs ? page.waitForTimeout(500) : page.waitForLoadState("networkidle"));
  return { says, asked: { ...asked, now: asked } };
}

test("a new day to update: the button is there on coming back to the window, and nothing but the data status was read again", async ({ page }) => {
  const { says, asked } = await open(page);
  says.update_due = true;
  // Just read: going to another window and back asks nothing.
  await back(page);
  await page.waitForTimeout(300);
  expect(asked.now.status).toBe(asked.status);
  await expect(update(page)).toHaveCount(0);
  await page.clock.fastForward("02:00");
  await back(page);
  await expect(update(page)).toBeEnabled();
  expect(asked.now.issues).toBe(asked.issues);
});

test("a new day to update while the window stays in sight: the button is there within some minutes, on whatever page", async ({ page }) => {
  const { says, asked } = await open(page);
  says.update_due = true;
  await page.clock.fastForward("08:00");
  await page.waitForTimeout(300);
  expect(asked.now.status).toBe(asked.status);
  // Another page is no fresh start.
  await page.goto("#/strategy?view=list");
  await expect(page.getByRole("heading", { name: "我的策略" })).toBeVisible();
  await expect(update(page)).toHaveCount(0);
  await page.clock.fastForward("03:00");
  await expect(update(page)).toBeEnabled();
});

test("out of sight nothing is asked, however long; in sight again it is", async ({ page }) => {
  const { says, asked } = await open(page);
  const hidden = (value: boolean) =>
    page.evaluate((v) => {
      Object.defineProperty(document, "hidden", { configurable: true, get: () => v });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
  await hidden(true);
  says.update_due = true;
  await page.clock.fastForward("09:00:00");
  await page.waitForTimeout(300);
  expect(asked.now.status).toBe(asked.status);
  await hidden(false);
  await expect(update(page)).toBeEnabled();
});

test("the data were updated elsewhere: every part of the page reads them", async ({ page }) => {
  const { says, asked } = await open(page);
  says.data_version = 1;
  await page.clock.fastForward("02:00");
  await back(page);
  await expect.poll(() => asked.now.issues).toBe(asked.issues + 1);
});

const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
const code = '{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}';
for (const mode of ["form", "code"] as const)
  test(`the data were updated elsewhere while a strategy is written (${mode}): what is typed stays, and typing goes on where it was`, doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
    const name = `e2e-写到一半-${mode}-${Date.now()}`;
    const { id } = await (await request.post("api/strategy_save", { data: { ...(mode === "form" ? { strategy: spec } : { code }), name } })).json();
    const { says, asked } = await open(page, `#/strategy?id=${id}`);
    const box = mode === "form" ? page.getByLabel("公式", { exact: true }) : page.getByRole("textbox", { name: "策略代码" });
    await page.getByLabel("策略名称").fill(`${name}-改`);
    if (mode === "form") {
      await page.getByLabel("持有", { exact: true }).fill("7");
      await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
      await page.getByRole("button", { name: /自定义公式/ }).click();
      await box.fill("");
    } else {
      await box.focus();
      await page.keyboard.press("Control+End");
    }
    await page.keyboard.type("C > MA(C, 2");
    says.data_version = 1;
    await page.clock.fastForward("02:00");
    const before = asked.now.strategy;
    await back(page);
    await expect.poll(() => asked.now.strategy).toBe(before + 1);
    await page.waitForLoadState("networkidle");
    await page.keyboard.type("0)");
    if (mode === "form") {
      await expect(box).toHaveValue("C > MA(C, 20)");
      await expect(page.getByLabel("持有", { exact: true })).toHaveValue("7");
    } else await expect(box).toHaveText(/\}\s*C > MA\(C, 20\)$/);
    await expect(page.getByLabel("策略名称")).toHaveValue(`${name}-改`);
    await expect(page.locator(".strat-bar .state")).toContainText("草稿");
  });

test("while a job changes the data nothing is asked besides: its end has every page read again", async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", fraction: 0.3 }];
  const { says, asked } = await open(page, "#/data", jobs);
  const filling = bar(page).getByRole("status", { name: "后台补齐历史" });
  await expect(filling).toBeVisible();
  says.update_due = true;
  await page.clock.fastForward("30:00");
  await back(page);
  await page.waitForTimeout(300);
  expect(asked.now.status).toBe(asked.status);
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:00:00Z" });
  await page.clock.fastForward("00:10");
  await expect(filling).toHaveCount(0);
  await expect(update(page)).toBeEnabled();
  await page.waitForTimeout(300);
  expect(asked.now.status).toBe(asked.status + 1);
});

test.describe("no answer", () => {
  test.use({ allowConsole: [/net::ERR_FAILED/] });

  test("a look that fails says nothing, and leaves the page as it is", async ({ page }) => {
    const { says, asked } = await open(page);
    Object.assign(says, { broken: true, update_due: true });
    await page.clock.fastForward("02:00");
    await back(page);
    await expect.poll(() => asked.now.status).toBe(asked.status + 1);
    await page.waitForTimeout(300);
    await expect(bar(page)).toContainText("本地最新交易日");
    await expect(page.getByRole("alert")).toHaveCount(0);
    // The next one is asked as ever.
    says.broken = false;
    await page.clock.fastForward("02:00");
    await back(page);
    await expect(update(page)).toBeEnabled();
  });
});

for (const [name, kind] of [
  ["an update runs", "data_update"],
  ["the history fills in, for which the Python version's update waits,", "data_backfill"],
] as const)
  test(`while ${name} no page offers an update for a moment, before the job's first news`, async ({ page }) => {
    const jobs: Job[] = [{ id: 81, kind, fraction: 0.3 }];
    await page.route("**/api/data_status", async (r) => {
      const status = await (await r.fetch()).json();
      await r.fulfill({ json: { ...status, update_due: true } });
    });
    await replay(page, jobs);
    for (const url of [/\/api\/jobs\/\d+\/events\?/, "**/api/jobs_show"]) await page.route(url, () => undefined);
    await page.goto("#/");
    await expect(bar(page).getByRole("status", { name: kind === "data_update" ? "正在更新" : "后台补齐历史" })).toBeVisible();
    await expect(bar(page)).toContainText("30%");
    await expect(kind === "data_update" ? update(page) : update(page).and(page.locator(":enabled"))).toHaveCount(0);
  });
