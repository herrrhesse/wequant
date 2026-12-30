// The choices of the forms send what the backend accepts: each one is chosen on the page and really used, since a value
// it refuses shows only then. And what a result or a comparison calls a setting, one it has no name for included.
import { readFileSync } from "node:fs";
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./fixtures";


const STAMP = Date.now();
const factor = { name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 };
const RANGE = { start: "2024-03-01", end: "2024-06-28" };
const contract = JSON.parse(readFileSync(new URL("../contract/app-models.schema.json", import.meta.url), "utf8")) as { $defs: { ExecutionSpec: { properties: Record<"price" | "delisting", { enum: string[] }> } } };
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
  // The demo data has no prices of 中证500, which a backtest with it says.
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

test("strategy editor: the line in the bar brings a section under it, and says what is set and where something is to be corrected", async ({ page, request, consoleErrors }) => {
  const id = await saved(request, "六段", { top_n: 5 });
  await page.setViewportSize({ width: 1024, height: 800 });
  await page.goto(`#/strategy?id=${id}`);
  const line = page.getByRole("navigation", { name: "跳到" });
  const market = page.getByRole("region", { name: "大盘条件" });
  await expect(market).not.toBeInViewport();
  await line.getByRole("button", { name: "大盘：没有设" }).click();
  await expect(market.getByRole("heading")).toBeInViewport();
  await market.getByRole("checkbox").first().check();
  await expect(line.getByRole("button", { name: "大盘：已设" })).toBeVisible();
  await line.getByRole("button", { name: "筛选：没有设" }).click();
  const filters = page.getByRole("region", { name: "筛选条件" });
  await filters.getByRole("button", { name: "＋ 公式条件" }).click();
  await expect(line.getByRole("button", { name: "筛选：已设" })).toBeVisible();
  await filters.getByLabel("公式", { exact: true }).fill("CLOSE > (");
  await line.getByRole("button", { name: "大盘：已设" }).click();
  await expect(filters).not.toBeInViewport();
  await line.getByRole("button", { name: "筛选：有 1 处要改" }).click();
  await expect(filters.getByLabel("公式", { exact: true })).toBeInViewport();
  const [bar, first] = [await page.locator(".strat-bar").boundingBox(), await filters.boundingBox()];
  expect(first!.y).toBeGreaterThan(bar!.y + bar!.height); // under the bar, not behind it
  expect(bar!.height).toBeLessThan(125); // two lines, in a window as narrow as the App's can be
  // The refused formula, logged by Chrome.
  expect(consoleErrors.splice(0).filter((e) => !e.includes("422"))).toEqual([]);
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

/** The page's unsaved draft, as left in the browser. */
const draft = (page: Page, d: Record<string, unknown>) => page.addInitScript((v) => sessionStorage.getItem("left") ?? (sessionStorage.setItem("left", "1"), localStorage.setItem("wequant.strategy.draft", v)), JSON.stringify(d));

/** What an earlier version saved, and the draft it could leave of it: with a formula no weighting used. */
const kept = {
  pool: { index: "000300.SH", exclude_st: true, min_list_days: 60 },
  filters: [
    { name: "价格", expr: ["GT", "close", 1], enabled: false },
    { name: "组", mode: "any", conditions: [{ name: "甲", expr: { text: "C > 2 { 注释 }", period: "week" } }, { name: "乙", expr: ["LT", "close", 500] }] },
  ],
  factors: [factor, { name: "公式因子", expr: { text: "C/REF(C,5)-1", period: "day" }, prefer: "low", weight: 0.5 }],
  top_n: 19,
  backups: 3,
  hold_rank: 30,
  period: "month",
  max_weight: 0.2,
  band: 0.1,
  weighting: "equal",
  sell: { mode: "rebalance", stop_loss: 0.1, max_hold_days: 40 },
};
const left = { ...kept, top_n: 20, formula: { text: "1/C", period: "day" } };
// Only the unused formula goes; everything else stays as it was left.
const mended = { ...left, formula: null };

test("strategy editor: a draft an earlier version left with a formula beside 等权 saves as it is on opening, of a saved strategy or a new one; a formula in use stays", async ({ page, request }) => {
  /** Open the strategy page on this draft of a new strategy. The editor open before writes its own draft when its check
   * answers, which may be late: it is left first. */
  const openNew = async (d: Record<string, unknown>) => {
    await page.goto("#/backtest");
    await expect(page.locator(".strat-bar")).toHaveCount(0);
    await page.evaluate((v) => localStorage.setItem("wequant.strategy.draft", v), JSON.stringify({ id: null, ...d }));
    await page.goto("#/strategy?new=1");
    await expect(page.locator("#s-name")).toHaveValue(d.name as string);
  };
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem("wequant.strategy.draft")!) as { id: string | null; name: string; spec: unknown });
  // The backend has never saved such a strategy: only a draft can be one.
  expect((await request.post("api/strategy_save", { data: { strategy: left, name: `不收-${STAMP}` } })).status()).toBe(422);
  const id = await saved(request, "旧草稿", kept);
  await draft(page, { id, name: `旧草稿-${STAMP}`, spec: left, errors: 1 });
  await page.goto(`#/strategy?id=${id}`);
  const state = page.locator(".strat-bar .state");
  const save = page.locator(".strat-bar").getByRole("button", { name: "保存", exact: true });
  await expect(state).toHaveText("草稿：有未保存的修改");
  expect(await stored()).toMatchObject({ id, name: `旧草稿-${STAMP}` });
  expect((await stored()).spec).toEqual(mended);
  await save.click();
  await expect(state).toHaveText("已保存");
  expect((await (await request.post("api/strategy_show", { data: { id } })).json()).strategy).toMatchObject({ top_n: 20, weighting: "equal", formula: null });
  // A new strategy's.
  await openNew({ name: `新的旧草稿-${STAMP}`, spec: { ...left, top_n: 21 }, errors: 1 });
  await save.click();
  await expect(state).toHaveText("已保存");
  // A formula in use is no leftover: that draft stays whole.
  const used = { ...left, top_n: 22, weighting: "formula" };
  await openNew({ name: "用着公式", spec: used });
  await expect(page.locator("#loc-formula textarea")).toHaveValue("1/C");
  await expect(save).toBeEnabled();
  expect((await stored()).spec).toEqual(used);
});

test("新建回测: a draft an earlier version left with a formula beside 等权 is taken, without the formula", async ({ page, request }) => {
  const id = await saved(request, "旧草稿回测", kept);
  await draft(page, { id, name: `旧草稿回测-${STAMP}`, spec: left, errors: 1 });
  // Straight to 回测: the draft still has the count of errors of the check of then.
  await page.goto("#/backtest?use=draft");
  const form = page.getByRole("region", { name: "新建回测" });
  await expect(form.getByRole("button", { name: "开始回测" })).toBeEnabled();
  await expect(form.getByRole("note", { name: "为什么不能回测" })).toHaveCount(0);
  await form.getByLabel("开始日").fill(RANGE.start);
  await form.getByLabel("结束日").fill(RANGE.end);
  const started = page.waitForRequest("**/api/jobs_start");
  await form.getByRole("button", { name: "开始回测" }).click();
  expect((await started).postDataJSON().request.strategy).toEqual(mended);
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 90_000 });
});

test.describe("errors", () => {
  // The backend refuses the drafts below on purpose.
  test.use({ allowConsole: [/status of 422/] });
  test("strategy editor: an error no control shows is said at the top in the backend's words, one folded away until it is unfolded; one beside its control is said only there", async ({ page, request }) => {
    const spec = { pool: { index: "000300.SH", stocks: { codes: ["600000.SH"] } }, factors: [factor], top_n: 10, hold_rank: 5, band: -1 };
    /** What the backend says of the draft: each error's place and words. */
    const said = async (s: object) => ((await (await request.post("api/strategy_validate", { data: { strategy: s } })).json()).detail as { loc: string[]; hint: string }[]).map((d) => [d.loc.slice(1).join("."), d.hint]);
    const [[bandAt, bandText]] = (await said(spec)) as [[string, string]];
    expect(bandAt).toBe("band");
    await draft(page, { id: null, name: "有错的草稿", spec });
    await page.goto("#/strategy?new=1");
    const state = page.locator(".strat-bar .state");
    const top = page.getByRole("list", { name: "要改的地方" }).getByRole("listitem");
    const trade = page.getByRole("region", { name: "交易与仓位" });
    // Its field is folded away under 高级; unfolded, the error is there and not at the top, and folded, back again.
    await expect(state).toHaveText("有 1 处要改");
    await expect(top).toHaveText([bandText]);
    const more = trade.getByRole("button", { name: /^高级/ });
    await more.click();
    await expect(trade.locator("#loc-band .err-text")).toHaveText(bandText);
    await expect(top).toHaveCount(0);
    await more.click();
    await expect(top).toHaveText([bandText]);
    // That one mended, the backend finds the next: one with no control of its own, and one beside its control.
    await more.click();
    await trade.locator("#loc-band input").fill("20");
    await expect(state).toHaveText("有 2 处要改");
    const next = Object.fromEntries(await said({ ...spec, band: 0.2 }));
    expect(Object.keys(next).sort()).toEqual(["hold_rank", "pool.stocks"]);
    await expect(trade.locator("#loc-hold_rank .err-text")).toHaveText(next["hold_rank"]!);
    await expect(top).toHaveText([next["pool.stocks"]!]);
    // Errors of a newer backend, without Chinese words: what it says, with the field's name where it has one.
    await page.route("**/api/strategy_validate", async (route) => {
      const response = await route.fetch();
      await route.fulfill({ response, json: { ...(await response.json()), detail: ["pool", "new_field"].map((at) => ({ code: "new_rule", message: `a new rule of ${at}`, loc: ["strategy", at], path: [], position: null, hint: null })) } });
    });
    await trade.locator("#loc-band input").fill("30");
    await expect(top).toHaveText(["股票池：a new rule of pool", "a new rule of new_field"]);
  });
});
