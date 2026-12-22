// The choices of the forms send what the backend accepts: each one is chosen on the page and really used, since a value
// it refuses shows only then. And what a result or a comparison calls a setting, one it has no name for included.
import { readFileSync } from "node:fs";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";

test.skip(!withApi, "needs the API");

const STAMP = Date.now();
const factor = { name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 };
const RANGE = { start: "2024-03-01", end: "2024-06-28" };
const contract = JSON.parse(readFileSync(new URL("../contract/service-models.schema.json", import.meta.url), "utf8")) as { $defs: { ExecutionSpec: { properties: Record<"price" | "delisting", { enum: string[] }> } } };
const accepted = contract.$defs.ExecutionSpec.properties;
const DELISTING: Record<string, string> = { auto: "按原因自动", write_down: "减记", sell_at_last_close: "按最后收盘价卖出", hold: "照旧持有" };

async function saved(request: APIRequestContext, name: string, more: Record<string, unknown>): Promise<string> {
  return (await (await request.post("api/strategy_save", { data: { strategy: { pool: { index: "000300.SH" }, factors: [factor], ...more }, name: `${name}-${STAMP}` } })).json()).id;
}
/** 运行信息 of a run: the settings it was made with (developer mode). */
async function setting(page: Page, name: string) {
  const info = page.getByRole("region", { name: "更多结果" });
  await info.getByRole("tab", { name: "运行信息" }).click();
  return info.locator("dl.info-grid > div", { has: page.locator("dt", { hasText: new RegExp(`^${name}$`) }) }).locator("dd");
}

test("新建回测: the form offers the settings the backend accepts, a backtest runs with each 退市处理, and the result and the comparison call each by the form's name", async ({ page, request }) => {
  test.setTimeout(240_000);
  const id = await saved(request, "选项", { top_n: 16 });
  await page.goto(`#/backtest?use=${id}`);
  await page.locator(".pref-btn.dev").click();
  const form = page.getByRole("region", { name: "新建回测" });
  await form.getByLabel("开始日").fill(RANGE.start);
  await form.getByLabel("结束日").fill(RANGE.end);
  await form.getByRole("button", { name: /^高级/ }).click();
  const options = (label: string) => form.getByLabel(label, { exact: true }).evaluate((x) => [...(x as HTMLSelectElement).options].map((o) => [o.value, o.text] as const));
  const delisting = await options("退市处理");
  const price = await options("成交价");
  const benchmark = await options("基准");
  expect(Object.fromEntries(delisting)).toEqual(DELISTING);
  expect(delisting.map(([v]) => v).sort()).toEqual([...accepted.delisting.enum].sort());
  expect(price.map(([v]) => v).sort()).toEqual([...accepted.price.enum].sort());
  expect(benchmark.map(([v]) => v)).toEqual(["", "000300.SH", "000905.SH"]);
  // The demo data has no prices of 中证 500, which a backtest with it says.
  const priced = benchmark.filter(([v]) => v !== "000905.SH");
  // The four backtests go through both prices, and with and without a benchmark, too.
  const runs: string[] = [];
  for (const [i, [value, name]] of delisting.entries()) {
    const [p] = price[i % price.length]!;
    const [b] = priced[i % priced.length]!;
    await form.getByLabel("退市处理", { exact: true }).selectOption(value);
    await form.getByLabel("成交价", { exact: true }).selectOption(p);
    await form.getByLabel("基准", { exact: true }).selectOption(b);
    const answer = page.waitForResponse("**/api/jobs_start");
    await form.getByRole("button", { name: "开始回测" }).click();
    expect((await answer).status(), `退市处理 ${value}`).toBe(200);
    await expect.poll(() => new URL(page.url()).hash.match(/run=([0-9a-f]+)/)?.[1] ?? runs.at(-1), { timeout: 90_000 }).not.toBe(runs.at(-1));
    const run = new URL(page.url()).hash.match(/run=([0-9a-f]+)/)![1]!;
    runs.push(run);
    const made = await (await request.post("api/runs_show", { data: { id: run } })).json();
    expect(made.execution).toMatchObject({ delisting: value, price: p });
    expect(made.benchmark).toBe(b || null);
    await expect(await setting(page, "退市处理")).toHaveText(name);
  }
  const row = page.getByRole("region", { name: "比较" }).getByRole("region", { name: "设置不同" }).locator("tbody tr").filter({ hasText: "退市处理" });
  for (const [i, [value]] of delisting.entries()) {
    if (i === 0) continue;
    await page.goto(`#/backtest?run=${runs[0]}&cmp=${runs[0]},${runs[i]}`);
    await expect(row.locator("td")).toHaveText(["退市处理", DELISTING.auto!, DELISTING[value]!]);
  }
});

test("a setting, an order's side and its status without a name (a run of a newer version) show as they are, in the result and in the comparison", async ({ page, request }) => {
  const id = await saved(request, "新值", { top_n: 17 });
  const run = async (execution: Record<string, unknown>) => {
    const job = await (await request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id }, ...RANGE, execution, save: true } } })).json();
    await expect.poll(async () => (await (await request.post("api/jobs_show", { data: { id: job.id } })).json()).state, { timeout: 90_000 }).toBe("succeeded");
    return (await (await request.post("api/jobs_result", { data: { id: job.id } })).json()).run_id as string;
  };
  const known = await run({});
  const newer = await run({ delisting: "hold" });
  await page.route("**/api/runs_show", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    if (body.id === newer) {
      body.execution = { ...body.execution, delisting: "new_way", price: "new_price" };
      body.data = { ...body.data, anomalies: "new_mode" };
    }
    await route.fulfill({ response, json: body });
  });
  await page.route("**/api/runs_orders", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.rows[0] = { ...body.rows[0], side: "new_side", status: "new_status" };
    await route.fulfill({ response, json: body });
  });
  await page.goto(`#/backtest?run=${newer}&cmp=${known},${newer}`);
  await page.locator(".pref-btn.dev").click();
  await expect(page.getByRole("region", { name: "比较" }).getByRole("region", { name: "设置不同" }).locator("tbody tr")).toHaveText(["成交价开盘价new_price", "退市处理按原因自动new_way"]);
  await expect(await setting(page, "退市处理")).toHaveText("new_way");
  await expect(await setting(page, "成交价")).toHaveText("new_price");
  await expect(page.getByRole("region", { name: "更多结果" }).locator("dd", { hasText: "new_mode" })).toHaveCount(1);
  await page.getByRole("region", { name: "更多结果" }).getByRole("tab", { name: "订单" }).click();
  const order = page.getByRole("region", { name: "更多结果" }).locator("table tbody tr").first();
  await expect(order).toContainText("new_side");
  await expect(order).toContainText("new_status");
});

test("strategy editor 权重: from 公式 to another the strategy still checks and saves, and 公式 again brings the same formula back", async ({ page, request }) => {
  const id = await saved(request, "权重", { top_n: 18, weighting: "formula", formula: { text: "1/C", period: "day" } });
  const now = async () => (await (await request.post("api/strategy_show", { data: { id } })).json()).strategy as { weighting: string; formula: { text: string } | null };
  await page.goto(`#/strategy?id=${id}`);
  const card = page.getByRole("region", { name: "交易与仓位" });
  const weighting = card.getByRole("group", { name: "权重", exact: true });
  const save = page.locator(".strat-bar").getByRole("button", { name: "保存", exact: true });
  const state = page.locator(".strat-bar .state");
  for (const [name, code] of [["等权", "equal"], ["按综合分", "score"]] as const) {
    await weighting.getByRole("button", { name }).click();
    await expect(save).toBeEnabled();
    await save.click();
    await expect(state).toHaveText("已保存");
    expect(await now()).toMatchObject({ weighting: code, formula: null });
  }
  // Saving mounts the page anew; without that, the formula of before comes back.
  await weighting.getByRole("button", { name: "公式" }).click();
  await expect(card.locator("#loc-formula textarea")).not.toHaveValue("");
  await card.locator("#loc-formula textarea").fill("2/C");
  await card.locator("#loc-formula textarea").blur();
  await weighting.getByRole("button", { name: "等权" }).click();
  await expect(card.locator("#loc-formula")).toHaveCount(0);
  await weighting.getByRole("button", { name: "公式" }).click();
  await expect(card.locator("#loc-formula textarea")).toHaveValue("2/C");
  await expect(save).toBeEnabled();
  await save.click();
  await expect(state).toHaveText("已保存");
  expect(await now()).toMatchObject({ weighting: "formula", formula: { text: "2/C" } });
});

test.describe("a draft of an earlier version", () => {
  // The backend refuses the draft as it is.
  test.use({ allowConsole: [/status of 422/] });
  test("strategy editor 权重: a draft left with a formula beside 等权 says so there, and 等权 again mends it", async ({ page }) => {
    const spec = { pool: { index: "000300.SH" }, factors: [factor], top_n: 19, weighting: "equal", formula: { text: "1/C", period: "day" } };
    await page.addInitScript((s) => localStorage.setItem("wequant.strategy.draft", JSON.stringify({ id: null, name: "旧草稿", spec: s })), spec);
    await page.goto("#/strategy?new=1");
    const card = page.getByRole("region", { name: "交易与仓位" });
    const save = page.locator(".strat-bar").getByRole("button", { name: "保存", exact: true });
    await expect(card.getByText(/权重公式只在选了/)).toBeVisible();
    await expect(save).toBeDisabled();
    await card.getByRole("group", { name: "权重", exact: true }).getByRole("button", { name: "等权" }).click();
    await expect(card.getByText(/权重公式只在选了/)).toHaveCount(0);
    await expect(save).toBeEnabled();
  });
});
