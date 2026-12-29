// The ready-made price condition beside 剔除退市整理期, and what a group that turned a stock away read of it.
import type { APIRequestContext } from "@playwright/test";
import type { StrategySpec } from "../src/api/types.gen";
import { expect, test } from "./fixtures";

const factors: StrategySpec["factors"] = [{ name: "收盘", expr: "close" }];

async function saved(request: APIRequestContext, strategy: StrategySpec): Promise<string> {
  const answer = await request.post("api/strategy_save", { data: { strategy, name: `条件提示 ${Date.now()}` } });
  return (await answer.json()).id;
}

test("strategy: the price condition is added in one click, and no longer offered then", async ({ page, request }) => {
  await page.goto(`#/strategy?id=${await saved(request, { factors, top_n: 5 })}`);
  await expect(page.getByText("这个选项挡不住")).toBeVisible();
  const add = page.getByRole("button", { name: "加上条件：收盘价不低于 1 元" });
  await add.click();
  await expect(add).toHaveCount(0);
  await expect(page.locator(".cond")).toHaveCount(1);
  await expect(page.locator(".strat-aside .funnel")).toContainText("收盘价不低于 1 元");
  await expect(page.locator(".state.dirty")).toBeVisible();
});

test("picks and 查股票: a stock a group turned away shows the value and the requirement of each condition", async ({ page, request }) => {
  const dear = { name: "收盘价大于 30 元", expr: ["GT", "close", 30] };
  const cheap = { name: "收盘价小于 10 元", expr: ["LT", "close", 10] };
  const id = await saved(request, { filters: [{ name: "贵的或便宜的", mode: "any", conditions: [dear, cheap] }], factors, top_n: 5 });
  await page.goto(`#/picks?id=${id}`);
  await page.getByRole("button", { name: /贵的或便宜的/ }).click();
  const words = /^收盘价大于 30 元 ✗ [\d.]+ 元，要求大于 30 元；收盘价小于 10 元 ✗ [\d.]+ 元，要求小于 10 元$/;
  const row = page.getByRole("table", { name: "被剔除的股票" }).locator("tbody tr").first();
  await expect(row.locator("td.sub")).toHaveText(words);
  // The strategy page's 查股票 says the same of it.
  const code = /\d{6}\.(SH|SZ)/.exec(await row.innerText())![0];
  await page.goto(`#/strategy?id=${id}`);
  await page.getByRole("textbox", { name: "查股票" }).fill(code);
  await expect(page.locator(".lookup .num")).toHaveText(words);
});
