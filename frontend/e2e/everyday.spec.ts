// What a user meets in everyday use: changes not saved yet, tables taken elsewhere, a result that needs a word, the
// keyboard. In an App of these tests' own with the demo data.
import { cpSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { expect, test as base } from "./fixtures";
import { openApp, ownFolder } from "./ownApp";

const MOMENTUM = "演示：20 日动量前 10"; // demo-momentum's

const test = base.extend<object, { app: string }>({
  app: [
    async ({}, use, info) => {
      const own = ownFolder(`everyday-${info.workerIndex}`);
      const home = join(own, "data");
      cpSync(process.env.WQ_RUST_APP_FRESH ?? "", home, { recursive: true });
      const { url, close } = await openApp(own, { home, source: null });
      await use(url);
      await close();
      rmSync(own, { recursive: true, force: true });
    },
    { scope: "worker", timeout: 120_000 },
  ],
});

/** The table saved with the button of this part of the page: the file's name and its lines, the heading first. */
async function exported(page: Page, part: Locator): Promise<{ name: string; lines: string[] }> {
  const [file] = await Promise.all([page.waitForEvent("download"), part.getByRole("button", { name: "导出表格" }).click()]);
  const text = readFileSync(await file.path(), "utf8");
  expect(text.startsWith("\uFEFF")).toBe(true); // Excel reads it as UTF-8 by this
  return { name: file.suggestedFilename(), lines: text.slice(1).split("\r\n").slice(0, -1) };
}

test("what was changed in a strategy and not saved is still there after another one was opened, until it is given up", async ({ page, app }) => {
  const state = page.locator(".strat-bar .state");
  const hold = page.getByLabel("持有", { exact: true });
  await page.goto(`${app}#/strategy?id=demo-momentum`);
  await expect(state).toHaveText("已保存");
  await hold.fill("7");
  await expect(state).toHaveText("草稿：有未保存的修改");
  await page.goto(`${app}#/strategy?id=demo-csi300`);
  await expect(hold).toHaveValue("5");
  await page.goto(`${app}#/strategy?view=list`);
  const changed = page.locator(".strategy-item").filter({ hasText: "有没保存的修改" });
  await expect(changed).toHaveCount(1);
  await changed.getByRole("link", { name: "编辑" }).click();
  await expect(hold).toHaveValue("7");
  await page.getByRole("button", { name: "放弃修改" }).click();
  await expect(hold).toHaveValue("10");
  await expect(state).toHaveText("已保存");
  await page.goto(`${app}#/strategy?view=list`);
  await expect(page.locator(".strategy-item")).toHaveCount(2);
  await expect(changed).toHaveCount(0);
});

test("the picks as a table: every stock with a score, in full; back from a stock the list is where it was", async ({ page, app }) => {
  await page.goto(`${app}#/picks?id=demo-momentum`);
  const card = page.locator(".picks-main");
  const total = Number(/\d+/.exec(await card.getByRole("heading").innerText())![0]);
  const { name, lines } = await exported(page, card);
  expect(name).toBe("演示：20 日动量前 10-选股-2025-12-31.csv");
  expect(lines[0]).toBe("名次,代码,名称,角色,综合分,20 日动量 值,20 日动量 百分位,20 日动量 贡献,目标权重（%）,触顶");
  expect(lines).toHaveLength(total + 1);
  expect(lines[1]).toMatch(/^1,\d{6}\.S[HZ],演示\d+,入选,[\d.]+,[\d.-]+,[\d.]+,[\d.]+,10,$/);
  await expect(card.getByRole("status")).toHaveText(`已导出，浏览器开始下载，共 ${total} 行`);
  const list = card.locator(".tbl-wrap");
  await list.evaluate((e) => (e.scrollTop = 600));
  await page.waitForTimeout(300); // the place is noted once the scrolling has ended
  await list.getByRole("link").nth(20).click();
  await expect(page).toHaveURL(/#\/stock\//);
  await page.goBack();
  await expect.poll(() => list.evaluate((e) => e.scrollTop)).toBe(600);
  // Another day, and back: the form says the day whose picks are shown.
  const day = page.getByLabel("决策日");
  await day.fill("2025-06-03");
  await page.getByRole("button", { name: "选股", exact: true }).click();
  await expect(page.getByRole("heading", { name: "漏斗 · 2025-06-03" })).toBeVisible();
  await page.goBack();
  await expect(day).toHaveValue("2025-12-31");
});

test("a backtest with too little money says that nothing was bought and why; the tab chosen is kept while a stock is looked at", async ({ page, app }) => {
  await page.goto(`${app}#/backtest?use=demo-momentum`);
  const cash = page.getByLabel("初始资金", { exact: true });
  const start = page.getByRole("button", { name: "开始回测" });
  await cash.fill("一百万");
  await expect(start).toBeDisabled();
  await expect(page.getByRole("note", { name: "初始资金不对" })).toHaveText("初始资金要填一个大于 0 的数，例如 1000000。");
  await cash.fill("1,000");
  await page.getByLabel("开始日").fill("2020-01-01");
  await page.getByLabel("结束日").fill("2030-01-01");
  await expect(page.getByRole("note", { name: "数据的日期" })).toHaveText("本地数据从 2023-01-02 开始，回测也从这一天开始。本地数据到 2025-12-31，回测也到这一天为止。");
  await start.click();
  const note = page.getByRole("note", { name: "这次回测要注意" });
  await expect(note).toHaveText(/^下了 [\d,]+ 单，一单也没有成交，一直是现金。最多的原因是“不足一手”。初始资金是 1,000 元，分到每只股票上不够买一手。$/, { timeout: 60_000 });
  const daily = await exported(page, page.getByRole("region", { name: "回测结果" }));
  expect(daily.name).toMatch(new RegExp(`^${MOMENTUM}-每日净值-[\\d-]+\\.csv$`));
  expect(daily.lines[0]).toMatch(/^日期,净值,基准净值,/);
  expect(daily.lines[1]).toMatch(/^2023-01-02,1,1,0,0,1000,1000,0,0,0,0$/);
  await page.getByRole("tab", { name: "订单" }).click();
  await page.getByRole("button", { name: "只看被拒" }).click();
  const orders = await exported(page, page.getByRole("tabpanel"));
  expect(orders.name).toMatch(/-orders\.csv$/); // the backend's in a browser; the App suggests one of the page's
  expect(orders.lines[0]).toMatch(/^成交日,代码,名称,方向,状态,[^,]+,成交股数,/);
  expect(orders.lines[1]).toMatch(/^2023-[\d-]+,\d{6}\.S[HZ],演示\d+,买,未成交,\d+,0,.*,不足一手$/);
  await page.locator(".vtbl tbody tr.clickable").first().click();
  await expect(page).toHaveURL(/#\/stock\//);
  await page.goBack();
  await expect(page.getByRole("tab", { name: "订单" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("button", { name: "只看被拒" })).toHaveAttribute("aria-pressed", "true");
});

test("a condition is added, set and removed with the keyboard alone", async ({ page, app }) => {
  await page.goto(`${app}#/strategy?id=demo-momentum`);
  const add = page.getByRole("button", { name: "＋ 添加条件", exact: true });
  await add.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("搜索字段")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("搜索字段")).toBeFocused();
  await page.keyboard.type("收盘价");
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("数值")).toBeFocused();
  await page.keyboard.type("20");
  await expect(page.getByLabel("条件名")).toHaveValue("收盘价大于 20元");
  await page.getByRole("button", { name: "删除这一条" }).focus();
  await page.keyboard.press("Enter");
  await expect(add).toBeFocused();
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存"); // as it was
});
