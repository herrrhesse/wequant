// 更新到今天 in the desktop app, done for real: the page starts the update, wq-service runs it as
// a job, and `wq fake-baostock` on this computer stands in for BaoStock, with a made-up market that trades on for two
// days after the data's last one. Each test has an App of its own: a copy of the demo data as it was exported, a
// settings file (the jobs' records are beside it) and a bridge. jobs-home.spec.ts replays the answers that this market
// never brings about: rows that do not pass the checks, new index members whose history is not finished. One market
// trades on for more than the 250 days that the App takes at a time.
import type { Page } from "@playwright/test";
import { cpSync } from "node:fs";
import { join } from "node:path";
import { expect, test as base } from "./fixtures";
import { heldLine, openApp, ownFolder, standIn } from "./ownApp";

interface App {
  url: string;
  /** Ends the stand-in: BaoStock cannot be reached any more. */
  cutOff: () => Promise<unknown>;
  /** The same App opened a second time: where it is. */
  second: () => Promise<string>;
  /** With a day to hold at: what the App asks from then on gets its answer. */
  go: () => void;
}
/** source: whether this wq is told of the stand-in; without, it has no BaoStock at all. days: how many the market trades
 * on. holdAt: the App waits for that day's prices, and for all it asks next. */
const test = base.extend<{ source: boolean; days: number; holdAt: string; app: App }>({
  source: [true, { option: true }],
  days: [2, { option: true }],
  holdAt: ["", { option: true }],
  app: async ({ source, days, holdAt }, use, info) => {
    const own = ownFolder(`update-${info.testId}`);
    const data = join(own, "data");
    cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
    const market = await standIn(data, "--days", `${days}`);
    const line = holdAt ? await heldLine(market.address, "query_daily_history_k_AStock", holdAt) : null;
    const opened: Awaited<ReturnType<typeof openApp>>[] = [];
    const open = async () => {
      const app = await openApp(own, { home: opened.length ? undefined : data, source: source ? (line ?? market).address : null });
      opened.push(app);
      return app.url;
    };
    await use({ url: await open(), cutOff: market.end, second: open, go: () => line?.go() });
    for (const app of opened) await app.close();
    await line?.end();
    await market.end();
  },
  baseURL: async ({ app }, use) => use(app.url),
});

// What the data page asks that is not ported yet, and a job another App refuses: Chrome logs their 422.
test.use({ allowConsole: [/status of 422/] });

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const button = (page: Page) => page.getByRole("button", { name: "更新到今天" });
const going = (page: Page) => page.getByRole("status", { name: "正在更新" });
const statusOf = async (page: Page) => (await (await page.request.post("api/data_status", { data: {} })).json()) as { last_trade_date: string; data_version_name: string };

test("the days BaoStock has after the data's last one: the page says how many came, and shows the new version from then on", async ({ page }) => {
  const before = await statusOf(page);
  await page.goto("#/data");
  await expect(bar(page)).toContainText(before.last_trade_date);
  await button(page).click();
  await expect(bar(page)).toContainText(/更新完成：新增 2 个交易日，数据到 \d{4}-\d\d-\d\d/);
  const now = await statusOf(page);
  expect(now.last_trade_date > before.last_trade_date).toBe(true);
  await expect(bar(page).getByText(`更新完成：新增 2 个交易日，数据到 ${now.last_trade_date}`, { exact: true })).toBeVisible();
  await expect(bar(page)).toContainText(`版本 ${now.data_version_name}`);
  await expect(bar(page).getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "版本历史" })).toContainText(now.data_version_name);
  await expect(button(page)).toHaveCount(0); // nothing is due
  await page.reload();
  await expect(bar(page)).toContainText(`版本 ${now.data_version_name}`);
  await expect(button(page)).toHaveCount(0);
});

test("打开时自动更新: WeQuant opened with it on and days to update brings them without a click; opened again with none, it starts nothing", async ({ page }) => {
  const before = await statusOf(page);
  await page.request.post("api/settings_update", { data: { auto_update: true } });
  await page.goto("#/strategy?view=list");
  // Not that it says 正在自动更新行情 meanwhile: with this little market it is over within half a second.
  await expect(bar(page)).toContainText(/更新完成：新增 2 个交易日，数据到 \d{4}-\d\d-\d\d/);
  const now = await statusOf(page);
  expect(now.last_trade_date > before.last_trade_date).toBe(true);
  // Nothing is due any more: opened again, it starts nothing.
  await page.goto("#/data");
  await page.reload();
  await expect(page.getByRole("switch", { name: "打开时自动更新" })).toBeChecked();
  await expect(bar(page)).toContainText(`版本 ${now.data_version_name}`);
  await page.waitForLoadState("networkidle");
  const { jobs } = (await (await page.request.post("api/jobs_list", { data: {} })).json()) as { jobs: { kind: string; auto?: boolean }[] };
  expect(jobs.map((j) => [j.kind, j.auto])).toEqual([["data_update", true]]);
});

test("BaoStock cannot be reached: the update waits, says why and when it tries again, and can be cancelled; the data stays and it can be started again", async ({ page, app }) => {
  const before = await statusOf(page);
  await app.cutOff();
  await page.goto("#/");
  await button(page).click();
  await expect(going(page)).toContainText(/连不上 BaoStock 的服务器。(明天 )?\d\d:\d\d 再试(（已经试了 \d+ 次）)?，最晚试到/);
  await bar(page).getByRole("button", { name: "取消" }).click();
  await expect(going(page)).toHaveCount(0);
  await expect(bar(page)).not.toContainText("更新失败");
  await expect(button(page)).toBeEnabled();
  expect(await statusOf(page)).toEqual(before);
});

test("检查连接 gets through to BaoStock; the one day the data lacks is asked for, and said to be one it does not have; without BaoStock the check says where it ends", async ({ page, app }) => {
  const before = await statusOf(page);
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "下载和修补" });
  const checked = card.getByRole("status", { name: "检查连接的结果" });
  await card.getByRole("button", { name: "检查连接" }).click();
  await expect(checked).toContainText("BaoStock 现在能用，可以下载。");
  const fill = card.getByRole("group", { name: "补齐缺的行情" });
  await fill.getByRole("button", { name: "查一查缺哪些" }).click();
  await expect(fill).toContainText("有 1 只股票一共缺 1 天的行情：演示26（000081.SZ）。");
  await fill.getByRole("button", { name: "补齐", exact: true }).click();
  await expect(fill.getByRole("status", { name: "这次补了什么" })).toHaveText("这次一天都没有补上，数据没有改动。", { timeout: 60_000 });
  await expect(fill).toContainText("有 1 只股票缺了几天，那几天 BaoStock 自己也没有：演示26（000081.SZ）。");
  await expect(fill.getByRole("button", { name: "再问一次 BaoStock" })).toBeEnabled();
  expect((await statusOf(page)).data_version_name).toBe(before.data_version_name);
  await app.cutOff();
  await card.getByRole("button", { name: "检查连接" }).click();
  await expect(checked).toContainText("找得到 BaoStock 的服务器，但是连不上。");
  await expect(checked.getByRole("listitem").nth(1)).toHaveText("✗ 连上服务器（端口 10030）：没有通过");
});

test("the App opened a second time: no update starts there while the first one's goes on, and it says who has it", async ({ page, context, app }) => {
  const other = await context.newPage();
  await other.goto(await app.second());
  await expect(button(other)).toBeEnabled();
  await app.cutOff(); // the update then waits
  await page.goto("#/");
  await button(page).click();
  await expect(going(page)).toBeVisible();
  await button(other).click();
  await expect(bar(other).getByRole("alert").locator("strong")).toHaveText("没有开始");
  await expect(bar(other).getByRole("alert")).toContainText("另一个 WeQuant 正在运行后台任务");
  await expect(going(other)).toHaveCount(0);
});

test.describe("more than 250 days to add", () => {
  // The demo data end on 2025-12-31, and the market trades on every weekday after: 250 of them are up to 2026-12-16.
  test.use({ days: 2000, holdAt: "2026-12-17" });
  const SAVED = "2026-12-16";

  test("the page shows the days of the first part while the next one is on its way; stopped then, every page says up to where the data go and how many days are left, and another update adds those", async ({ page, app }) => {
    const before = await statusOf(page);
    expect(before.last_trade_date).toBe("2025-12-31");
    await page.goto("#/data");
    await button(page).click();
    await expect(going(page)).toBeVisible();
    await expect(bar(page)).toContainText(`本地最新交易日 ${SAVED}`, { timeout: 60_000 });
    await expect(going(page)).toBeVisible();
    expect((await statusOf(page)).last_trade_date).toBe(SAVED);
    await expect(page.getByRole("region", { name: "版本历史" })).toContainText(`${SAVED.replaceAll("-", "")}.1`);
    await bar(page).getByRole("button", { name: "取消" }).click();
    await expect(going(page)).toHaveCount(0);
    const said = bar(page).getByText(new RegExp(`^已经更新到 ${SAVED}，后面还有 \\d+ 个交易日没有更新（任务中途停下了），再更新一次会从那里接着$`));
    await expect(said).toBeVisible();
    const left = /还有 (\d+) 个/.exec(await said.innerText())![1];
    await page.goto("#/strategy?view=list");
    await expect(page.getByRole("region", { name: "我的策略" })).toBeVisible();
    await expect(said).toBeVisible();
    app.go();
    await button(page).click();
    await expect(bar(page)).toContainText(new RegExp(`更新完成：新增 ${left} 个交易日，数据到 \\d{4}-\\d\\d-\\d\\d`), { timeout: 60_000 });
    await expect(said).toHaveCount(0);
    await expect(button(page)).toHaveCount(0);
    const now = await statusOf(page);
    expect(now.last_trade_date > SAVED).toBe(true);
    await expect(bar(page)).toContainText(`本地最新交易日 ${now.last_trade_date}`);
  });
});

test.describe("a build that never connects", () => {
  test.use({ source: false });

  test("the update fails at once and says that this build does not download", async ({ page }) => {
    await page.goto("#/");
    await button(page).click();
    const last = bar(page).getByRole("status", { name: "上次更新" });
    await expect(last).toContainText("更新失败：这个试用版不连接 BaoStock，不能更新");
    await last.getByText("查看原因").click();
    await expect(page.getByText("这个试用版不连接 BaoStock，没法下载数据；数据库没有改动")).toBeVisible();
  });

  test("an update that failed is said on every page until the user closes it", async ({ page }) => {
    await page.goto("#/data");
    await button(page).click();
    const last = bar(page).getByRole("status", { name: "上次更新" });
    for (const at of ["#/backtest", "#/strategy?view=list", "#/data", "#/"]) {
      await page.goto(at);
      await expect(last).toContainText("更新失败");
    }
    await last.getByRole("button", { name: "知道了" }).click();
    await expect(last).toHaveCount(0);
    await page.goto("#/data");
    await expect(button(page)).toBeEnabled();
    await page.waitForTimeout(500);
    await expect(last).toHaveCount(0);
  });
});
