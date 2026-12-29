// F8 end-to-end flows on the demo home. They assert rules, never the synthetic numbers.
import { mkdirSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import type { APIRequestContext, Locator, Page, Route } from "@playwright/test";
import type { CodeCheck, CodeIssue, ErrorDetail } from "../src/api/types.gen";
import { asPython } from "./backend";
import { expect, rust, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { type Job, replay } from "./replayJobs";

// Locally a run stops at its first failure; on CI every test runs, so one failure does not hide the ones after it
// (a failed test's worker restarts and beforeAll runs again for the rest).
test.describe.configure({ mode: process.env.CI ? "default" : "serial" });
test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();
const NAME = `e2e-${STAMP}`;
let preset = "";

const spec = {
  pool: { index: "000300.SH", exclude_st: true },
  filters: [{ name: "20 日平均成交额大于 0.3亿元", expr: ["GT", ["MA", "amount", 20], 30000000] }],
  factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }],
  top_n: 5,
  backups: 2,
};

// The preset goes to the demo home, whichever test the hook runs for: a hook takes the options of the first test it
// runs for, so with only the first-run setup chosen (-g), or a worker restarted before one of its tests on CI, a
// relative URL would save it into the setup's empty folder, which is then no longer empty.
test.beforeAll(async ({ request }, testInfo) => {
  const demo = new URL("api/strategy_save", testInfo.project.use.baseURL).href;
  const saved = await (await request.post(demo, { data: { strategy: spec, name: `e2e-preset-${STAMP}` } })).json();
  preset = saved.id;
});

const blur = (page: Page) => page.keyboard.press("Tab");

/** Make a folder in the folder dialog and choose it, waiting at each step, so a failure says where it stopped (the
 * folder opened, empty, the button usable, the dialog closed). */
async function makeAndChoose(d: Locator, parent: string, name: string) {
  await d.getByLabel("新文件夹名称").fill(name);
  await d.getByRole("button", { name: "新建文件夹" }).click();
  await expect(d.getByLabel("文件夹路径")).toHaveValue(join(parent, name));
  await expect(d.getByText("这里没有子文件夹。")).toBeVisible();
  const choose = d.getByRole("button", { name: "选择这个文件夹" });
  await expect(choose).toBeEnabled();
  await choose.click();
  await expect(d).toBeHidden();
}

test.describe("an invalid strategy on purpose", () => {
  // The wrong field below is sent as typed: the backend refuses it (422, logged by Chrome) and the page locates it.
  test.use({ allowConsole: [/status of 422/] });

  test("strategy: a wrong field is located on its row, the fix brings the preview back, saving twice keeps one history entry", async ({ page }) => {
    await page.goto("#/strategy?new=1");
    // A new strategy opens without errors: no marks, and the preview says how to go on.
    await expect(page.locator(".strat-aside .funnel")).toBeVisible();
    await expect(page.locator(".has-err")).toHaveCount(0);
    await expect(page.locator(".strat-aside").getByText("添加一个打分因子")).toBeVisible();
    await page.getByLabel("策略名称").fill(NAME);
    await page.getByRole("button", { name: "＋ 添加因子" }).click();
    await expect(page.locator(".strat-aside table tbody tr").first()).toBeVisible();
    await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
    await page.getByRole("button", { name: /自定义公式/ }).click();
    const formula = page.getByLabel("公式", { exact: true });
    await formula.fill("MA(AMOUT,5)>MA(AMOUNT,20)");
    await blur(page);
    // The backend's error points at that condition; the row is marked and its formula editor says what is wrong, in
    // Chinese, at the place (said once: not again under the row).
    await expect(page.locator(".cond.has-err")).toHaveCount(1);
    await expect(page.locator(".cond.has-err").getByRole("alert", { name: "公式有问题" })).toContainText(/第 1 行第 4 列：不认识 AMOUT/);
    await expect(page.locator(".cond.has-err .err-text")).toHaveCount(0);
    await expect(page.locator(".state.errors")).toBeVisible();
    await formula.fill("MA(AMOUNT,5)>MA(AMOUNT,20)");
    await blur(page);
    await expect(page.locator(".has-err")).toHaveCount(0);
    await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
    await page.getByRole("button", { name: "保存", exact: true }).click();
    await expect(page).toHaveURL(/#\/strategy\?id=/);
    await page.getByRole("button", { name: "修改历史" }).click();
    await expect(page.locator(".hist-list button")).toHaveCount(1);
    // Unchanged content cannot make a second entry.
    await expect(page.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
    await expect(page.locator(".hist-list button")).toHaveCount(1);
  });
});

test("strategy preview: an edit shows updating at once and updated after; results stay on the right; rows and funnel steps light each other", async ({ page }) => {
  await page.goto(`#/strategy?id=${preset}`);
  const row = page.locator("#loc-filters-0");
  const status = page.locator(".strat-aside .pv-status");
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
  await expect(status).not.toHaveText(/正在更新/);
  // The editing column carries no result numbers.
  await expect(page.locator(".strat-main")).not.toContainText(/剩余 \d+ 只|单独剔除|命中 \d+ 只|剩 \d+ 只/);
  // A factor's column holds its percentile (100 the best), and says so; 选股页 opens the saved strategy while it is
  // unchanged, as 回测 does, and the draft once it is changed.
  const picks = page.getByRole("region", { name: "入选名单" });
  await expect(picks.locator("thead th").filter({ hasText: "20 日涨跌幅" })).toHaveText("20 日涨跌幅 百分位");
  await expect(picks.getByRole("link", { name: "选股页 ›" })).toHaveAttribute("href", new RegExp(`id=${preset}`));
  await row.getByLabel("数值").fill("3");
  await expect(status).toHaveText("正在更新预览…");
  await expect(status).toHaveText(/已更新/);
  await expect(picks.getByRole("link", { name: "选股页 ›" })).toHaveAttribute("href", /draft=1/);
  await expect(page.locator(".strat-main")).not.toContainText(/剩余 \d+ 只|单独剔除|命中 \d+ 只|剩 \d+ 只/);
  await row.hover();
  await expect(page.locator(".strat-aside .funnel button[aria-pressed=true]")).toContainText("20 日平均成交额");
});

test("strategy: the backend's no-ST warning shows a note beside 剔除 ST", async ({ page }) => {
  await page.route("**/api/screen", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    body.warnings = [...(body.warnings ?? []), { code: "st_unknown", text: "", params: { known_share: 0 } }];
    await route.fulfill({ response: res, json: body });
  });
  await page.goto(`#/strategy?id=${preset}`);
  await expect(page.locator("[data-step=exclude_st]")).toContainText("这份数据没有 ST 记录");
});

test("strategy to backtest: no run button or last run here; 回测 opens the form with this strategy and filled dates, and the run opens", async ({ page, request }) => {
  const cal = await (await request.post("api/data_calendar", { data: {} })).json();
  await page.goto(`#/strategy?id=${preset}`);
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
  await expect(page.getByRole("button", { name: "运行回测" })).toHaveCount(0);
  await expect(page.getByText("最近一次回测")).toHaveCount(0);
  // Unchanged: the saved strategy is chosen.
  await page.locator(".strat-bar").getByRole("link", { name: "回测" }).click();
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue(preset);
  await page.goBack();
  // Changed and unsaved: the draft is chosen, with the note.
  await page.locator("#loc-filters-0").getByLabel("数值").fill("0.5");
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await page.locator(".strat-bar").getByRole("link", { name: "回测" }).click();
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue("__draft");
  await expect(page.getByText("未保存的改动也会用于这次回测")).toBeVisible();
  await expect(page.getByLabel("开始日")).toHaveValue(cal.first);
  await expect(page.getByLabel("结束日")).toHaveValue(cal.last);
  await expect(page.getByLabel("初始资金")).not.toHaveValue("");
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  await expect(page.locator(".current-tag")).toHaveCount(1);
});

test("backtest: a running job's card stays across pages and shows 已取消 after cancel", async ({ page }) => {
  // The job's states come from the backend's job list; here they are played back so the run stays in progress.
  let state = "running";
  const job = () => ({
    id: 990001, kind: "backtest", state, request: { saved: { id: preset } }, data_version: 1, data_version_name: "", position: null,
    fraction: 0.4, stage: state === "running" ? "backtest" : "cancelled", params: { day: "2024-06-28", done: 120, total: 300, equity: 1000000 },
    text: "", error: null, created_at: new Date().toISOString(), started_at: new Date().toISOString(), ended_at: null, seq: 1,
  });
  await page.route("**/api/jobs_list", (r) => r.fulfill({ json: { jobs: [job()], limit: 1 } }));
  await page.route("**/api/jobs_show", (r) => r.fulfill({ json: job() }));
  await page.route("**/api/jobs/990001/events?*", (r) => r.fulfill({ status: 200, headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(job())}\n\n` }));
  await page.route("**/api/jobs_cancel", (r) => {
    state = "cancelled";
    return r.fulfill({ json: job() });
  });
  await page.goto("#/backtest");
  const card = page.getByRole("region", { name: "正在回测" });
  await expect(card).toContainText("正在回测");
  await page.goto("#/data");
  await page.goto("#/backtest");
  await expect(card).toContainText("正在回测");
  await expect(card.locator(".progress")).toBeVisible();
  await card.getByRole("button", { name: "取消" }).click();
  await expect(card).toContainText("已取消");
});

test("today: a strategy shown on today appears there; hiding a block keeps it hidden after a reload", doesNotNeed("expr_indicators", "screen"), async ({ page }) => {
  await page.goto(`#/strategy?id=${preset}`);
  await page.locator(".strat-bar label.switch").click();
  await expect(page.getByRole("switch", { name: "在今日显示" })).toBeChecked();
  await page.goto("#/");
  await expect(page.locator(".follow-card", { hasText: `e2e-preset-${STAMP}` })).toBeVisible();
  await expect(page.getByRole("region", { name: "最近的回测" })).toBeVisible();
  await page.getByRole("button", { name: "自定义" }).click();
  await page.getByRole("dialog", { name: "自定义今日页" }).getByLabel("最近的回测").uncheck();
  await expect(page.getByRole("region", { name: "最近的回测" })).toHaveCount(0);
  await page.reload();
  await expect(page.locator(".follow-card").first()).toBeVisible();
  await expect(page.getByRole("region", { name: "最近的回测" })).toHaveCount(0);
});

test("picks: each level's reject list has the funnel's count; a weight change makes a variant that resets", async ({ page }) => {
  await page.goto(`#/picks?id=${preset}`);
  const levels = page.locator(".picks-funnel .funnel button:not([disabled])");
  await expect(levels.first()).toBeVisible();
  const n = await levels.count();
  expect(n).toBeGreaterThan(0);
  const kinds = new Set<boolean>();
  for (let i = 0; i < n; i++) {
    const level = levels.nth(i);
    const out = ((await level.locator(".funnel-out").textContent()) ?? "").replace(/\D/g, "");
    await level.click();
    const rejects = page.getByRole("table", { name: "被剔除的股票" });
    await expect(rejects.locator("tbody tr")).toHaveCount(Number(out));
    // 实际值和要求 only where some row has one (the backend gives none for steps such as 剔除 ST).
    const valued = (await rejects.locator("thead th").allInnerTexts()).includes("实际值和要求");
    if (valued) expect((await rejects.locator("tbody tr td:nth-child(3)").allInnerTexts()).some((t) => t.trim() !== "")).toBe(true);
    else await expect(rejects.locator("tbody tr").first().locator("td")).toHaveCount(2);
    kinds.add(valued);
    await level.click();
  }
  expect([...kinds].sort()).toEqual([false, true]);
  await page.getByRole("button", { name: "临时调整" }).click();
  await page.getByLabel("20 日涨跌幅 权重").fill("4");
  await expect(page.getByText("未保存的变体")).toBeVisible();
  await page.getByRole("button", { name: "还原" }).click();
  await expect(page.getByText("未保存的变体")).toHaveCount(0);
});

test.describe("a link to a strategy no longer saved", () => {
  // The backend answers 404 for it, which Chrome logs.
  test.use({ allowConsole: [/status of 404/] });
  test("picks: the selector says （没有这个策略） rather than show another strategy or the draft, beside the backend's reason", async ({ page }) => {
    await page.goto("#/picks?id=s-00000000");
    await expect(page.getByLabel("策略", { exact: true }).locator("option:checked")).toHaveText("（没有这个策略）");
    await expect(page.getByRole("alert")).toContainText("没有这个策略");
  });
});

test("backtest: default settings run; metrics show a value or a reason; a picked day opens; rerun is identical", async ({ page }) => {
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(preset);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  // The form is first and the run records are last, with the results between them.
  await expect(page.getByRole("region", { name: "回测结果" })).toBeVisible();
  const order = await page.locator("main > section").evaluateAll((els) => els.map((e) => e.getAttribute("aria-label")));
  const blocks = order.filter((l) => l !== "数据状态");
  expect(blocks[0]).toBe("新建回测");
  expect(blocks.indexOf("回测结果")).toBeGreaterThan(0);
  expect(blocks[blocks.length - 1]).toBe("运行记录");
  const tiles = page.locator(".kpis").first().locator(".stat");
  await expect(tiles.first()).toBeVisible();
  for (const tile of await tiles.all()) {
    const value = (await tile.locator(".stat-v").textContent()) ?? "";
    if (value.trim() === "—") await expect(tile.locator(".stat-s")).not.toBeEmpty();
  }
  const chart = page.getByRole("img", { name: "净值曲线" });
  await chart.scrollIntoViewIfNeeded();
  const box = (await chart.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.6, box.y + 100);
  await expect(page).toHaveURL(/day=\d{4}-\d{2}-\d{2}/);
  await expect(page.getByTestId("day")).toBeVisible();
  await page.getByRole("tab", { name: "订单" }).click();
  await expect(page.getByRole("region", { name: "订单" })).toBeVisible();
  await page.getByRole("tab", { name: "运行信息" }).click();
  await page.getByRole("button", { name: "重跑并逐字节比对" }).click();
  await expect(page.getByTestId("rerun")).toContainText("逐字节一致", { timeout: 90_000 });
  // The backend's rerun details are technical English: not on the ordinary page.
  expect(await page.getByRole("region", { name: "重跑核对" }).innerText()).not.toMatch(/[A-Za-z]{3,}/);
});

test("backtest orders: the pager says it is reading until the first page comes; a rejection reason asks for the rejected orders and says it is picked out of the page shown, with its count over the run", async ({ page }) => {
  const runs = await (await page.request.post("api/runs_list", { data: { limit: 1 } })).json();
  const run = (runs.rows[0]?.id as string | undefined) ?? (await apiRun(page.request));
  // Played back over the real run: 1300 orders, 1200 of them rejected for two reasons, so three pages of 500.
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  const asked: { status: string | null; offset: number }[] = [];
  await page.route("**/api/runs_show", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    body.orders = { total: 1300, filled: 100, partial: 0, rejected: 1200, rejected_by_reason: { lot: 1000, limit_up: 200 }, forced: {} };
    await route.fulfill({ response: res, json: body });
  });
  await page.route("**/api/runs_orders", async (route) => {
    const req = route.request().postDataJSON();
    const offset = req.offset ?? 0;
    asked.push({ status: req.status ?? null, offset });
    await held;
    // The real run's first order, whatever its status, as the row played back.
    const { status: _status, ...any } = req;
    const res = await route.fetch({ postData: JSON.stringify({ ...any, offset: 0 }) });
    const body = await res.json();
    const total = req.status === "rejected" ? 1200 : 1300;
    const rows = Array.from({ length: Math.min(500, total - offset) }, (_, i) => ({ ...body.rows[0], status: "rejected", shares: 0, reason: i % 5 === 0 ? "limit_up" : "lot" }));
    await route.fulfill({ response: res, json: { ...body, total, offset, limit: 500, rows } });
  });
  await page.goto(`#/backtest?run=${run}`);
  await page.getByRole("tab", { name: "订单" }).click();
  const orders = page.getByRole("region", { name: "订单" });
  const pager = orders.getByLabel("订单分页");
  await expect(pager).toHaveText("正在读取…");
  await expect(orders.getByRole("button", { name: "下一页" })).toBeDisabled();
  release();
  await expect(pager).toHaveText("第 1–500 条，共 1300 条");
  await orders.getByLabel("原因").selectOption({ label: "涨停买不进" });
  await expect(orders.getByRole("button", { name: "只看被拒" })).toHaveAttribute("aria-pressed", "true");
  await expect(pager).toHaveText("第 1–500 条（共 1200 条）里原因是“涨停买不进”的有 100 条；这个原因一共 200 条，分在各页，翻页查看");
  expect(asked.at(-1)).toEqual({ status: "rejected", offset: 0 });
  await expect(orders.locator("tbody tr").first()).toBeVisible();
  await orders.getByRole("button", { name: "下一页" }).click();
  await expect(pager).toContainText("第 501–1000 条（共 1200 条）");
  await orders.getByRole("button", { name: "上一页" }).click();
  await expect(pager).toContainText("第 1–500 条（共 1200 条）");
  await expect(orders.getByRole("button", { name: "上一页" })).toBeDisabled();
  // Back to every reason and every order, then the rejected alone (pages already read come from the cache).
  await orders.getByLabel("原因").selectOption({ label: "全部原因" });
  await orders.getByRole("button", { name: "全部", exact: true }).click();
  await expect(orders.getByRole("button", { name: "全部", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(pager).toHaveText("第 1–500 条，共 1300 条");
  await orders.getByRole("button", { name: "只看被拒" }).click();
  await expect(orders.getByRole("button", { name: "只看被拒" })).toHaveAttribute("aria-pressed", "true");
  await expect(pager).toHaveText("第 1–500 条，共 1200 条");
});

test("data: the page opens with its sections", async ({ page }) => {
  await page.goto("#/data");
  await expect(page.getByRole("region", { name: "导入时的改动" })).toBeVisible();
  await expect(page.getByRole("region", { name: "存储位置" })).toContainText("交易日历");
  // The demo home holds every stock from its first day: nothing to widen, said in small print instead of a button.
  const scope = page.getByRole("region", { name: "数据范围" });
  await expect(scope).toContainText("已包含沪深全部股票");
  await expect(scope.getByRole("button", { name: "扩大数据范围…" })).toHaveCount(0);
  await page.goto("#/data?extend=1");
  await expect(scope.getByRole("group", { name: "要补进来的股票" })).toHaveCount(0);
});

test("ordinary pages show no developer details: no curl, hashes, decision numbers, code names or English text", async ({ page }) => {
  const runs = await (await page.request.post("api/runs_list", { data: { limit: 1 } })).json();
  const run = runs.rows[0] as { id: string; end: string } | undefined;
  const pages = ["#/", "#/setup", `#/strategy?id=${preset}`, `#/strategy?view=list`, "#/strategy?new=pick", `#/picks?id=${preset}`, "#/backtest", "#/data", "#/stock/600030.SH"];
  // A run with a day open, and a stock with a run's orders on it.
  if (run) pages.push(`#/backtest?run=${run.id}`, `#/backtest?run=${run.id}&day=${run.end}`, `#/stock/600030.SH?run=${run.id}&date=${run.end}&from=day`);
  for (const at of pages) {
    await page.goto(at);
    await page.reload();
    await page.waitForLoadState("networkidle");
    // Hash routes load their data after the page itself: give the requests time to finish.
    await page.waitForTimeout(1500);
    await page.waitForLoadState("networkidle");
    // What folds away counts too (the stock page's 数据来源 once held commands): every <details> opened.
    await page.evaluate(() => document.querySelectorAll("details").forEach((d) => (d.open = true)));
    // Folder paths and file column names are literal text, not page text.
    await page.evaluate(() => document.querySelectorAll('.path, [translate="no"]').forEach((e) => e.remove()));
    const text = await page.locator("body").innerText();
    expect(text, at).not.toMatch(/curl/);
    expect(text, at).not.toMatch(/\b[0-9a-f]{16}\b/);
    expect(text, at).not.toMatch(/[A-Za-z]{4,} [a-z]{3,} [a-z]{3,} [a-z]{3,}/);
    expect(text, at).not.toMatch(/\bD\d+\b/);
    expect(text, at).not.toMatch(/\b[SF]\d+\.\d+\b/);
    // The commands behind a card are offered in developer mode only.
    await expect(page.getByRole("button", { name: "复制命令" }), at).toHaveCount(0);
    expect(text, at).not.toMatch(/\b[a-z]+_[a-z_]+\b/);
  }
});

test("stock page: a day opened from a backtest has bars before and after it, and the note says its range ends early; the last day, as the picks open it, ends the view without empty days after it", async ({ page, request }) => {
  const cal = await (await request.post("api/data_calendar", { data: {} })).json();
  const dates = cal.dates as string[];
  const last = cal.last as string;
  const chart = page.locator("[data-view-to]");
  const note = page.locator(".stock-title + .note");
  const view = async () => ({ from: (await chart.getAttribute("data-view-from")) ?? "", to: (await chart.getAttribute("data-view-to")) ?? "", blank: Number(await chart.getAttribute("data-view-blank")) });
  // The last trading day: the last bar ends the view, at most a bar's room after it (no weeks of empty days).
  await page.goto(`#/stock/600030.SH?date=${last}&from=picks`);
  await expect(chart).toHaveAttribute("data-view-to", last);
  expect((await view()).blank).toBeLessThanOrEqual(2);
  await expect(note).toContainText(`最新一根 K 线 ${last}`);
  // A day in the middle of the data: months of bars before it (what led to the decision) and after it.
  const mid = dates[Math.floor(dates.length / 2)]!;
  const before = dates[dates.indexOf(mid) - 100]!;
  await page.goto(`#/stock/600030.SH?date=${mid}&from=day`);
  await expect.poll(async () => { const v = await view(); return v.from <= before && v.to > mid; }).toBe(true);
  await expect(note).toContainText("这段区间的最后一根 K 线");
  await expect(note).not.toContainText(last);
});

test("search: from every page a stock found by part of its name opens with its name in the title and no English page name", async ({ page, request }) => {
  const found = await (await request.post("api/data_securities", { data: { query: "600030", limit: 1 } })).json();
  const name = found.rows[0]?.name as string | null;
  test.skip(!name, "the demo home has no names");
  // Five stock pages in a row; on a cold machine each may build its panels first.
  test.setTimeout(120_000);
  for (const at of ["#/", `#/strategy?id=${preset}`, "#/backtest", `#/picks?id=${preset}`, "#/data"]) {
    await page.goto(at);
    await page.getByLabel("搜索股票").fill(name!.slice(0, -1));
    // Every wait has its own limit, so a failure names the step and the page it started from.
    await expect(page.getByRole("listbox", { name: "搜索股票" }), `search results from ${at}`).toBeVisible({ timeout: 20_000 });
    await page.getByRole("option", { name: new RegExp(name!) }).click({ timeout: 20_000 });
    await expect(page, `stock page from ${at}`).toHaveURL(/#\/stock\/600030\.SH/, { timeout: 20_000 });
    await expect(page.locator(".stock-title"), `stock title from ${at}`).toContainText(name!, { timeout: 30_000 });
    await expect(page.locator("body"), `source from ${at}`).not.toContainText(/从[a-z]+打开/);
  }
  await page.goto(`#/picks?id=${preset}`);
  await expect(page.locator(".picks-main .stock-ref b").first()).not.toHaveText(/^\d{6}\.(SH|SZ)$/);
});

test("picks with no saved strategy: the draft is computed; with no draft either, an empty state", async ({ page }) => {
  await page.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [] } }));
  await page.addInitScript((s) => localStorage.setItem("wequant.strategy.draft", JSON.stringify({ id: null, name: "草稿", spec: s })), spec);
  await page.goto("#/picks");
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue("__draft");
  await expect(page.locator(".picks-main tbody tr").first()).toBeVisible();
  await page.evaluate(() => localStorage.removeItem("wequant.strategy.draft"));
  await page.context().clearCookies();
  const fresh = await page.context().newPage();
  await fresh.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [] } }));
  await fresh.goto("#/picks");
  await expect(fresh.getByText("还没有策略")).toBeVisible();
  await fresh.close();
});

test("the scrollbar's room is always kept: a page growing taller does not shift sideways", doesNotNeed("expr_indicators", "screen"), async ({ page }) => {
  // The test browser hides scrollbars, so the rule itself is checked: the page and the strategy preview keep the room.
  await page.goto("#/strategy?new=1");
  await expect(page.locator(".strat-aside")).toBeVisible();
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).scrollbarGutter)).toBe("stable");
  expect(await page.locator(".strat-aside").evaluate((e) => getComputedStyle(e).scrollbarGutter)).toBe("stable");
});

test("navigation order: 今日, 策略, 回测, 选股, 数据", async ({ page }) => {
  await page.goto("#/");
  await expect(page.getByRole("navigation", { name: "主导航" }).getByRole("link")).toHaveText(["今日", "策略", "回测", "选股", "数据"]);
});

test("storage: an old version in use is announced and one click goes back; a pinned version says so; a run exports and imports", async ({ page }) => {
  await page.goto("#/data");
  const versions = page.getByRole("region", { name: "版本历史" });
  const older = versions.locator(".version-row").nth(1);
  await older.getByRole("button", { name: "切换到这个版本使用" }).click();
  const notice = page.getByRole("region", { name: "正在使用旧版本" });
  await expect(notice).toBeVisible();
  await notice.getByRole("button", { name: "回到最新版本" }).click();
  await expect(notice).toHaveCount(0);
  await older.getByRole("button", { name: "固定" }).click();
  await expect(older.getByText("已固定")).toBeVisible();
  await older.getByRole("button", { name: "取消固定" }).click();
  await expect(older.getByText("已固定")).toHaveCount(0);

  await page.goto("#/backtest");
  const list = page.getByRole("region", { name: "运行记录" });
  const rows = list.locator("tbody tr");
  await expect(rows.first()).toBeVisible();
  const download = page.waitForEvent("download");
  await rows.first().getByRole("button", { name: "导出" }).click();
  const file = await (await download).path();
  const name = (await download).suggestedFilename();
  expect(name).toMatch(/\.wqrun$/);
  await rows.first().getByRole("button", { name: "保留" }).click();
  await expect(rows.first().getByRole("button", { name: "已保留" })).toBeVisible();
  await expect(rows.first().getByRole("button", { name: "删除" })).toBeDisabled();
  await page.locator('input[type=file][accept=".wqrun"]').setInputFiles({ name, mimeType: "application/octet-stream", buffer: (await import("node:fs")).readFileSync(file) });
  await expect(list.getByRole("status")).toHaveText("这里已经有这条记录了，没有改动");
  // Not kept any more it is deleted, and its file brings it back into the list.
  const id = name.replace(".wqrun", "");
  await expect(page).toHaveURL(new RegExp(`run=${id}`));
  const row = list.locator("tbody tr[aria-selected=true]");
  const when = await row.locator("td").nth(7).innerText();
  await row.getByRole("button", { name: "已保留" }).click();
  await expect(list.getByRole("status")).toHaveText("已取消保留");
  page.once("dialog", (d) => void d.accept());
  await row.getByRole("button", { name: "删除" }).click();
  await expect(list.getByRole("status")).toHaveText("已删除");
  await expect(page).not.toHaveURL(/run=/);
  await page.locator('input[type=file][accept=".wqrun"]').setInputFiles({ name, mimeType: "application/octet-stream", buffer: (await import("node:fs")).readFileSync(file) });
  await expect(list.getByRole("status")).toHaveText("已导入回测存档");
  await expect(page).toHaveURL(new RegExp(`run=${id}`));
  await expect(row.locator("td").nth(7)).toHaveText(when);
});

test("a strategy saved with an index no longer offered opens and shows it as an old option", async ({ page, request }) => {
  const old = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, pool: { index: "000906.SH", exclude_st: true } }, name: `e2e-old-index-${STAMP}` } })).json();
  await page.goto(`#/strategy?id=${old.id}`);
  const scope = page.locator("[data-step=index]");
  await expect(scope).toContainText("旧选项");
  await expect(scope.getByRole("button", { pressed: true })).toHaveCount(1);
  // Warnings name the index, never its code.
  await expect(page.locator(".strat-bar .warn-list")).toBeVisible();
  await expect(page.locator("main")).not.toContainText("000906");
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
});

test("backtest results follow the chosen strategy: its latest run, or an empty state when it has none", async ({ page, request }) => {
  // Different content from the preset: runs belong to every saved strategy with the same content.
  const fresh = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 4 }, name: `e2e-unrun-${STAMP}` } })).json();
  await page.goto(`#/backtest?use=${fresh.id}`);
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result).toContainText("这个策略还没有回测过");
  await page.getByLabel("策略", { exact: true }).selectOption(preset);
  await expect(result.locator(".card-head h2").first()).toHaveText(`e2e-preset-${STAMP}`);
  const rows = page.getByRole("region", { name: "运行记录" }).locator("tbody tr");
  await rows.last().click();
  await expect(rows.last().locator(".current-tag")).toBeVisible();
});

test("empty pages say what to do next, and their buttons go there", async ({ page }) => {
  await asPython(page); // for the data page's problems to decide on, which the App has not
  await page.route("**/api/runs_list", (r) => r.fulfill({ json: { total: 0, offset: 0, limit: 100, rows: [] } }));
  await page.goto("#/");
  await page.getByRole("region", { name: "最近的回测" }).getByRole("link", { name: "去回测" }).click();
  await expect(page).toHaveURL(/#\/backtest/);
  await page.unroute("**/api/runs_list");
  await page.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [] } }));
  await page.goto("#/strategy?view=list");
  await page.reload(); // the list was read on the first page: a new address alone does not read it again
  // The one the empty list offers; the page's head has one too.
  await page.getByRole("region", { name: "我的策略" }).locator(".empty").getByRole("link", { name: /新建策略/ }).click();
  await expect(page).toHaveURL(/#\/strategy\?new=pick/);
  await page.getByRole("button", { name: /^空白策略/ }).click();
  await expect(page).toHaveURL(/#\/strategy\?new=1/);
  await page.unroute("**/api/strategy_list");
  await page.route("**/api/screen", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    await route.fulfill({ response: res, json: { ...body, rows: [] } });
  });
  await page.goto(`#/picks?id=${preset}`);
  await page.getByRole("link", { name: "去策略页调整" }).click();
  await expect(page).toHaveURL(/#\/strategy/);
  await page.goto("#/data");
  await expect(page.getByRole("region", { name: "数据问题" }).locator(".empty")).toBeVisible();
});

test("help: each strategy section explains itself in a small popover from its ?, closed by a click elsewhere or Escape; no one-line summary, no how-to hints; backtest metrics explain themselves on hover", async ({ page }) => {
  await page.goto(`#/strategy?id=${preset}`);
  const buttons = page.locator(".strat-main").getByRole("button", { name: "这是什么" });
  // 范围, 筛选条件, 排名打分, 交易与仓位, 卖出规则.
  await expect(buttons).toHaveCount(5);
  await expect(buttons.first()).toHaveText("?");
  const pop = page.getByRole("tooltip");
  await buttons.nth(1).click();
  await expect(pop).toHaveCount(1);
  await expect(pop).toContainText("门槛");
  // A click elsewhere closes it; so does Escape.
  await page.getByRole("heading", { name: /筛选条件/ }).click();
  await expect(pop).toHaveCount(0);
  await buttons.nth(0).click();
  await expect(pop).toContainText("先圈定从哪些股票里挑");
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  await expect(page.locator(".summary")).toHaveCount(0);
  await expect(page.locator(".strat-main")).not.toContainText(/右边|鼠标/);
  await page.goto("#/backtest");
  const tile = page.locator(".kpis").first().locator(".stat").first();
  await expect(tile).toHaveAttribute("data-tip", /\S+：\S+/);
});

test("stock pool: built by search, paste, file and index, with unreadable items listed; a strategy previews and backtests on it; a changed pool is taken on request", async ({ page, request }) => {
  test.setTimeout(120_000);
  const names = await (await request.post("api/data_securities", { data: { query: "6000", limit: 3 } })).json();
  const [a, b, c] = names.rows as { code: string; name: string | null }[];
  await page.goto(`#/strategy?id=${preset}`);
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
  await page.locator("[data-step=index]").getByRole("button", { name: "自定义名单" }).click();
  await page.getByRole("button", { name: "新建", exact: true }).click();
  const d = page.getByRole("dialog", { name: "编辑股票池" });
  await d.getByLabel("股票池名称").fill(`e2e-pool-${STAMP}`);
  // Search
  await d.getByLabel("添加股票").fill(a!.code.slice(0, 6));
  await d.getByRole("option").first().click();
  // Paste, with two items that cannot be read
  await d.getByRole("button", { name: "粘贴一批" }).click();
  await d.getByLabel("粘贴股票清单").fill(`${b!.code}\nXYZ999\n不存在的股票`);
  await d.getByRole("button", { name: "加入名单" }).click();
  await expect(d.getByLabel("没能识别的项")).toContainText("XYZ999");
  await expect(d.getByLabel("没能识别的项")).toContainText("不存在的股票");
  // File
  await d.locator('input[type=file]').setInputFiles({ name: "pool.csv", mimeType: "text/csv", buffer: Buffer.from(`代码\n${c!.code}\n`) });
  await expect(d.getByRole("table", { name: "股票池名单" }).locator("tbody tr")).toHaveCount(3);
  // The file's header line is skipped, not counted among the items that could not be read.
  await expect(d.getByText("跳过了表头：代码")).toBeVisible();
  await expect(d.getByLabel("没能识别的项")).toHaveCount(0);
  // Index
  await d.getByRole("button", { name: /从沪深300添加/ }).click();
  await expect(d.getByRole("status")).toContainText("成分日期");
  const total = Number(((await d.getByText(/共 \d+ 只/).textContent()) ?? "").replace(/\D/g, ""));
  expect(total).toBeGreaterThan(3);
  await d.getByRole("button", { name: "保存" }).click();
  await expect(page.locator(".pool-picker")).toContainText(`（${total} 只）`);
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  // The list is the scope itself: the funnel has no separate step for it.
  await expect(page.locator(".strat-aside .funnel")).not.toContainText("自定义名单");
  // Change the pool: one stock less; the strategy keeps its list until asked.
  await page.getByRole("button", { name: "编辑", exact: true }).click();
  const e = page.getByRole("dialog", { name: "编辑股票池" });
  await e.locator("tbody tr").first().click();
  await e.getByRole("button", { name: "删除选中" }).click();
  await e.getByRole("button", { name: "保存" }).click();
  await expect(page.locator(".pool-picker")).toContainText("股票池已有改动");
  await expect(page.locator(".pool-picker")).toContainText(`（${total} 只）`);
  await page.getByRole("button", { name: "更新为最新名单" }).click();
  await expect(page.locator(".pool-picker")).toContainText(`来自股票池“e2e-pool-${STAMP}”（${total - 1} 只）`);
  await expect(page.locator(".pool-picker")).not.toContainText("股票池已有改动");
  // Backtest on the pool (the unsaved draft)
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await page.locator(".strat-bar").getByRole("link", { name: "回测" }).click();
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue("__draft");
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 90_000 });
  await expect(page.getByRole("region", { name: "回测结果" })).toBeVisible();
});

interface Template {
  id: string;
  name: string;
  description: string;
  strategy: { filters: unknown[]; factors: { name: string }[]; top_n: number };
}
const strategyCount = async (page: Page) => ((await (await page.request.post("api/strategy_list", { data: {} })).json()).rows as unknown[]).length;

test("修改历史: an older version compares with now part by part; 恢复这一版 puts it back as an unsaved change, 撤销 takes that back, and saving it makes a new version", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const name = `e2e-history-${STAMP}`;
  const first = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 8 }, id: first.id, name } });
  await page.goto(`#/strategy?id=${first.id}`);
  const hold = page.getByLabel("持有", { exact: true });
  const state = page.locator(".strat-bar .state");
  await expect(hold).toHaveValue("8");
  await expect(state).toHaveText("已保存");
  await page.getByRole("button", { name: "修改历史" }).click();
  const history = page.getByRole("region", { name: "修改历史" });
  const versions = history.locator(".hist-list button");
  await expect(versions).toHaveCount(2);
  await expect(versions.first()).toContainText("当前保存的");
  // The newest is the one saved now: nothing to compare, nothing to restore.
  await expect(history.getByText("和现在一样。")).toBeVisible();
  await expect(history.getByRole("button", { name: "恢复这一版" })).toHaveCount(0);
  // The older one: the part that differs, then and now, in the backend's words.
  await versions.nth(1).click();
  const diff = history.locator(".hist-diff");
  await expect(diff).toHaveCount(1);
  await expect(diff.locator(".was")).toContainText("5");
  await expect(diff.locator(".now")).toContainText("8");
  await history.getByRole("button", { name: "恢复这一版" }).click();
  await expect(hold).toHaveValue("5");
  // Its content is an older saved version of this strategy, but not the one saved now: unsaved, and 回测 runs it.
  await expect(state).toHaveText("草稿：有未保存的修改");
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeEnabled();
  await expect(page.locator(".strat-bar a.btn.acc")).toHaveAttribute("href", /use=draft/);
  // 撤销 takes the restore back as one edit.
  await page.getByRole("button", { name: "↶ 撤销" }).click();
  await expect(hold).toHaveValue("8");
  await expect(state).toHaveText("已保存");
  // Restored and saved: a third version, current, with the old content.
  await versions.nth(1).click();
  await history.getByRole("button", { name: "恢复这一版" }).click();
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state).toHaveText("已保存");
  await expect(hold).toHaveValue("5");
  // The page opens the new version afresh, history closed.
  await page.getByRole("button", { name: "修改历史" }).click();
  await expect(versions).toHaveCount(3);
  await expect(versions.first()).toContainText("当前保存的");
  const shown = await (await request.post("api/strategy_show", { data: { id: first.id } })).json();
  expect(shown.strategy.top_n).toBe(5);
  expect(shown.n).toBe(3);
});

test("修改历史: versions whose files do not read (the App's strategy_versions) are listed with the backend's reason and cannot be picked, those not in rows by their number; with none, nothing is said", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const name = `e2e-history-unreadable-${STAMP}`;
  const first = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  for (const top_n of [6, 7, 8]) await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n }, id: first.id, name } });
  const history = page.getByRole("region", { name: "修改历史" });
  const items = history.locator(".hist-list > *");
  const open = async () => {
    await page.goto(`#/strategy?id=${first.id}`);
    await page.reload();
    await page.getByRole("button", { name: "修改历史" }).click();
    await expect(items).toHaveCount(4);
  };
  // The answer as it is, without the field: every version can be picked.
  await open();
  await expect(history.locator(".hist-list button")).toHaveCount(4);
  await expect(history.locator(".hist-bad")).toHaveCount(0);
  // The 4th (the one saved now) does not read and is in rows; the 2nd neither, and is only in the field.
  const hints = { 4: "〔后端〕这一版的文件读不出来。", 2: "〔后端〕这一版的文件不见了。" };
  await page.route("**/api/strategy_versions", async (route) => {
    const body = await (await route.fetch()).json();
    const rows = (body.rows as { n: number }[]).filter((r) => r.n !== 2);
    await route.fulfill({ json: { ...body, rows, unreadable: [{ n: 2, hint: hints[2] }, { n: 4, hint: hints[4] }] } });
  });
  const asked: unknown[] = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/strategy_show")) asked.push((r.postDataJSON() as { n?: number }).n ?? null);
  });
  await open();
  await expect(items.nth(0)).toContainText("当前保存的");
  await expect(items.nth(0)).toContainText(hints[4]);
  await expect(items.nth(2)).toHaveText(`第 2 版${hints[2]}`);
  for (const i of [0, 2]) {
    await expect(items.nth(i)).toHaveClass("hist-bad");
    await expect(items.nth(i).locator("button, a, input")).toHaveCount(0);
  }
  await expect(history.locator(".hist-list button")).toHaveCount(2);
  // The newest that reads is compared at first; the others that read are picked and restored as before.
  await expect(items.nth(1)).toHaveAttribute("aria-pressed", "true");
  const diff = history.locator(".hist-diff");
  await expect(diff).toHaveCount(1);
  await expect(diff.locator(".was")).toContainText("7");
  await items.nth(3).click();
  await expect(diff).toHaveCount(1);
  await expect(diff.locator(".was")).toContainText("5");
  await history.getByRole("button", { name: "恢复这一版" }).click();
  await expect(page.getByLabel("持有", { exact: true })).toHaveValue("5");
  // The versions that do not read are never asked for (null: the strategy as the page opens it).
  expect([...new Set(asked)]).toEqual([null, 3, 1]);
  // With no version that reads there is nothing to compare, and it is not "还没保存过".
  await page.unroute("**/api/strategy_versions");
  await page.route("**/api/strategy_versions", async (route) => {
    const body = await (await route.fetch()).json();
    await route.fulfill({ json: { ...body, rows: [], unreadable: [1, 2, 3, 4].map((n) => ({ n, hint: hints[4] })) } });
  });
  await open();
  await expect(history.locator(".hist-bad")).toHaveCount(4);
  await expect(history.getByText("还没保存过。")).toHaveCount(0);
  await expect(history.getByText(/的快照和现在相比/)).toHaveCount(0);
});

test.describe("修改历史 that fails to read", () => {
  // The failures are on purpose; Chrome logs each.
  test.use({ allowConsole: [/status of 500/] });

  test("says so: a version not read is not compared as having nothing in it, nor the list as empty; one that reads can still be restored", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
    const first = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-history-failed-${STAMP}` } })).json();
    await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 8 }, id: first.id } });
    const history = page.getByRole("region", { name: "修改历史" });
    const versions = history.locator(".hist-list button");
    const diff = history.locator(".hist-diff");
    const fail = (route: Route) => route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } });
    await page.goto(`#/strategy?id=${first.id}`);
    // The older version: held while read, then failing.
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    await page.route("**/api/strategy_show", async (route) => {
      if ((route.request().postDataJSON() as { n?: number }).n !== 1) return route.fallback();
      await gate;
      await fail(route);
    });
    await page.getByRole("button", { name: "修改历史" }).click();
    await expect(history.getByText("和现在一样。")).toBeVisible();
    await versions.nth(1).click();
    await expect(history.getByText("正在读取…")).toBeVisible();
    await expect(diff).toHaveCount(0);
    release();
    await expect(history.getByRole("alert")).toBeVisible();
    await expect(history.getByText("正在读取…")).toHaveCount(0);
    await expect(diff).toHaveCount(0);
    await expect(history.getByRole("button", { name: "恢复这一版" })).toHaveCount(0);
    await page.unroute("**/api/strategy_show");
    // The version reads, the summaries do not: no comparison, but it can be restored.
    await page.route("**/api/strategy_summary", fail);
    await page.reload();
    await page.getByRole("button", { name: "修改历史" }).click();
    await versions.nth(1).click();
    await expect(history.getByRole("alert")).toBeVisible();
    await expect(diff).toHaveCount(0);
    await expect(history.getByText("和现在一样。")).toHaveCount(0);
    await history.getByRole("button", { name: "恢复这一版" }).click();
    await expect(page.getByLabel("持有", { exact: true })).toHaveValue("5");
    // The list itself.
    await page.route("**/api/strategy_versions", fail);
    await page.reload();
    await page.getByRole("button", { name: "修改历史" }).click();
    await expect(history.getByRole("alert")).toBeVisible();
    await expect(history.getByText("还没保存过。")).toHaveCount(0);
  });
});

test("修改历史 in code: 恢复这一版 puts the older text in the editor as one edit Ctrl+Z takes back, and saving it makes a new version", doesNotNeed("screen"), async ({ page, request }) => {
  const older = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;
  const newer = older.replace(`"top_n": 6`, `"top_n": 7`);
  const name = `e2e-history-code-${STAMP}`;
  const first = await (await request.post("api/strategy_save", { data: { code: older, name } })).json();
  await request.post("api/strategy_save", { data: { code: newer, id: first.id, name } });
  await page.goto(`#/strategy?id=${first.id}`);
  const box = page.getByRole("textbox", { name: "策略代码" });
  const state = page.locator(".strat-bar .state");
  await expect(box).toHaveValue(newer);
  await expect(state).toHaveText("已保存");
  await page.getByRole("button", { name: "修改历史" }).click();
  const history = page.getByRole("region", { name: "修改历史" });
  const versions = history.locator(".hist-list button");
  await expect(versions).toHaveCount(2);
  await versions.nth(1).click();
  await history.getByRole("button", { name: "恢复这一版" }).click();
  await expect(box).toHaveValue(older);
  await expect(state).toHaveText("草稿：有未保存的修改");
  await expect(page.locator(".strat-bar a.btn.acc")).toHaveAttribute("href", /use=draft/);
  await box.focus();
  await page.keyboard.press("Control+z");
  await expect(box).toHaveValue(newer);
  await expect(state).toHaveText("已保存");
  await history.getByRole("button", { name: "恢复这一版" }).click();
  await expect(box).toHaveValue(older);
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state).toHaveText("已保存");
  const shown = await (await request.post("api/strategy_show", { data: { id: first.id } })).json();
  expect(shown.code).toBe(older);
  expect(shown.n).toBe(3);
});

// What reading a saved version says beside the check of its content (strategy_show's warnings): a rebuilt meta.json,
// versions whose files do not read (version_unreadable, the App's own), an older format, recompiled formulas.
const READ_NOTES = [
  { code: "meta_rebuilt", text: "meta.json disagreed with the version files on 1 versions; the files were read instead", params: { versions: 1 } },
  { code: "version_unreadable", text: "2 version files cannot be read and were left out: 2、3", params: { count: 2, versions: "2、3" } },
];
const READ_SENTENCES = ["〔标签〕meta.json 和 1 个版本文件不一致，已按版本文件读取", "版本 2、3 的文件读不出来，已略过这些版本，其余版本照常读取"];

/** The labels as the App gives them (Python's, with the App's version_unreadable as wq's labels has it), meta_rebuilt's
 * template marked so that its sentence can only come from the labels; strategy_show with READ_NOTES added. */
async function withReadNotes(page: Page) {
  await page.route("**/api/labels", async (route) => {
    const labels = await (await route.fetch()).json();
    const own = { code: "version_unreadable", label: "版本文件读不出来", template: "版本 {versions} 的文件读不出来，已略过这些版本，其余版本照常读取", params: ["versions"], optional: {}, repeat: null };
    const rows = (labels.warnings as { code: string; template: string }[]).filter((w) => w.code !== own.code);
    labels.warnings = [...rows.map((w) => (w.code === "meta_rebuilt" ? { ...w, template: `〔标签〕${w.template}` } : w)), own];
    await route.fulfill({ json: labels });
  });
  await page.route("**/api/strategy_show", async (route) => {
    const shown = await (await route.fetch()).json();
    await route.fulfill({ json: { ...shown, warnings: [...shown.warnings, ...READ_NOTES] } });
  });
}

test("a saved strategy's own notes (strategy_show's warnings) show in the labels' words while the draft is that version: an edit takes them away, 撤销 brings them back", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const saved = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-read-notes-${STAMP}` } })).json();
  await withReadNotes(page);
  await page.goto(`#/strategy?id=${saved.id}`);
  const notes = page.getByRole("list", { name: "提示" });
  const hold = page.getByLabel("持有", { exact: true });
  await expect(hold).toHaveValue("5");
  for (const s of READ_SENTENCES) await expect(notes.getByText(s, { exact: true })).toBeVisible();
  // They are about the version as read: an edited draft is no longer that.
  await hold.fill("6");
  await blur(page);
  await expect(page.locator(".strat-bar .state")).toHaveText("草稿：有未保存的修改");
  for (const s of READ_SENTENCES) await expect(page.getByText(s, { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "↶ 撤销" }).click();
  await expect(hold).toHaveValue("5");
  for (const s of READ_SENTENCES) await expect(notes.getByText(s, { exact: true })).toBeVisible();
});

test("a saved code strategy's own notes show in the labels' words while the text is that version's; a change to the text takes them away", doesNotNeed("screen"), async ({ page, request }) => {
  const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;
  const saved = await (await request.post("api/strategy_save", { data: { code, name: `e2e-read-notes-code-${STAMP}` } })).json();
  await withReadNotes(page);
  await page.goto(`#/strategy?id=${saved.id}`);
  const box = page.getByRole("textbox", { name: "策略代码" });
  await expect(box).toHaveValue(code);
  const notes = page.getByRole("list", { name: "提示" });
  for (const s of READ_SENTENCES) await expect(notes.getByText(s, { exact: true })).toBeVisible();
  await box.focus();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" ");
  for (const s of READ_SENTENCES) await expect(page.getByText(s, { exact: true })).toHaveCount(0);
});

test.describe("a saved strategy that does not open", () => {
  // strategy_show refuses it (422, logged by Chrome); the page says why.
  test.use({ allowConsole: [/status of 422/] });

  test("says why with the backend's reason, the App's hint first, and offers 我的策略 and 新建", async ({ page, request }) => {
    const saved = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-not-open-${STAMP}` } })).json();
    // Python's answer for a version file changed by hand; the App's for a strategy a newer WeQuant saved.
    const changed = { code: "hash_mismatch", message: `${saved.id}@1 was changed after it was saved: its hash is no longer 0123456789abcdef`, loc: [], path: [], position: null, hint: null };
    const newer = `${saved.id} was saved by a newer WeQuant: its meta.json has format 2, this version reads format 1; update WeQuant to read it`;
    const newerDetail = { code: "saved_by_newer", message: newer, loc: ["id"], path: [], position: null, hint: "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看" };
    let detail: ErrorDetail = changed;
    await page.route("**/api/strategy_show", (route) => route.fulfill({ status: 422, json: { exit: 2, name: "USAGE", message: detail.message, detail: [detail], complete: true } }));
    await page.goto(`#/strategy?id=${saved.id}`);
    const problem = page.locator(".problem");
    await expect(problem.locator("strong")).toHaveText("打不开这个策略");
    await expect(problem.getByRole("listitem")).toHaveText("文件被改动：保存后的策略版本文件被手工改过");
    detail = newerDetail;
    await page.reload();
    await expect(problem.locator("strong")).toHaveText("打不开这个策略");
    await expect(problem.getByRole("listitem")).toHaveText(newerDetail.hint);
    await page.getByRole("link", { name: "我的策略", exact: true }).click();
    await expect(page).toHaveURL(/#\/strategy\?view=list$/);
    await page.goBack();
    await page.getByRole("link", { name: "新建", exact: true }).click();
    await expect(page).toHaveURL(/#\/strategy\?new=pick$/);
  });
});

test("strategy editor: 添加条件组 adds an any-of group the preview counts and 删除这一组 takes away; a factor's 越小越好 and the weighting buttons change the strategy; 另存为 saves all that as a copy and leaves the original", async ({ page, request }) => {
  const name = `e2e-editor-${STAMP}`;
  const original = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  await page.goto(`#/strategy?id=${original.id}`);
  const status = page.locator(".strat-aside .pv-status");
  await expect(status).toHaveText(/已更新/);
  const groups = page.locator(".strat-main .fgroup");
  await expect(groups).toHaveCount(1);
  // A group of one condition, any of: the funnel has a step for it.
  await page.getByRole("button", { name: "＋ 添加条件组" }).click();
  await expect(groups).toHaveCount(2);
  await expect(groups.nth(1).getByLabel("组内关系")).toHaveValue("any");
  const step = await groups.nth(1).getAttribute("data-step");
  expect(step).toBeTruthy();
  await expect(status).toHaveText(/已更新/);
  await expect(page.locator(".strat-aside .funnel .funnel-text").getByText(step!, { exact: true })).toHaveCount(1);
  // 删除这一组 on it, then 撤销 brings it back.
  await groups.nth(1).getByRole("button", { name: "删除这一组" }).click();
  await expect(groups).toHaveCount(1);
  await page.getByRole("button", { name: "↶ 撤销" }).click();
  await expect(groups).toHaveCount(2);
  // The factor's direction and the weighting.
  const prefer = page.getByRole("group", { name: "方向" }).first();
  await prefer.getByRole("button", { name: "越小越好" }).click();
  await expect(prefer.getByRole("button", { name: "越小越好" })).toHaveAttribute("aria-pressed", "true");
  const weighting = page.getByRole("group", { name: "权重", exact: true });
  await weighting.getByRole("button", { name: "按综合分" }).click();
  await expect(weighting.getByRole("button", { name: "按综合分" })).toHaveAttribute("aria-pressed", "true");
  await expect(weighting.getByRole("button", { name: "等权" })).toHaveAttribute("aria-pressed", "false");
  await expect(status).toHaveText(/已更新/);
  // 另存为: a new strategy named as a copy, opened; the original as it was.
  await page.getByRole("button", { name: "另存为" }).click();
  await expect(page).not.toHaveURL(new RegExp(`id=${original.id}`));
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
  const id = new URL(page.url()).hash.match(/id=([^&]+)/)![1];
  const copy = await (await request.post("api/strategy_show", { data: { id } })).json();
  expect(copy.name).toBe(`${name}（副本）`);
  expect(copy.strategy.filters).toHaveLength(2);
  expect(copy.strategy.filters[1].mode).toBe("any");
  expect(copy.strategy.factors[0].prefer).toBe("low");
  expect(copy.strategy.weighting).toBe("score");
  const before = await (await request.post("api/strategy_show", { data: { id: original.id } })).json();
  expect(before.n).toBe(1);
  expect(before.strategy.filters).toHaveLength(1);
  expect(before.strategy.factors[0].prefer).toBe("high");
});

test("new strategy: a template opens as an unsaved draft with its settings; nothing is saved by choosing; with nothing saved the page starts with the choice", async ({ page }) => {
  const templates = (await (await page.request.post("api/strategy_templates", { data: {} })).json()).rows as Template[];
  expect(templates.length).toBeGreaterThan(0);
  const before = await strategyCount(page);
  await page.goto("#/strategy?view=list");
  await page.getByRole("region", { name: "我的策略" }).getByRole("link", { name: "＋ 新建策略" }).click();
  await expect(page).toHaveURL(/new=pick/);
  const chooser = page.getByRole("region", { name: "新建策略" });
  // Every template the backend offers is a card with its description and key settings.
  await expect(chooser.getByRole("button", { name: /^模板：/ })).toHaveCount(templates.length);
  const t = templates.find((x) => x.strategy.filters.length > 0) ?? templates[0]!;
  const card = chooser.getByRole("button", { name: `模板：${t.name}` });
  await expect(card).toContainText(t.description);
  await expect(card).toContainText(`持有 ${t.strategy.top_n} 只`);
  await expect(card).toContainText(t.strategy.filters.length ? `筛选条件 ${t.strategy.filters.length} 条` : "不设筛选条件");
  await card.click();
  // An unsaved draft with the template's settings, previewed at once.
  await expect(page).toHaveURL(/new=1/);
  await expect(page.getByLabel("策略名称")).toHaveValue(t.name);
  await expect(page.locator(".state.never")).toBeVisible();
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await expect(page.locator(".strat-aside table tbody tr").first()).toBeVisible();
  expect(await strategyCount(page)).toBe(before);
  // Coming back offers to continue it; 空白策略 replaces it with an empty one.
  await page.locator(".strat-bar").getByRole("link", { name: "新建", exact: true }).click();
  await expect(chooser.getByRole("button", { name: "继续没保存的新策略" })).toContainText(t.name);
  await chooser.getByRole("button", { name: /^空白策略/ }).click();
  await expect(page.getByLabel("策略名称")).toHaveValue("新策略");
  await expect(page.locator(".strat-aside").getByText("添加一个打分因子")).toBeVisible();
  // With no saved strategy and nothing begun, the strategy page starts with the choice.
  await page.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [] } }));
  await page.goto("#/data");
  await page.evaluate(() => {
    localStorage.removeItem("wequant.strategy.draft");
    localStorage.removeItem("wequant.strategy.last");
  });
  await page.reload();
  await page.goto("#/strategy");
  await expect(page.getByRole("region", { name: "新建策略" })).toBeVisible();
  await page.unroute("**/api/strategy_list");
});

interface Indicator {
  form: unknown;
  label: string;
  help: string;
  category: string;
  kind: string;
  available: boolean;
  needs_merge: boolean;
  legacy: boolean;
}

test("indicators: the condition picker shows each one's name, category and explanation, browses by category, searches by name; the row keeps the explanation", async ({ page }) => {
  const rows = (await (await page.request.post("api/expr_indicators", { data: {} })).json()).rows as Indicator[];
  const cats = (await (await page.request.post("api/labels", { data: {} })).json()).indicator_categories as { code: string; label: string }[];
  const target = rows.find((r) => r.kind === "num" && r.available && !r.legacy && Array.isArray(r.form) && r.form[0] === "STD") ?? rows.find((r) => r.kind === "num" && r.available && Array.isArray(r.form))!;
  const catLabel = cats.find((c) => c.code === target.category)!.label;
  await page.goto("#/strategy?new=pick");
  await page.getByRole("button", { name: /^空白策略/ }).click();
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  const panel = page.locator(".add-panel");
  const card = panel.locator(".add-grid button").filter({ hasText: target.label });
  await expect(card.first()).toContainText(target.help);
  await expect(card.first().locator(".ind-cat")).toHaveText(catLabel);
  // No English reaches the page, also for indicators that cannot be used yet.
  expect(await panel.innerText()).not.toMatch(/[A-Za-z]{4,} [a-z]{3,} [a-z]{3,}/);
  const off = rows.find((r) => r.kind === "num" && !r.available && r.needs_merge && !r.legacy);
  if (off) {
    const offCard = panel.locator(".add-grid button").filter({ hasText: off.label });
    await expect(offCard).toBeDisabled();
    await expect(offCard).toContainText("BaoStock");
  }
  // Browse by category: only that category's indicators are listed.
  await panel.getByRole("group", { name: "指标分类" }).getByRole("button", { name: catLabel }).click();
  await expect.poll(async () => [...new Set(await panel.locator(".ind-cat").allTextContents())]).toEqual([catLabel]);
  // Search by name, across categories.
  await panel.getByRole("group", { name: "指标分类" }).getByRole("button", { name: "全部" }).click();
  const all = await panel.locator(".ind-cat").count();
  await panel.getByRole("textbox").fill(target.label);
  await expect(card.first()).toBeVisible();
  expect(await panel.locator(".ind-cat").count()).toBeLessThan(all);
  await card.first().click();
  // The new condition explains its indicator, and its menu is grouped by category.
  await expect(page.locator(".cond .cond-meta").first()).toContainText(`${target.label}：${target.help}`);
  await expect(page.locator(`.cond select optgroup[label="${catLabel}"]`).first()).toBeAttached();
});

// The data folder (存储位置). npm run e2e gives the serve its own settings folder and an empty scratch folder; the
// tests end on the demo home again.
const SCRATCH = process.env.WQ_E2E_SCRATCH ?? "";
const DEMO = process.env.WQ_DEMO_HOME ?? "";

test.describe("data folder", () => {
  test.skip(!SCRATCH || !DEMO, "needs npm run e2e's scratch folder");
  // Refusals answer 404, 409 or 422, which Chrome logs as failed resources.
  test.use({ allowConsole: [/status of 4(04|09|22)/] });

  const location = (page: Page) => page.getByRole("region", { name: "存储位置" });
  const dialog = (page: Page) => page.getByRole("dialog", { name: "选择数据存放的文件夹" });
  const open = async (page: Page, path: string) => {
    const d = dialog(page);
    await d.getByLabel("文件夹路径").fill(path);
    await d.getByLabel("文件夹路径").press("Enter");
    await expect(d.getByLabel("文件夹路径")).toHaveValue(path);
    await expect(d.getByRole("button", { name: "选择这个文件夹" })).toBeEnabled();
  };
  const choose = async (page: Page, path: string) => {
    await location(page).getByRole("button", { name: "更改位置…" }).click();
    await open(page, path);
    await dialog(page).getByRole("button", { name: "选择这个文件夹" }).click();
    await expect(location(page).locator(".loc-confirm")).not.toContainText("正在查看这个文件夹");
  };

  test("folder browser: opens beside the data folder, follows a typed path, up and breadcrumbs, makes a folder, explains refusals", async ({ page }) => {
    await page.goto("#/data");
    await expect(location(page).locator(".loc-path")).toHaveText(DEMO);
    await location(page).getByRole("button", { name: "更改位置…" }).click();
    const d = dialog(page);
    await expect(d.getByRole("listitem").filter({ hasText: basename(DEMO) }).first()).toContainText("现在的数据目录");
    await open(page, SCRATCH);
    await expect(d.getByText("这里没有子文件夹。")).toBeVisible();
    await d.getByLabel("新文件夹名称").fill("新的数据");
    await d.getByRole("button", { name: "新建文件夹" }).click();
    await expect(d.getByLabel("文件夹路径")).toHaveValue(join(SCRATCH, "新的数据"));
    await d.getByLabel("新文件夹名称").fill("a/b");
    await d.getByRole("button", { name: "新建文件夹" }).click();
    await expect(d.getByRole("alert")).toContainText("名称不能用");
    await d.getByRole("button", { name: "上一级" }).click();
    await expect(d.getByLabel("文件夹路径")).toHaveValue(SCRATCH);
    await expect(d.getByRole("listitem").filter({ hasText: "新的数据" })).toBeVisible();
    await d.getByRole("navigation", { name: "路径" }).getByRole("button", { name: basename(dirname(SCRATCH)), exact: true }).click();
    await expect(d.getByLabel("文件夹路径")).toHaveValue(dirname(SCRATCH));
    await d.getByLabel("文件夹路径").fill(join(SCRATCH, "没有这个"));
    await d.getByLabel("文件夹路径").press("Enter");
    await expect(d.getByRole("alert")).toContainText("没有这个文件夹");
    await expect(d.getByRole("button", { name: "选择这个文件夹" })).toBeDisabled();
    await d.getByRole("button", { name: "上一级" }).click();
    await expect(d.getByLabel("文件夹路径")).toHaveValue(SCRATCH);
    const places = (await (await page.request.post("api/fs_places", { data: {} })).json()).rows as { label: string; path: string }[];
    await d.getByLabel("位置").getByRole("button", { name: places[0]!.label, exact: true }).click();
    await expect(d.getByLabel("文件夹路径")).toHaveValue(places[0]!.path);
    await d.getByRole("button", { name: "取消" }).click();
    await expect(d).toBeHidden();
  });

  test("copy (the default), then move, then back to an existing data folder: each switch shows the new folder at once", async ({ page }) => {
    test.setTimeout(120_000);
    await page.goto("#/data");
    const loc = location(page);
    const modes = loc.getByRole("radiogroup", { name: "怎么处理现有数据" });
    // Copy into the empty folder made above: copying is the default; switching to it is not offered, it holds no data.
    await choose(page, join(SCRATCH, "新的数据"));
    await expect(modes.getByRole("radio", { name: /复制过去/ })).toBeChecked();
    await expect(modes.getByRole("radio", { name: /把现有数据移过去/ })).toBeEnabled();
    await expect(modes.getByRole("radio", { name: /直接使用那里已有的数据/ })).toBeDisabled();
    await loc.getByRole("button", { name: "开始复制" }).click();
    const copied = loc.getByRole("status").filter({ hasText: "数据已复制到" });
    await expect(copied).toBeVisible({ timeout: 60_000 });
    await expect(loc.locator(".loc-path")).toHaveText(join(SCRATCH, "新的数据"));
    await expect(loc).toContainText("交易日历");
    // The old folder is still there, with its size; deleting it is the user's to do, not a button here.
    await expect(copied).toContainText(`旧位置 ${DEMO} 的数据还在`);
    await expect(copied).toContainText(/约占 [\d.]+ (KB|MB|GB)。确认新位置一切正常后，可以自己删掉旧文件夹/);
    await expect(loc.getByRole("button", { name: /删除/ })).toHaveCount(0);
    // A folder with other folders in it gets one made for the data; moving is still there to choose.
    await choose(page, SCRATCH);
    await expect(loc.locator(".loc-confirm")).toContainText(join(SCRATCH, "wequant-data"));
    await expect(loc.getByRole("button", { name: "开始复制" })).toBeVisible();
    await modes.getByRole("radio", { name: /把现有数据移过去/ }).check();
    await loc.getByRole("button", { name: "开始移动" }).click();
    await expect(loc.getByRole("status")).toContainText("数据已移动到", { timeout: 60_000 });
    await expect(loc.locator(".loc-path")).toHaveText(join(SCRATCH, "wequant-data"));
    await expect(loc.getByRole("status")).not.toContainText("旧位置");
    // Other pages read the new folder without a reload.
    await page.getByRole("link", { name: "策略", exact: true }).click();
    await expect(page.locator(".strat-aside .pv-status, .tpl-card").first()).toBeVisible();
    await page.getByRole("link", { name: "数据", exact: true }).click();
    // A WeQuant data folder can only be used as it is.
    await choose(page, DEMO);
    await expect(modes.getByRole("radio", { name: /直接使用那里已有的数据/ })).toBeChecked();
    await expect(modes.getByRole("radio", { name: /把现有数据移过去/ })).toBeDisabled();
    await loc.getByRole("button", { name: "切换过去" }).click();
    await expect(loc.getByRole("status")).toContainText("已切换到");
    await expect(loc.locator(".loc-path")).toHaveText(DEMO);
  });

  test("a move shows its stage and progress and can be cancelled; busy and no-space refusals are explained in Chinese", async ({ page }) => {
    // The backend's job is replayed in the browser: a copy takes longer than a test should wait.
    let state = "running";
    let error: unknown = null;
    const job = () => ({
      id: 990001, kind: "data_relocate", state, request: { to: SCRATCH, mode: "move" }, data_version: null, data_version_name: null, position: null,
      fraction: state === "running" ? 0.4 : 1, stage: state === "failed" ? "relocate_check" : "relocate_copy", params: { done_mb: 2, total_mb: 5 }, text: "", error,
      created_at: "2026-11-14T10:00:00", started_at: "2026-11-14T10:00:01", ended_at: null, seq: 1,
    });
    await page.route("**/api/jobs_start", (r) => r.fulfill({ json: job() }));
    await page.route("**/api/jobs/990001/events?*", (r) => r.fulfill({ headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(job())}\n\n` }));
    await page.route("**/api/jobs_show", (r) => r.fulfill({ json: job() }));
    await page.route("**/api/jobs_cancel", (r) => {
      state = "cancelled";
      return r.fulfill({ json: job() });
    });
    await page.goto("#/data");
    const loc = location(page);
    await choose(page, SCRATCH);
    await loc.getByRole("radiogroup", { name: "怎么处理现有数据" }).getByRole("radio", { name: /把现有数据移过去/ }).check();
    await loc.getByRole("button", { name: "开始移动" }).click();
    const progress = loc.getByRole("status", { name: "正在移动数据" });
    await expect(progress).toContainText("已复制 2/5 MB");
    await expect(progress).toContainText("40%");
    await expect(loc.getByRole("button", { name: "更改位置…" })).toBeDisabled();
    await progress.getByRole("button", { name: "取消" }).click();
    await expect(loc.getByRole("status")).toContainText("已取消，数据仍在");
    await expect(loc.locator(".loc-path")).toHaveText(DEMO);
    // Busy: the backend refuses to start.
    await page.route("**/api/jobs_start", (r) =>
      r.fulfill({ status: 409, json: { exit: 5, name: "LOCKED", message: "busy", detail: [{ code: "store_busy", message: "busy", loc: [], path: [], hint: null }], complete: true } }),
    );
    await choose(page, SCRATCH);
    await loc.getByRole("button", { name: "开始复制" }).click();
    await expect(loc.getByRole("alert")).toContainText("另一个写入");
    // No space: the job stops at its check.
    state = "failed";
    error = { exit: 2, name: "USAGE", message: "no space", detail: [{ code: "no_space", message: "no space", loc: [], path: [], hint: null }], complete: true };
    await page.route("**/api/jobs_start", (r) => r.fulfill({ json: job() }));
    await loc.getByRole("button", { name: "取消" }).click();
    await choose(page, SCRATCH);
    await loc.getByRole("button", { name: "开始复制" }).click();
    await expect(loc.getByRole("alert")).toContainText("空间不够");
    await expect(loc.getByRole("alert")).toContainText("数据仍在原来的位置");
    expect(await loc.innerText()).not.toMatch(/no space|busy/);
  });
});

// The first-run setup. Builds and the history backfill would ask BaoStock: they are always replayed in the browser and
// never reach the backend. The user's own data imports for real, into the empty serve's folder.
const EMPTY = process.env.WQ_EMPTY_URL ?? "";
const EMPTY_HOME = process.env.WQ_EMPTY_HOME ?? "";

interface FakeJob {
  id: number;
  kind: string;
  state: string;
  fraction: number;
  stage: string;
  params: Record<string, string | number>;
  request?: Record<string, unknown>;
}

/** Replayed build, backfill and extend jobs: started, followed, cancelled and finished in the browser only. Given the
 * jobs of another page, they go on in this one. home: the data folder they name, as the desktop app's do. */
async function replayBuilds(page: Page, jobs = new Map<number, FakeJob>(), home: string | null = null) {
  const starts: { kind: string; request: Record<string, unknown> }[] = [];
  let next = Math.max(880000, ...jobs.keys()) + 1;
  const info = (j: FakeJob) => ({
    ...j, home, request: j.request ?? {}, data_version: null, data_version_name: null, position: null, text: "", error: null,
    created_at: "2026-11-14T10:00:00", started_at: "2026-11-14T10:00:01", ended_at: null, seq: 1,
  });
  const idOf = (r: { request: () => { postDataJSON: () => { id?: number } } }) => r.request().postDataJSON()?.id ?? 0;
  // Never let a build reach the backend.
  await page.route(/\/api\/data_(build|backfill|extend)$/, (r) => r.abort());
  await page.route("**/api/jobs_start", (r) => {
    const body = r.request().postDataJSON() as { kind: string; request: Record<string, unknown> };
    if (!["data_build", "data_backfill", "data_extend"].includes(body.kind)) return r.fallback();
    starts.push(body);
    const extra: FakeJob["params"] = body.kind === "data_extend" ? { name: "沪深全部", first_year: 2024, last_year: 2026 } : {};
    const j: FakeJob = { id: next++, kind: body.kind, state: "running", fraction: 0.3, stage: "build_stocks", params: { code: "600000.SH", done: 120, total: 5566, ...extra }, request: body.request };
    jobs.set(j.id, j);
    return r.fulfill({ json: info(j) });
  });
  await page.route(/\/api\/jobs\/88\d+\/events\?/, (r) => {
    const j = jobs.get(Number(r.request().url().match(/jobs\/(\d+)\//)![1]))!;
    return r.fulfill({ headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(info(j))}\n\n` });
  });
  await page.route("**/api/jobs_show", (r) => (jobs.has(idOf(r)) ? r.fulfill({ json: info(jobs.get(idOf(r))!) }) : r.fallback()));
  await page.route("**/api/jobs_cancel", (r) => {
    const j = jobs.get(idOf(r));
    if (!j) return r.fallback();
    j.state = "cancelled";
    return r.fulfill({ json: info(j) });
  });
  await page.route("**/api/jobs_result", (r) => {
    const j = jobs.get(idOf(r));
    if (!j) return r.fallback();
    const built = { status: "built", version: 1, version_name: "20261113.1", first: "2025-11-13", last: "2026-11-13", days: 243, requests: 11000, seconds: 3600 };
    const extended = { status: "built", segments: [built], layers: [], added: 3758, pool_id: null };
    return r.fulfill({ json: j.kind === "data_build" ? built : j.kind === "data_extend" ? extended : { segments: [], status: "complete" } });
  });
  await page.route("**/api/jobs_list", async (r) => {
    // Running first, then finished ones, newest first: as the backend lists them.
    const mine = [...jobs.values()].sort((a, b) => Number(a.state !== "running") - Number(b.state !== "running") || b.id - a.id).map(info);
    try {
      const res = await r.fetch();
      const body = await res.json();
      await r.fulfill({ response: res, json: { ...body, jobs: [...mine, ...body.jobs] } });
    } catch {
      // The page closed while the real list was on its way (the test is over): nothing left to answer.
    }
  });
  return { jobs, starts };
}

const RECONNECT = { stage: "build_reconnect", params: { seconds: 30, attempt: 2, of: 5 } };
const RECONNECT_TEXT = "BaoStock 连接中断，30 秒后重新连接（第 2/5 次），已下载的部分不会重下";

test.describe("first-run setup", () => {
  test.skip(!EMPTY, "needs npm run e2e's empty serve (release shape)");
  test.use({ baseURL: EMPTY, allowConsole: [/status of 4(04|09|22)/] });

  test.describe("an empty folder", () => {
    // Nothing allowed but the 422 of every test: no page asks the empty folder for data it does not have.
    test.use({ allowConsole: [/status of 422/] });

    test("every page leads to the setup without one 404 on the way", async ({ page }) => {
      await page.request.post("api/setup_save", { data: { clear: true } });
      const missing: string[] = [];
      page.on("response", (r) => r.status() === 404 && missing.push(r.url()));
      for (const at of ["#/", "#/data", "#/strategy", "#/picks", "#/backtest", "#/stock/600000.SH"]) {
        await page.goto(at);
        await expect(page).toHaveURL(/#\/setup$/);
        await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
        await expect(page.getByRole("status", { name: "预计耗时" })).toBeVisible();
      }
      expect(missing).toEqual([]);
    });

    test("a page clicked during the setup leads back to the same setup, its choices kept", doesNotNeed("data_build_estimate"), async ({ page }) => {
      await page.request.post("api/setup_save", { data: { clear: true } });
      await page.goto("#/setup");
      const years = page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "1 年" });
      await years.click();
      await expect(years).toHaveAttribute("aria-pressed", "true");
      await page.locator("header").getByRole("link", { name: "数据" }).click();
      await expect(page).toHaveURL(/#\/setup$/);
      await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
      await expect(years).toHaveAttribute("aria-pressed", "true");
    });
  });

  test("a build waiting to reach BaoStock again (replayed) says so in Chinese, keeps its bar and still pauses", async ({ page }) => {
    await page.request.post("api/setup_save", { data: { clear: true } });
    const { jobs } = await replayBuilds(page);
    await page.goto("#/setup");
    await page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "1 年" }).click();
    await page.getByRole("button", { name: "下一步" }).click();
    const build = page.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" });
    await expect(build).toContainText("30%");
    Object.assign([...jobs.values()].at(-1)!, RECONNECT);
    await expect(build).toContainText(RECONNECT_TEXT);
    // Still running: the same share done, no failure, pause at hand.
    await expect(build).toContainText("30%");
    await expect(build.locator(".bar > span")).toHaveAttribute("style", /width: 30%/);
    await expect(page.getByRole("alert")).toHaveCount(0);
    await build.getByRole("button", { name: "暂停" }).click();
    await expect(page.getByText("已暂停。已下载的部分保留")).toBeVisible();
    await page.request.post("api/setup_save", { data: { clear: true } });
  });

  test("a paused build (replayed) carries on from the first step, in the folder its downloads are in: gone back to, reloaded, and in a browser opened again", async ({ page }) => {
    const stopped = rust ? "上次建库没有做完，会接着下载，已经下载的不会重下。" : "上次建库没有做完，会接着下载。当天已经下载的不会重下；隔了交易日，或者改了年数，行情要重新下载。";
    const goesOn = rust ? "继续时会接着下载。" : "当天继续会接着下载；隔了交易日，行情要重新下载。";
    /** What a build leaves in the folder, which the replayed one does not: from then on it is no empty one. The Rust
     * version is asked folder_check, which knows an unfinished build. */
    const withDownloads = async (at: Page) => {
      await at.route("**/api/folder_check", async (r) => {
        const res = await r.fetch();
        const body = await res.json();
        const unfinished = { kind: "unfinished_build", why: null, has_dirs: true, years: 1, scope: { all: true, indexes: [], stocks: [] } };
        await r.fulfill({ response: res, json: body.path === EMPTY_HOME ? { ...body, ...unfinished } : body });
      });
      await at.route("**/api/fs_list", async (r) => {
        const res = await r.fetch();
        const body = await res.json();
        const dir = (name: string) => ({ name, path: `${EMPTY_HOME}/${name}`, is_wequant_home: false, size_bytes: null });
        await r.fulfill({ response: res, json: body.path === EMPTY_HOME ? { ...body, dirs: [dir("jobs"), dir("raw")] } : body });
      });
    };
    await page.request.post("api/setup_save", { data: { clear: true } });
    const home = rust ? EMPTY_HOME : null;
    const { jobs, starts } = await replayBuilds(page, undefined, home);
    await page.goto("#/setup");
    await page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "1 年" }).click();
    await page.getByRole("button", { name: /^沪深全部/ }).click();
    await page.getByRole("button", { name: "下一步" }).click();
    const asked = { kind: "data_build", request: { years: 1, scope: { all: true, indexes: [], stocks: [] }, pool_name: null } };
    await expect.poll(() => starts).toEqual([asked]);
    await withDownloads(page);

    const pauseAndGoBack = async (at: Page) => {
      await expect(at.getByText(rust ? "可以离开这个页面，但不要关闭 WeQuant，关闭会暂停。" : "可以离开这个页面，建好后回到这里就能看到。")).toBeVisible();
      await at.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" }).getByRole("button", { name: "暂停" }).click();
      await expect(at.getByText(`已暂停。已下载的部分保留，${goesOn}`, { exact: true })).toBeVisible();
      await at.getByRole("button", { name: "‹ 上一步" }).click();
    };
    /** The first step says that the build carries on, and 下一步 starts it, as it was asked for first. */
    const carriesOn = async (at: Page, started: typeof starts) => {
      await expect(at.getByRole("note", { name: "上次的建库" })).toHaveText(stopped);
      await expect(at.getByRole("note", { name: "不能继续的原因" })).toHaveCount(0);
      const before = started.length;
      await at.getByRole("button", { name: "下一步" }).click();
      await expect(at.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" })).toBeVisible();
      expect(started.slice(before)).toEqual([asked]);
    };
    await pauseAndGoBack(page);
    if (!rust) {
      // An import does not go in among the downloads. The app has none to choose (src/api/later.ts).
      await page.getByRole("button", { name: /^导入自己的数据/ }).click();
      await expect(page.getByRole("note", { name: "不能继续的原因" })).toContainText("这个文件夹里已经有别的文件");
      await expect(page.getByRole("button", { name: "下一步" })).toBeDisabled();
      await page.getByRole("button", { name: /^用 BaoStock 新建/ }).click();
    }
    await carriesOn(page, starts);

    await pauseAndGoBack(page);
    await page.reload();
    await carriesOn(page, starts);

    await pauseAndGoBack(page);
    await page.goto("about:blank"); // the browser closed: no page has anything of the setup left
    const again = await page.context().newPage();
    const replayed = await replayBuilds(again, jobs, home);
    await withDownloads(again);
    await again.goto("");
    await carriesOn(again, replayed.starts);
    await again.request.post("api/setup_save", { data: { clear: true } });
  });

  test("an empty folder opens the setup; a BaoStock build (replayed) pauses, goes back, carries on, comes back after a reload and finishes into the history", async ({ page }) => {
    await page.request.post("api/setup_save", { data: { clear: true } });
    const { jobs, starts } = await replayBuilds(page);
    await page.goto("#/strategy");
    await expect(page).toHaveURL(/#\/setup$/);
    await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
    await expect(page.getByLabel("数据文件夹")).toHaveText(EMPTY_HOME);
    await expect(page.getByRole("button", { name: /用 BaoStock 新建/ })).toHaveAttribute("aria-pressed", "true");
    await page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "1 年" }).click();
    await expect(page.getByRole("status", { name: "预计耗时" })).toContainText(/合计约 [\d,]+ 只股票、[\d,]+ 个交易日，首次建库预计(约|不到)/);
    await page.getByRole("button", { name: "下一步" }).click();
    const build = page.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" });
    await expect(build).toContainText("正在下载 600000.SH 的行情（已完成 120/5566 只）");
    // The default stocks: 沪深300 and 中证500.
    expect(starts).toEqual([{ kind: "data_build", request: { years: 1, scope: { all: false, indexes: ["000300.SH", "000905.SH"], stocks: [] }, pool_name: null } }]);
    // The backend remembers the step: a reload comes back to the running build.
    await page.reload();
    await expect(build).toContainText("30%");
    await build.getByRole("button", { name: "暂停" }).click();
    await expect(page.getByText("已暂停。已下载的部分保留")).toBeVisible();
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await expect(page.getByRole("button", { name: "下一步" })).toBeVisible();
    // The build's step stays reachable at the top; going on starts it again, carrying on from what it fetched.
    await expect(page.getByRole("list", { name: "步骤" }).getByRole("button", { name: /建最近 1 年/ })).toBeEnabled();
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(build).toBeVisible();
    expect(starts.map((x) => x.kind)).toEqual(["data_build", "data_build"]);
    const second = [...jobs.values()].at(-1)!;
    Object.assign(second, { state: "succeeded", fraction: 1, stage: "build_commit", params: {} });
    // Done: the history fills in behind (on by default), and the setup goes on.
    const history = page.getByRole("status", { name: /^后台补全更早的历史（到 \d{4} 年）/ });
    await expect(history).toBeVisible();
    expect(starts.at(-1)!.kind).toBe("data_backfill");
    await expect(page.getByText("最近 1 年的数据已经可用")).toBeVisible();
    await page.getByRole("button", { name: "先去用，让它在后台跑" }).click();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    const templates = (await (await page.request.post("api/strategy_templates", { data: {} })).json()).rows as unknown[];
    await expect(page.getByRole("button", { name: /^模板：/ })).toHaveCount(templates.length);
    await page.request.post("api/setup_save", { data: { clear: true } });
  });

  test("which stocks to download: each choice shows the backend's count and time, which follow the years; an own list lists what it cannot read; the build carries the choice, also after a reload", async ({ page }) => {
    await page.request.post("api/setup_save", { data: { clear: true } });
    const { starts } = await replayBuilds(page);
    // In an empty folder the list is read against BaoStock's list of securities: replayed, never asked.
    await page.route("**/api/pools_parse", (r) =>
      r.fulfill({
        json: {
          stocks: [{ code: "600519.SH", name: "贵州茅台" }, { code: "000001.SZ", name: "平安银行" }],
          unparsed: [
            { item: "招商", reason: "ambiguous", candidates: [{ code: "600036.SH", name: "招商银行" }, { code: "001979.SZ", name: "招商蛇口" }] },
            { item: "830799", reason: "beijing", candidates: [] },
          ],
        },
      }),
    );
    const estimates: Record<string, unknown>[] = [];
    page.on("request", (r) => void (r.url().endsWith("/api/data_build_estimate") && estimates.push(r.postDataJSON() as Record<string, unknown>)));
    await page.goto("#/setup");
    const choices = page.getByRole("group", { name: "下载哪些股票" });
    const total = page.getByRole("status", { name: "预计耗时" });
    // 沪深300 + 中证500 by default; every choice says how many stocks and how long.
    await expect(choices.getByRole("button", { name: /^沪深300/ })).toHaveAttribute("aria-pressed", "true");
    await expect(choices.getByRole("button", { name: /^中证500/ })).toHaveAttribute("aria-pressed", "true");
    await expect(choices.getByRole("button", { name: /^沪深全部/ })).toHaveAttribute("aria-pressed", "false");
    const cost = page.getByLabel("沪深300的股票数和耗时");
    await expect(cost).toContainText(/约 [\d,]+ 只 · 预计(约|不到)/);
    await expect(page.getByLabel("沪深全部的股票数和耗时")).toContainText(/约 [\d,]+ 只 · 预计(约|不到)/);
    await expect(page.getByText("先下载一部分股票会快很多，之后随时可以在数据页扩大范围。")).toBeVisible();
    // The years change the times; numbers have thousands separators, the trading days too.
    const three = (await cost.innerText()).trim();
    const threeTotal = (await total.innerText()).trim();
    await page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "5 年" }).click();
    await expect(cost).not.toHaveText(three);
    await expect(total).not.toHaveText(threeTotal);
    await expect(total).toContainText(/、\d{1,3}(,\d{3})+ 个交易日/);
    // One index alone: fewer stocks in the total; none at all cannot go on.
    const both = (await total.innerText()).trim();
    await choices.getByRole("button", { name: /^中证500/ }).click();
    await expect(total).not.toHaveText(both);
    await choices.getByRole("button", { name: /^沪深300/ }).click();
    await expect(page.getByText("至少选一项")).toBeVisible();
    await expect(page.getByRole("button", { name: "下一步" })).toBeDisabled();
    // An own list: what cannot be read is listed with the reason; a candidate goes in with a click.
    await choices.getByRole("button", { name: /^自定义名单/ }).click();
    await expect(page.getByRole("button", { name: "下一步" })).toBeDisabled();
    await page.getByLabel("粘贴股票清单").fill("600519 平安银行 招商 830799");
    await page.getByRole("button", { name: "加入名单" }).click();
    const unread = page.getByLabel("没能识别的项");
    await expect(unread).toContainText("有 2 项没能识别");
    await expect(unread).toContainText("招商");
    await expect(unread).toContainText("有歧义");
    await expect(unread).toContainText("北交所");
    await unread.getByRole("button", { name: "加入 招商银行 600036.SH" }).click();
    await expect(page.getByText("名单共 3 只")).toBeVisible();
    await expect(page.getByLabel("自定义名单的股票数和耗时")).toContainText("约 3 只");
    // Python's estimate takes no folder: it is not told of one.
    expect(estimates.length).toBeGreaterThan(0);
    if (!rust) expect(estimates.filter((e) => "home" in e)).toEqual([]);
    const kept = page.waitForResponse((r) => r.url().endsWith("/api/setup_save") && r.request().postDataJSON().step === "build");
    await page.getByRole("button", { name: "下一步" }).click();
    const build = page.getByRole("status", { name: "用 BaoStock 建最近 5 年的数据" });
    await expect(build).toBeVisible();
    await kept; // else the reload below may come before it
    expect(starts.at(-1)).toEqual({ kind: "data_build", request: { years: 5, scope: { all: false, indexes: [], stocks: ["600519.SH", "000001.SZ", "600036.SH"] }, pool_name: "首次建库名单" } });
    // After a reload, going back shows the same choice: it comes from the build's own request.
    await page.reload();
    await build.getByRole("button", { name: "‹ 上一步" }).click();
    await expect(choices.getByRole("button", { name: /^自定义名单/ }).first()).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("名单共 3 只")).toBeVisible();
    await page.request.post("api/setup_save", { data: { clear: true } });
  });

  test("own data into a new folder: the setup switches to it; the format is explained with example files; the check lists what it found and what is wrong; the import is real and leads to a template", async ({ page }) => {
    test.setTimeout(90_000);
    // Three stocks over 30 weekdays, one repeated row and one row whose prices do not fit; a list for two of them.
    const own = join(SCRATCH, "own-data");
    mkdirSync(own, { recursive: true });
    const days: string[] = [];
    for (let d = new Date("2025-01-02"); days.length < 30; d.setDate(d.getDate() + 1)) if (d.getDay() % 6 !== 0) days.push(d.toISOString().slice(0, 10));
    const lines = ["code,date,open,high,low,close,volume,amount"];
    ["600000.SH", "600001.SH", "000002.SZ"].forEach((code, k) =>
      days.forEach((day, i) => {
        const p = 10 + k + i * 0.05;
        lines.push(`${code},${day},${p.toFixed(2)},${(p + 0.2).toFixed(2)},${(p - 0.2).toFixed(2)},${(p + 0.1).toFixed(2)},100000,${(100000 * p).toFixed(0)}`);
      }),
    );
    lines.push(lines[1]!);
    lines.push(`600001.SH,2025-02-20,10,9,11,10,100,1000`);
    writeFileSync(join(own, "bars.csv"), lines.join("\n") + "\n");
    writeFileSync(join(own, "securities.csv"), "code,name,list_date,delist_date\n600000.SH,自备甲,2000-01-04,\n600001.SH,自备乙,2001-03-01,\n");
    await page.request.post("api/setup_save", { data: { clear: true } });
    await page.goto("#/");
    await expect(page).toHaveURL(/#\/setup$/);
    await page.getByRole("button", { name: /导入自己的数据/ }).click();
    // The data goes into a new folder made in the browser; the backend switches to it.
    await page.getByRole("button", { name: "浏览…" }).click();
    const d = page.getByRole("dialog", { name: "选择数据存放的文件夹" });
    await d.getByLabel("文件夹路径").fill(SCRATCH);
    await d.getByLabel("文件夹路径").press("Enter");
    await expect(d.getByLabel("文件夹路径")).toHaveValue(SCRATCH);
    await makeAndChoose(d, SCRATCH, "向导新建");
    await expect(page.getByLabel("数据文件夹")).toHaveText(join(SCRATCH, "向导新建"));
    await expect(page.getByText("下一步时改用这个文件夹")).toBeVisible();
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(page.getByText("文件要求")).toBeVisible();
    const download = page.waitForEvent("download");
    await page.getByRole("button", { name: "下载示例 bars.csv" }).click();
    expect((await download).suggestedFilename()).toBe("bars.csv");
    await page.getByLabel("要导入的文件夹").fill(own);
    await page.getByRole("button", { name: "检查这个文件夹" }).click();
    const found = page.getByLabel("检查结果");
    await expect(found).toContainText("3 只股票");
    await expect(found).toContainText("重复的行");
    await expect(found).toContainText("价格不合理");
    // A reload comes back to the check, with the folder.
    await page.reload();
    await expect(found).toContainText("3 只股票");
    await page.getByRole("button", { name: "开始导入" }).click();
    await expect(page.getByRole("status").filter({ hasText: "导入完成" })).toContainText("3 只股票", { timeout: 60_000 });
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    const first = page.getByRole("button", { name: /^模板：/ }).first();
    const name = ((await first.getAttribute("aria-label")) ?? "").replace("模板：", "");
    await first.click();
    await expect(page).toHaveURL(/#\/strategy\?new=1/);
    await expect(page.getByLabel("策略名称")).toHaveValue(name);
    // The folder has data now: other pages open as usual.
    await page.goto("#/data");
    await expect(page.getByRole("region", { name: "存储位置" }).locator(".loc-path")).toHaveText(join(SCRATCH, "向导新建"));
  });
  test("own data without stock names: 剔除退市整理期 says on its row that it cannot work here", async ({ page }) => {
    // Windows runners are slow: the folder steps and an import of up to a minute.
    test.setTimeout(150_000);
    const own = join(SCRATCH, "own-no-names");
    mkdirSync(own, { recursive: true });
    const days: string[] = [];
    for (let d = new Date("2025-01-02"); days.length < 30; d.setDate(d.getDate() + 1)) if (d.getDay() % 6 !== 0) days.push(d.toISOString().slice(0, 10));
    const lines = ["code,date,open,high,low,close,volume,amount"];
    ["600000.SH", "600001.SH", "000002.SZ"].forEach((code, k) =>
      days.forEach((day, i) => {
        const p = 10 + k + i * 0.05;
        lines.push(`${code},${day},${p.toFixed(2)},${(p + 0.2).toFixed(2)},${(p - 0.2).toFixed(2)},${(p + 0.1).toFixed(2)},100000,${(100000 * p).toFixed(0)}`);
      }),
    );
    writeFileSync(join(own, "bars.csv"), lines.join("\n") + "\n");
    await page.request.post("api/setup_save", { data: { clear: true } });
    await page.goto("#/setup");
    await page.getByRole("button", { name: /导入自己的数据/ }).click();
    await page.getByRole("button", { name: "浏览…" }).click();
    const d = page.getByRole("dialog", { name: "选择数据存放的文件夹" });
    await d.getByLabel("文件夹路径").fill(SCRATCH);
    await d.getByLabel("文件夹路径").press("Enter");
    await expect(d.getByLabel("文件夹路径")).toHaveValue(SCRATCH);
    await makeAndChoose(d, SCRATCH, `没有名称-${STAMP}`);
    await page.getByRole("button", { name: "下一步" }).click();
    await page.getByLabel("要导入的文件夹").fill(own);
    await page.getByRole("button", { name: "检查这个文件夹" }).click();
    await expect(page.getByLabel("检查结果")).toContainText("3 只股票");
    await page.getByRole("button", { name: "开始导入" }).click();
    await expect(page.getByRole("status").filter({ hasText: "导入完成" })).toBeVisible({ timeout: 60_000 });
    await page.getByRole("button", { name: "下一步" }).click();
    await page.getByRole("button", { name: /^模板：/ }).first().click();
    await expect(page).toHaveURL(/#\/strategy\?new=1/);
    // The template has the rule on; the data has no names to tell the period by.
    const row = page.locator('[data-step="exclude_delisting"]');
    await expect(row.getByRole("checkbox")).toBeChecked();
    await expect(row).toContainText("这份数据没有股票名称，认不出退市整理期");
    await row.getByRole("checkbox").uncheck();
    await expect(row).not.toContainText("这份数据没有股票名称");
  });
});

test("the history backfill shows in the status bar and on the data page, waits for BaoStock in Chinese, pauses and carries on; the setup can be run again", async ({ page }) => {
  const { jobs } = await replayBuilds(page);
  await page.goto("#/data");
  const loc = page.getByRole("region", { name: "数据范围" });
  const first = (await (await page.request.post("api/data_calendar", { data: {} })).json()).first as string;
  test.skip(first.slice(0, 4) <= "2000", "the demo data already starts in 2000");
  await loc.getByRole("button", { name: "补齐更早的历史（到 2000 年）" }).click();
  const bar = page.getByRole("status", { name: "后台补齐历史" });
  await expect(bar).toContainText("30%");
  const fill = loc.getByRole("status", { name: "后台补齐更早的历史（到 2000 年）" });
  await expect(fill).toBeVisible();
  // Waiting to reach BaoStock again: both say so, the share done stays, pausing still works.
  Object.assign([...jobs.values()].at(-1)!, RECONNECT);
  await expect(bar).toContainText(RECONNECT_TEXT);
  await expect(fill).toContainText(RECONNECT_TEXT);
  await expect(bar).toContainText("30%");
  await expect(fill).toContainText("30%");
  await expect(bar.locator(".status-progress > span")).toHaveAttribute("style", /width: 30%/);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await bar.getByRole("button", { name: "暂停" }).click();
  await expect(bar).toBeHidden();
  await expect(loc).toContainText("补齐已暂停");
  await loc.getByRole("button", { name: "继续补齐" }).click();
  await expect(bar).toBeVisible();
  await page.getByRole("region", { name: "存储位置" }).getByRole("link", { name: "重新运行首次启动向导 ›" }).click();
  await expect(page).toHaveURL(/#\/setup$/);
  await expect(page.getByText("现在的数据文件夹里已经有数据，重新运行向导不会删除它")).toBeVisible();
  await page.getByRole("button", { name: /用 BaoStock 新建/ }).click();
  await expect(page.getByText(`这个文件夹里已经有数据；${rust ? "新建" : "新建或导入"}需要一个空的文件夹`)).toBeVisible();
  await expect(page.getByRole("button", { name: "下一步" })).toBeDisabled();
});

// S2.11 data scope on the data and strategy pages, on demo homes holding part of the stocks (npm run e2e makes them
// with the demo generator's --scope). The layered one: 沪深全部 from 2024-09-23, 沪深300 from the first day, 2023-01-02;
// the other holds 沪深300 alone, from 2023-01-02.
// Widening would ask BaoStock: its jobs are replayed in the browser.
const LAYERED = process.env.WQ_LAYERED_URL ?? "";
const CSI300 = process.env.WQ_CSI300_URL ?? "";

test.describe("data scope, layered data", () => {
  test.skip(!LAYERED, "needs npm run e2e's layered demo home");
  test.use({ baseURL: LAYERED });

  test("the data page says which stocks and from when; a widening not finished is carried on from the data's own layers, with no job of it in the list", async ({ page }) => {
    const { starts } = await replayBuilds(page);
    await page.goto("#/data");
    const card = page.getByRole("region", { name: "数据范围" });
    const layers = card.getByLabel("各部分的起始日");
    await expect(layers).toContainText("沪深全部2024-09-23 起");
    await expect(layers).toContainText("沪深300");
    await expect(layers).toContainText("2023-01-02 起");
    await expect(card).toContainText(/有日线的股票 [\d,]+ 只/);
    // The queue keeps only the newest jobs and a restart forgets them: the layers alone say what is left.
    expect(((await (await page.request.post("api/jobs_list", { data: {} })).json()).jobs as { kind: string }[]).some((j) => j.kind === "data_extend")).toBe(false);
    await expect(card).toContainText("沪深全部已补到 2024-09-23，更早的部分还没补。");
    await card.getByRole("button", { name: "继续扩大（补到 2023-01-02）" }).click();
    await expect.poll(() => starts.at(-1)).toEqual({ kind: "data_extend", request: { scope: { all: true, indexes: [], stocks: [] }, pool_name: null } });
    await expect(page.getByRole("status", { name: "扩大数据范围", exact: true })).toBeVisible();
    await expect(page.locator(".statusbar")).not.toContainText("继续扩大");
  });

  test("while a wider layer is not complete, what the data holds from its first day still cannot be added, and the rest says what it costs", async ({ page }) => {
    // The link opens the choice also when the data page is showing already.
    await page.goto("#/data");
    await expect(page.getByRole("region", { name: "数据范围" })).toContainText("有日线的股票");
    await page.goto("#/data?extend=1");
    const choices = page.getByRole("region", { name: "数据范围" }).getByRole("group", { name: "要补进来的股票" });
    await expect(choices.getByRole("button", { name: /^沪深300/ })).toBeDisabled();
    await expect(choices.getByRole("button", { name: /^沪深300/ })).toContainText("已在数据里");
    // No stock to add (the demo has no 中证500 members): held for Python, so not offered; the App can still take note of
    // it, for the stocks listed later. No time shown.
    await expect(choices.getByRole("button", { name: /^中证500/ })).toBeEnabled({ enabled: rust });
    await expect(choices.getByRole("button", { name: /^中证500/ })).toContainText(rust ? "现在没有要下载的" : "已在数据里");
    await expect(choices.getByRole("button", { name: /^中证500/ })).not.toContainText("预计");
    // 沪深全部 from 2024-09-23 only: its other stocks still need their earlier history.
    await expect(choices.getByRole("button", { name: /^沪深全部/ })).toBeEnabled();
    await expect(choices.getByRole("button", { name: /^沪深全部/ })).toContainText(/要补约 [1-9][\d,]* 只 · 预计(约|不到)/);
  });

  test("a scope complete only from a later day is marked so; a backtest starting before it carries the backend's warning, said on the result, with a way to widen the data", async ({ page, request }) => {
    const saved = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, pool: { index: null, exclude_st: true } }, name: `e2e-all-${STAMP}` } })).json();
    await page.goto(`#/strategy?id=${saved.id}`);
    const scope = page.getByRole("group", { name: "股票范围" });
    await expect(scope.getByRole("button", { name: /^沪深全部/ })).toContainText("2024-09 起完整");
    await expect(scope.getByRole("button", { name: /^沪深300/ })).not.toContainText("起完整");
    await page.goto("#/backtest");
    await page.getByLabel("策略", { exact: true }).selectOption(saved.id);
    // The form starts at the data's first day, 2023-01-02: before 沪深全部 is complete.
    await expect(page.getByLabel("开始日")).toHaveValue("2023-01-02");
    await page.getByRole("button", { name: "开始回测" }).click();
    await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
    const note = page.getByRole("region", { name: "回测结果" }).getByRole("note", { name: "数据范围提示" });
    await expect(note).toContainText("2024-09-23 之前只有沪深300的数据");
    // The backend's sentence, its full stop, then the link.
    await expect(note).toContainText(/可以在数据页扩大数据范围。 ?去扩大数据范围 ›$/);
    await note.getByRole("link", { name: "去扩大数据范围 ›" }).click();
    await expect(page).toHaveURL(/#\/data\?extend=1$/);
    await expect(page.getByRole("region", { name: "数据范围" }).getByRole("group", { name: "要补进来的股票" })).toBeVisible();
  });
});

test.describe("data scope, 沪深300 only", () => {
  test.skip(!CSI300, "needs npm run e2e's 沪深300-only demo home");
  test.use({ baseURL: CSI300 });

  test("widening picks what to add with the backend's count and time, runs behind, pauses (the offer stays on the card only), carries on and finishes", doesNotNeed("screen"), async ({ page }) => {
    const { jobs, starts } = await replayBuilds(page);
    await page.goto("#/data");
    const card = page.getByRole("region", { name: "数据范围" });
    await card.getByRole("button", { name: "扩大数据范围…" }).click();
    const choices = card.getByRole("group", { name: "要补进来的股票" });
    // What the data holds cannot be added again.
    await expect(choices.getByRole("button", { name: /^沪深300/ })).toBeDisabled();
    await expect(choices.getByRole("button", { name: /^沪深300/ })).toContainText("已在数据里");
    await expect(choices.getByRole("button", { name: /^沪深全部/ })).toContainText(/要补约 [\d,]+ 只 · 预计(约|不到)/);
    await choices.getByRole("button", { name: /^沪深全部/ }).click();
    await expect(card.getByRole("status", { name: "扩大范围的预计耗时" })).toContainText("补到 2023-01-02");
    await card.getByRole("button", { name: "开始扩大" }).click();
    await expect.poll(() => starts.at(-1)).toEqual({ kind: "data_extend", request: { scope: { all: true, indexes: [], stocks: [] }, pool_name: null } });
    const bar = page.getByRole("status", { name: "扩大数据范围", exact: true });
    await expect(bar).toContainText("沪深全部 2024–2026 年");
    await expect(bar).toContainText("30%");
    await expect(card.getByRole("status", { name: "扩大数据范围：沪深全部 · 正在补 2024–2026 年" })).toBeVisible();
    await bar.getByRole("button", { name: "暂停" }).click();
    await expect(card).toContainText("扩大数据范围已暂停，已经补上的部分保留。");
    await expect(bar).toBeHidden();
    await page.getByRole("link", { name: "策略", exact: true }).click();
    await expect(page.locator(".statusbar")).not.toContainText(/扩大数据范围|继续扩大/);
    await page.getByRole("link", { name: "数据", exact: true }).click();
    await card.getByRole("button", { name: /^继续扩大/ }).click();
    expect(starts.at(-1)).toEqual(starts.at(-2));
    await expect(bar).toBeVisible();
    Object.assign([...jobs.values()].at(-1)!, { state: "succeeded", fraction: 1 });
    await expect(bar).toBeHidden();
    await expect(card.getByRole("status", { name: /^扩大数据范围：/ })).toHaveCount(0);
  });

  test("a scope beyond the data stays choosable, marked; a template's draft keeps it and shows the backend's warning with a way to widen the data", async ({ page }) => {
    await page.goto("#/data");
    await page.evaluate(() => localStorage.clear());
    await page.goto("#/strategy?new=pick");
    await page.getByRole("button", { name: /^模板：/ }).first().click();
    const scope = page.getByRole("group", { name: "股票范围" });
    await expect(scope.getByRole("button", { name: /^沪深全部/ })).toHaveAttribute("aria-pressed", "true");
    await expect(scope.getByRole("button", { name: /^沪深全部/ })).toContainText("数据只含部分股票");
    await expect(scope.getByRole("button", { name: /^沪深300/ })).not.toContainText("数据只含部分股票");
    const notes = page.getByRole("list", { name: "提示" });
    await expect(notes).toContainText("这份数据只下载了沪深300的股票");
    await scope.getByRole("button", { name: /^沪深300/ }).click();
    await expect(notes).toBeHidden();
    await scope.getByRole("button", { name: /^沪深全部/ }).click();
    await notes.getByRole("link", { name: "去扩大数据范围 ›" }).click();
    await expect(page).toHaveURL(/#\/data\?extend=1$/);
    await expect(page.getByRole("region", { name: "数据范围" }).getByRole("group", { name: "要补进来的股票" })).toBeVisible();
  });
});

test("data scope: where an index's member list ends, the history backfill says why instead of offering more", async ({ page }) => {
  // No demo home has a member list that ends: data_status is answered in the browser, the words are the backend's.
  await page.route("**/api/data_status", async (r) => {
    const res = await r.fetch();
    const body = await res.json();
    return r.fulfill({ response: res, json: { ...body, scope: { ...body.scope, first_date: "2005-04-08", backfill_floor: { index: "000300.SH", name: "沪深300", date: "2005-04-08" } } } });
  });
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "数据范围" });
  await expect(card.getByRole("note", { name: "补齐历史停在这里" })).toContainText("沪深300的成分名单最早到 2005-04-08，更早的历史补不了");
  await expect(card.getByRole("button", { name: /补齐更早的历史/ })).toHaveCount(0);
});

test("data scope: where the backend knows that nothing is earlier, the data page says so and offers nothing, whatever became of the last backfill; where a member list ends, still why", async ({ page }) => {
  // Only the App says so (no_earlier): answered in the browser.
  let more: object = {};
  await page.route("**/api/data_status", async (r) => {
    const res = await r.fetch();
    const body = await res.json();
    return r.fulfill({ response: res, json: { ...body, scope: { ...body.scope, first_date: "2016-09-19", backfill_floor: null, ...more } } });
  });
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", state: "cancelled" }];
  await replay(page, jobs);
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "数据范围" });
  const button = card.getByRole("button", { name: /补齐/ });
  await expect(card).toContainText("数据从 2016-09-19 开始。补齐已暂停，已经补上的部分保留。");
  await expect(button).toBeEnabled();
  more = { no_earlier: true };
  for (const state of ["cancelled", "failed", "succeeded"] as const) {
    jobs[0]!.state = state;
    await page.reload();
    await expect(card.getByText("数据从 2016-09-19 开始，更早的历史已经补齐。", { exact: true })).toBeVisible();
    await expect(button).toHaveCount(0);
    await expect(card.getByRole("alert")).toHaveCount(0);
    await expect(card).not.toContainText("暂停");
  }
  more = { no_earlier: true, backfill_floor: { index: "000300.SH", name: "沪深300", date: "2006-01-04" } };
  await page.reload();
  await expect(card.getByRole("note", { name: "补齐历史停在这里" })).toContainText("沪深300的成分名单最早到 2006-01-04，更早的历史补不了");
  await expect(card).not.toContainText("已经补齐");
});

test("a blank draft (no factor yet) is not sent from picks or backtest: they say what is missing, with the way back; no 4xx on the way", async ({ page }) => {
  const refused: string[] = [];
  page.on("response", (r) => r.status() >= 400 && refused.push(`${r.status()} ${r.url()}`));
  const cal = await (await page.request.post("api/data_calendar", { data: {} })).json();
  await page.goto("#/data");
  await page.evaluate(() => localStorage.clear());
  await page.goto("#/strategy?new=1");
  await expect(page.locator(".strat-aside").getByText("添加一个打分因子")).toBeVisible();
  // 选股: the decision day is the latest trading day; the draft is not screened; the strategy page is one click away.
  await page.goto("#/picks?draft=1");
  const result = page.getByRole("region", { name: "结果" });
  await expect(result).toContainText("这个草稿还没有打分因子");
  await expect(page.getByLabel("决策日")).toHaveValue(cal.last);
  await expect(page.getByRole("button", { name: "选股", exact: true })).toBeDisabled();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.locator("main")).not.toContainText("请求不合法");
  await expect(result.getByRole("link", { name: "去策略页" })).toHaveAttribute("href", "#/strategy?new=1");
  // 回测: the start button is off, the reason beside it.
  await page.goto("#/backtest?use=draft");
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue("__draft");
  await expect(page.getByRole("button", { name: "开始回测" })).toBeDisabled();
  const why = page.getByRole("note", { name: "为什么不能回测" });
  await expect(why).toContainText("这个草稿还没有打分因子");
  await expect(page.locator("main")).not.toContainText("请求不合法");
  await why.getByRole("link", { name: "去策略页 ›" }).click();
  await expect(page).toHaveURL(/#\/strategy\?new=1$/);
  // With a factor, both run the draft.
  await page.getByRole("button", { name: "＋ 添加因子" }).click();
  await expect(page.locator(".strat-aside table tbody tr").first()).toBeVisible();
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await page.goto("#/picks?draft=1");
  await expect(page.locator(".picks-main")).toBeVisible();
  await expect(page.getByRole("region", { name: "结果" })).not.toContainText("还没有打分因子");
  await page.goto("#/backtest?use=draft");
  await expect(page.getByRole("button", { name: "开始回测" })).toBeEnabled();
  expect(refused).toEqual([]);
});

// S2.10a 剔除退市整理期: on by default for a new strategy; a strategy saved without it opens with it off and screens
// as before.
test("剔除退市整理期: a new strategy has it on, with its funnel step; off takes the step away; a strategy saved without it opens off and screens the same", async ({ page, request }) => {
  await page.goto("#/data");
  await page.evaluate(() => localStorage.clear());
  await page.goto("#/strategy?new=1");
  const box = page.getByRole("checkbox", { name: /退市前最后一段交易日/ });
  await expect(box).toBeChecked();
  const steps = page.locator(".strat-aside .funnel button");
  await expect(steps.filter({ hasText: "剔除退市整理期" })).toHaveCount(1);
  const withIt = await steps.count();
  await box.uncheck();
  await expect(steps.filter({ hasText: "剔除退市整理期" })).toHaveCount(0);
  await expect(steps).toHaveCount(withIt - 1);
  // `spec` (saved at the start) has no exclude_delisting: it opens off, and screens as with it off.
  await page.goto(`#/strategy?id=${preset}`);
  await expect(page.getByRole("checkbox", { name: /退市前最后一段交易日/ })).not.toBeChecked();
  await expect(page.locator(".strat-aside .funnel button").filter({ hasText: "剔除退市整理期" })).toHaveCount(0);
  const saved = await (await request.post("api/screen", { data: { saved: { id: preset } } })).json();
  const off = await (await request.post("api/screen", { data: { strategy: { ...spec, pool: { ...spec.pool, exclude_delisting: false } } } })).json();
  expect(saved.rows.map((r: { code: string }) => r.code)).toEqual(off.rows.map((r: { code: string }) => r.code));
  // 选股's temporary changes can turn it on.
  await page.goto(`#/picks?id=${preset}`);
  await page.getByRole("button", { name: "临时调整" }).click();
  await page.getByRole("checkbox", { name: /剔除退市整理期/ }).check();
  await expect(page.getByText("未保存的变体")).toBeVisible();
  await expect(page.locator(".funnel, .picks-layout").getByText("剔除退市整理期").first()).toBeVisible();
});

test("data downloaded by index says how far back the history goes before the backfill starts", async ({ page }) => {
  // The demo homes' member lists start on their first day: data_status is answered in the browser with the backend's
  // shape for a 沪深300 + 中证500 build of the last year.
  await page.route("**/api/data_status", async (r) => {
    const res = await r.fetch();
    const body = await res.json();
    const layer = { all: false, indexes: ["000300.SH", "000905.SH"], stocks: [], label: "沪深300 + 中证500", since: body.scope.first_date };
    const member_floors = [
      { index: "000300.SH", name: "沪深300", date: "2006-01-04" },
      { index: "000905.SH", name: "中证500", date: "2007-01-15" },
    ];
    return r.fulfill({ response: res, json: { ...body, scope: { ...body.scope, layers: [layer], covers: [], backfill_floor: null, member_floors } } });
  });
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "数据范围" });
  await expect(card.getByRole("button", { name: "补齐更早的历史（到 2007 年）" })).toBeVisible();
  await expect(card.getByRole("note", { name: "补齐能补到哪天" })).toHaveText("按指数下载的数据最早补到 2007-01-15（中证500的成分名单从这天开始；沪深300从 2006-01-04 开始），更早需要扩大到沪深全部");
});

test("剔除退市整理期: a stock in its last trading days is left out by its own step, its chain says which day of the period; the day before, it is not", async ({ page, request }) => {
  // The demo's 600070.SH (演示07退) trades its last 15 days from 2024-12-10 to 2024-12-30.
  const strategy = { ...spec, pool: { index: null, exclude_st: true, exclude_delisting: true } };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-delisting-${STAMP}` } })).json();
  await page.goto(`#/picks?id=${saved.id}&date=2024-12-30`);
  const funnel = page.getByRole("region", { name: "漏斗" });
  await funnel.getByRole("button", { name: /剔除退市整理期/ }).click();
  const out = page.getByRole("table", { name: "被剔除的股票" });
  // The list says it too, in the chain's words.
  await expect(out.getByRole("row").filter({ hasText: "600070.SH" })).toContainText("处于退市整理期（第 15/15 天）");
  await out.getByRole("row").filter({ hasText: "600070.SH" }).click();
  await expect(page.getByRole("complementary", { name: "600070.SH" })).toContainText("处于退市整理期（第 15/15 天）");
  const before = await (await request.post("api/screen", { data: { strategy, date: "2024-12-09" } })).json();
  expect(before.rejects.some((x: { code: string; step: string }) => x.code === "600070.SH" && x.step === "exclude_delisting")).toBe(false);
});

test("a backtest whose benchmark starts later than the run says from which day its line is drawn; one starting on day one says nothing", async ({ page }) => {
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(preset);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result.getByRole("img", { name: "净值曲线" })).toBeVisible();
  // The demo's indexes start on its first day: the line starts with the run.
  await expect(result).not.toContainText("基准 无");
  await expect(result.getByRole("note", { name: "基准线" })).toHaveCount(0);
  // Answered in the browser with the backend's shape for a run from before the benchmark's first close: no value
  // before that day, the strategy's nav on it, excess 0.
  let first = "";
  await page.route("**/api/runs_show", async (r) => {
    const res = await r.fetch();
    const body = await res.json();
    const daily = body.daily as { date: string; nav: number; benchmark_nav: number | null; excess: number | null }[];
    const k = Math.floor(daily.length / 3);
    const start = daily[k]!;
    const scale = start.nav / (start.benchmark_nav as number);
    first = start.date;
    body.benchmark = "000300.SH";
    body.daily = daily.map((d, i) => ({ ...d, benchmark_nav: i < k ? null : (d.benchmark_nav as number) * scale, excess: i < k ? null : i === k ? 0 : d.excess }));
    return r.fulfill({ response: res, json: body });
  });
  await page.reload();
  await expect(result).toContainText("基准 沪深300");
  expect(first).not.toBe("");
  await expect(result.getByRole("note", { name: "基准线" })).toHaveText(`沪深300从 ${first} 起才有数据，基准线和超额从这天画起，起点对齐到当天的策略净值。`);
});

test("a backtest whose benchmark has no value on any day says there is no benchmark line, and names the index", async ({ page }) => {
  // Kept for a run the backend should not give (a benchmark with no close in the whole run is no_data): answered
  // in the browser.
  await page.route("**/api/runs_show", async (r) => {
    const res = await r.fetch();
    const body = await res.json();
    body.benchmark = "000300.SH";
    body.daily = body.daily.map((d: Record<string, unknown>) => ({ ...d, benchmark_nav: null, excess: null }));
    return r.fulfill({ response: res, json: body });
  });
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(preset);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result).toContainText("基准 沪深300");
  await expect(result.getByRole("note", { name: "基准线" })).toHaveText("沪深300在回测期间没有数据，所以画不出基准线和超额。");
});

test("the storage card says it is counting until the usage comes back, then the total; nothing uncounted shows as 1 KB", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route("**/api/storage_usage", async (r) => {
    await held;
    await r.continue();
  });
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "存储", exact: true });
  await expect(card.locator(".card-head")).toContainText("正在统计");
  await expect(page.getByRole("main")).not.toContainText("1 KB");
  release();
  await expect(card.locator(".card-head")).toContainText(/共 [\d.]+ (KB|MB|GB)/);
  await expect(card.locator(".card-head")).not.toContainText("正在统计");
});

test("周线: a weekly condition is marked in the funnel and its rejects, a stock's chain says which week; on the data's last day the week not ended yet is said", async ({ page, request }) => {
  const name = "周线站上 4 周均线";
  const strategy = { ...spec, pool: { index: null, exclude_st: true }, filters: [{ name, expr: ["WEEK", ["GT", "adj_close", ["MA", "adj_close", 4]]] }] };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-weekly-${STAMP}` } })).json();
  // What the backend says for the latest day: the week this condition read, and, where the data has no trading calendar
  // that tells whether another day of this week follows (the Python version's demo data), its warning.
  const screen = await (await request.post("api/screen", { data: { saved: { id: saved.id } } })).json();
  const week = screen.periods[name][0].end as string;
  expect(screen.warnings.map((w: { code: string }) => w.code)).toEqual(rust ? [] : ["week_open"]);
  await page.goto(`#/picks?id=${saved.id}`);
  const funnel = page.getByRole("region", { name: "漏斗" });
  const step = funnel.getByRole("button", { name: new RegExp(name) });
  await expect(step.locator(".period-tag")).toHaveText("周线");
  if (!rust) await expect(page.locator(".notes-line")).toContainText(`截至 ${week}`);
  await step.click();
  const out = page.getByRole("table", { name: "被剔除的股票" });
  await expect(out.getByRole("row").nth(1).locator(".period-tag")).toHaveText("周线");
  const first = out.getByRole("row").nth(1);
  const code = (await first.locator(".stock-ref .muted").first().textContent())?.trim() ?? "";
  await first.click();
  await expect(page.getByRole("complementary", { name: code })).toContainText(/周线（截至 \d{4}-\d{2}-\d{2} 那周）/);
  // A day whose week has ended (its last trading day): no warning.
  const friday = await (await request.post("api/screen", { data: { saved: { id: saved.id }, date: week } })).json();
  expect(friday.warnings.map((w: { code: string }) => w.code)).not.toContain("week_open");
});

/* ---------- F10 S4.1: text formulas ---------- */

// The user's weekly KDJ formula, exactly as given (notes/wequant-coordination/prompts/2026-11-14-backend-round4.md).
const KDJ = `N:=9;M1:=3;M2:=3;
RSV:=(CLOSE-LLV(LOW,N))/(HHV(HIGH,N)-LLV(LOW,N))*100;
K:=SMA(RSV,M1,1);
D:=SMA(K,M2,1);
J:=3*K-2*D;
{本周 J>K>D}
A:= J>K AND K>D;
{上周（前1根周K线）}
J1:=REF(J,1);
K1:=REF(K,1);
D1:=REF(D,1);
{两两相对差值≤10%，分母>0防除零}
COND_JK:= ABS(J1-K1)/MAX(J1,K1)<=0.10 AND MAX(J1,K1)>0;
COND_KD:= ABS(K1-D1)/MAX(K1,D1)<=0.10 AND MAX(K1,D1)>0;
COND_JD:= ABS(J1-D1)/MAX(J1,D1)<=0.10 AND MAX(J1,D1)>0;
B:= COND_JK AND COND_KD AND COND_JD;
{上上周（前2根周K线）J>K>D}
C:= REF(J,2)>REF(K,2) AND REF(K,2)>REF(D,2);
XG: A AND B AND C;`;
const KDJ_BASE = KDJ.split("\n").slice(0, 5).join("\n");

test("公式: the user's weekly KDJ pasted into a condition passes, on 周线, and is its own funnel step; as A, B and C it is three", async ({ page, request }) => {
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加因子" }).click();
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const row = page.locator(".cond").filter({ has: page.getByLabel("公式", { exact: true }) });
  const box = row.getByLabel("公式", { exact: true });
  // The backend's one-line example is where a new formula starts.
  await expect(box).toHaveValue(/MA\(CLOSE/);
  await box.fill(KDJ);
  await row.getByRole("group", { name: "周期" }).getByRole("button", { name: "周线" }).click();
  await expect(row.getByRole("status", { name: "公式检查结果" })).toContainText("条件公式，输出 XG");
  // Kept as written: comments and line breaks.
  await expect(box).toHaveValue(KDJ);
  const funnel = page.locator(".strat-aside .funnel");
  await expect(funnel.getByRole("button", { name: /周线公式/ })).toBeVisible();
  await expect(funnel.getByRole("button", { name: /周线公式/ }).locator(".period-tag")).toHaveText("周线");
  await expect(page.locator(".has-err")).toHaveCount(0);
  // The same formula as three conditions: three steps.
  const parts = { A: "A:= J>K AND K>D;\nXG: A;", B: KDJ.split("\n").slice(8, 16).join("\n") + "\nXG: B;", C: "C:= REF(J,2)>REF(K,2) AND REF(K,2)>REF(D,2);\nXG: C;" };
  const strategy = { ...spec, pool: { index: null, exclude_st: true }, filters: Object.entries(parts).map(([name, tail]) => ({ name: `KDJ ${name}`, expr: { text: `${KDJ_BASE}\n${tail}`, period: "week" } })) };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-kdj-abc-${STAMP}` } })).json();
  await page.goto(`#/picks?id=${saved.id}`);
  const picks = page.getByRole("region", { name: "漏斗" });
  for (const name of ["KDJ A", "KDJ B", "KDJ C"]) await expect(picks.getByRole("button", { name: new RegExp(name) }).locator(".period-tag")).toHaveText("周线");
});

test("公式: a misspelt function is underlined where it is, its line marked, with the backend's Chinese hint", doesNotNeed("expr_indicators", "screen"), async ({ page }) => {
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const row = page.locator(".cond").filter({ has: page.getByLabel("公式", { exact: true }) });
  await row.getByLabel("公式", { exact: true }).fill("N:=9;\nK:=SMAA(C,N,1);\nXG:K>50;");
  const problem = row.getByRole("alert", { name: "公式有问题" });
  await expect(problem).toContainText("第 2 行第 4 列");
  await expect(problem).toContainText(/不认识 SMAA.*SMA/);
  await expect(row.getByTestId("formula-underline")).toHaveText("SMAA");
  await expect(row.locator(".fx-gutter .err")).toHaveText("2");
});

test("公式: the trial lists one row per weekly bar of the stock in the dates, and copies as a table", doesNotNeed("screen"), async ({ page, request, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const start = "2025-10-01";
  const end = "2025-12-26";
  const found = await (await request.post("api/data_securities", { data: { query: "6000", limit: 1 } })).json();
  const code = found.rows[0].code as string;
  const bars = await (await request.post("api/data_bars", { data: { codes: [code], start, end, fields: ["close"] } })).json();
  const dates: string[] = bars.rows.filter((b: { status: string }) => b.status === "traded").map((b: { date: string }) => b.date);
  const weekOf = (d: string) => {
    const t = new Date(`${d}T00:00:00Z`);
    const monday = new Date(t.getTime() - ((t.getUTCDay() + 6) % 7) * 86400000);
    return monday.toISOString().slice(0, 10);
  };
  const weeks = new Set(dates.map(weekOf)).size;
  expect(weeks).toBeGreaterThan(5);
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const row = page.locator(".cond").filter({ has: page.getByLabel("公式", { exact: true }) });
  await row.getByLabel("公式", { exact: true }).fill(KDJ);
  await row.getByRole("button", { name: "展开编辑、帮助和试算" }).click();
  const d = page.getByRole("dialog");
  await d.getByRole("group", { name: "周期" }).getByRole("button", { name: "周线" }).click();
  await d.getByRole("searchbox", { name: "试算的股票" }).fill(code);
  await expect(d.getByRole("listbox", { name: "试算的股票" }).getByRole("option").first()).toBeVisible();
  await d.getByRole("searchbox", { name: "试算的股票" }).press("Enter");
  await d.getByLabel("试算开始日").fill(start);
  await d.getByLabel("试算结束日").fill(end);
  await d.getByRole("button", { name: "试算", exact: true }).click();
  const table = d.getByRole("table", { name: "试算结果" });
  await expect(table.locator("tbody tr")).toHaveCount(weeks);
  await expect(table.locator("thead")).toContainText("RSV");
  await expect(table.locator("thead")).toContainText("XG");
  await d.getByRole("button", { name: "复制表格" }).click();
  await expect(d.getByRole("status").filter({ hasText: "已复制" })).toContainText(`已复制 ${weeks} 行`);
  // The table is copied with \n between lines; Windows' clipboard gives them back as \r\n.
  const copied = (await page.evaluate(() => navigator.clipboard.readText())).split(/\r?\n/);
  expect(copied).toHaveLength(weeks + 1);
  expect(copied[0]!.split("\t")).toContain("XG");
});

test("公式: an existing JSON expression opens as text; leaving it unchanged keeps it a tree, a comment added keeps the hash", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const tree = ["GT", ["MA", "adj_close", 5], ["MA", "adj_close", 20]];
  const strategy = { ...spec, filters: [{ name: "短均线在长均线上", expr: tree }] };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-json-${STAMP}` } })).json();
  const before = await (await request.post("api/strategy_show", { data: { id: saved.id } })).json();
  await page.goto(`#/strategy?id=${saved.id}`);
  const box = page.locator("#loc-filters-0").getByLabel("公式", { exact: true });
  await expect(box).toHaveValue("MA(CLOSE, 5) > MA(CLOSE, 20)");
  await box.focus();
  await blur(page);
  // Nothing changed: nothing to save, and the strategy keeps its tree.
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
  await box.fill("{五日均线在二十日均线上}\nMA(CLOSE, 5) > MA(CLOSE, 20)");
  await blur(page);
  // The button is off while the save is under way, too: wait for the save's answer, then for the page to say saved.
  const saving = page.waitForResponse((r) => r.url().endsWith("/api/strategy_save"));
  await page.getByRole("button", { name: "保存", exact: true }).click();
  expect((await saving).ok()).toBe(true);
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
  const after = await (await request.post("api/strategy_show", { data: { id: saved.id } })).json();
  expect(after.strategy.filters[0].expr.text).toBe("{五日均线在二十日均线上}\nMA(CLOSE, 5) > MA(CLOSE, 20)");
  expect(after.strategy_hash).toBe(before.strategy_hash);
  expect(before.strategy.filters[0].expr).toEqual(tree);
});

/* ---------- F10 S4.2: sell rules ---------- */

test("卖出规则: a strategy saved before them opens as 调仓时不再入选就卖 with no rule, and stays unchanged", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const before = await (await request.post("api/strategy_show", { data: { id: preset } })).json();
  await page.goto(`#/strategy?id=${preset}`);
  const card = page.getByRole("region", { name: "卖出规则" });
  await expect(card.getByRole("group", { name: "卖出方式" }).getByRole("button", { name: "调仓时不再入选就卖" })).toHaveAttribute("aria-pressed", "true");
  for (const box of await card.getByRole("checkbox").all()) await expect(box).not.toBeChecked();
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
  // A rule switched on and off again leaves the strategy as it was.
  await card.getByRole("checkbox", { name: "止损", exact: true }).check();
  await expect(card.getByLabel("止损", { exact: true }).and(page.locator("input.num"))).toHaveValue("10");
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeEnabled();
  await card.getByRole("checkbox", { name: "止损", exact: true }).uncheck();
  await expect(page.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
  const after = await (await request.post("api/strategy_show", { data: { id: preset } })).json();
  expect(after.strategy_hash).toBe(before.strategy_hash);
});

test("卖出规则: by rules needs a rule that sells; with 止损 on and a sell formula it checks, its picks show the simulated holdings", async ({ page, request }) => {
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加因子" }).click();
  const card = page.getByRole("region", { name: "卖出规则" });
  await card.getByRole("button", { name: "入选只决定买入" }).click();
  await expect(card.locator(".warnbox")).toContainText("至少要打开一条会卖出的规则");
  await card.getByRole("checkbox", { name: "止损", exact: true }).check();
  await expect(card.locator(".warnbox")).toHaveCount(0);
  await card.getByRole("checkbox", { name: "卖出公式" }).check();
  // A sell formula starts from the backend's sell example (weekly J below K) and is checked as a condition.
  await expect(card.getByRole("group", { name: "周期" }).getByRole("button", { name: "周线" })).toHaveAttribute("aria-pressed", "true");
  await expect(card.getByRole("status", { name: "公式检查结果" })).toContainText("条件公式");
  await expect(page.locator(".has-err")).toHaveCount(0);
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  // Its picks: the simulated holdings, said to be simulated.
  const strategy = { ...spec, sell: { mode: "rules", stop_loss: 0.1 } };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-rules-${STAMP}` } })).json();
  await page.goto(`#/picks?id=${saved.id}`);
  const held = page.getByRole("region", { name: "模拟持仓" });
  await expect(held.getByRole("note", { name: "持仓来源" })).toContainText("模拟持仓");
  await expect(held.getByRole("table", { name: "模拟持仓" }).locator("tbody tr").first()).toBeVisible();
});

test("止损 10%: a backtest has stop-loss sells, said with the drop and the cost on their day", async ({ page, request }) => {
  const strategy = { ...spec, sell: { stop_loss: 0.1 } };
  const saved = await (await request.post("api/strategy_save", { data: { strategy, name: `e2e-stop-${STAMP}` } })).json();
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(saved.id);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  const run = /run=([0-9a-f]+)/.exec(page.url())![1];
  const sells = await (await request.post("api/runs_orders", { data: { id: run, side: "sell", limit: 500 } })).json();
  const stops = sells.rows.filter((o: { cause: string }) => o.cause === "stop_loss");
  expect(stops.length).toBeGreaterThan(0);
  await page.goto(`#/backtest?run=${run}&day=${stops[0].date}`);
  await expect(page.getByTestId("day")).toContainText(/止损：较成本下跌 \d+\.\d%（成本 \d+\.\d{2}，\d{4}-\d{2}-\d{2} 收盘 \d+\.\d{2}）/);
});

// F11: code mode. The backend's own examples and words; a problem's place is checked by what its underline covers and
// by what a click on it selects in the text.
const codeBox = (page: Page) => page.getByRole("textbox", { name: "策略代码" });
const codeState = (page: Page) => page.getByRole("status", { name: "代码检查结果" });
const selected = (box: Locator) => box.evaluate((a: HTMLTextAreaElement) => a.value.slice(a.selectionStart, a.selectionEnd));
let codeId = "";

async function newCode(page: Page) {
  await page.goto("#/strategy?new=pick");
  await page.getByRole("group", { name: "代码模式" }).getByRole("button", { name: "从空对象 {} 开始" }).click();
  await expect(codeBox(page)).toHaveValue("{}\n");
}

/** The first error whose words match: its underline covers token, and a click on it selects token in the text. */
async function expectError(page: Page, words: RegExp, token: string) {
  const item = page.getByRole("list", { name: "错误" }).getByRole("listitem").filter({ hasText: words }).first();
  await expect(item).toBeVisible();
  await expect.poll(() => page.getByTestId("code-underline-error").allTextContents()).toContain(token);
  await item.getByRole("button").first().click();
  expect(await selected(codeBox(page))).toBe(token);
  return item;
}

test("代码模式: the weekly KDJ example pasted has no error and shows the live preview; saved, it reopens exactly as written, marked 代码 in 我的策略", async ({ page, request }) => {
  const ref = await (await request.post("api/strategy_code_reference", { data: {} })).json();
  const kdj = ref.examples.find((x: { id: string }) => x.id === "weekly-kdj-rules");
  await newCode(page);
  // Pasted with a layout of its own (a blank line, more spaces): it comes back byte for byte.
  const text = kdj.code.replace("{\n", "{\n\n").replace('"top_n": ', '"top_n":   ');
  await codeBox(page).fill(text);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
  const name = `代码-${STAMP}`;
  await page.getByLabel("策略名称").fill(name);
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(page).toHaveURL(/#\/strategy\?id=/);
  await page.reload();
  await expect(codeBox(page)).toHaveValue(text);
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
  codeId = new URL(page.url()).hash.match(/id=([^&]+)/)![1]!;
  const shown = await (await request.post("api/strategy_show", { data: { id: codeId } })).json();
  expect(shown.mode).toBe("code");
  expect(shown.code).toBe(text);
  await page.goto("#/strategy?view=list");
  await expect(page.locator(".list-grid .inner", { hasText: name }).locator(".code-tag")).toHaveText("代码");
  await expect(page.locator(".list-grid .inner", { hasText: `e2e-preset-${STAMP}` }).locator(".code-tag")).toHaveCount(0);
});

test("代码模式: a trailing comma, a full-width comma, a code fence, top_m and a misspelt formula function are each underlined at their place and selected by a click; errors keep it from saving, warnings do not", doesNotNeed("screen"), async ({ page }) => {
  await newCode(page);
  const box = codeBox(page);
  const save = page.getByRole("button", { name: "保存", exact: true });
  const base = '{\n  "factors": [{"name": "动量", "expr": {"text": "C/REF(C,20)-1"}}],\n  "top_n": 10\n}\n';
  await page.getByLabel("策略名称").fill(`代码错误-${STAMP}`);
  await box.fill(base.replace('"top_n": 10', '"top_n": 10,'));
  await expectError(page, /多了逗号/, ",");
  await expect(save).toBeDisabled();
  await expect(page.getByRole("note", { name: "保存说明" })).toHaveText("有 1 个错误，改好才能保存");
  await box.fill(base.replace("}}],", "}}]，"));
  await expectError(page, /全角/, "，");
  await box.fill("```json\n" + base + "```\n");
  await expectError(page, /代码块/, "```json");
  await expect.poll(() => page.getByTestId("code-underline-error").allTextContents()).toContain("```");
  // The backend's one-click fix: the field's right name in place of the wrong one, nothing else changed.
  await box.fill(base.replace('"top_n"', '"top_m"'));
  const unknown = await expectError(page, /top_n/, '"top_m"');
  await unknown.getByRole("button", { name: /top_n/ }).last().click();
  await expect(box).toHaveValue(base);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  // In a formula: the place in the JSON text and in the formula's own text.
  await box.fill(base.replace("REF(", "REFF("));
  const formula = await expectError(page, /REFF/, "REFF");
  await expect(formula).toContainText("公式第 1 行第 3 列");
  await expect(save).toBeDisabled();
  // Warnings only: it saves.
  await box.fill(base.replace('"top_n": 10', '"top_n": 10,\n  "max_weight": 0.08'));
  await expect(codeState(page)).toHaveText(/^没有错误 · \d+ 条提醒$/);
  await expect(page.getByRole("list", { name: "提醒" })).toBeVisible();
  await expect(save).toBeEnabled();
});

test("代码模式: a formula written as a plain string and a misspelt field name are each fixed in one click (the backend's replacement for the value alone); then there is no error", doesNotNeed("screen"), async ({ page }) => {
  await newCode(page);
  const box = codeBox(page);
  const code = '{\n  "factors": [{"name": "动量", "expr": "CLOSE/REF(CLOSE,20)"}],\n  "top_n": 10\n}\n';
  await box.fill(code);
  const formula = await expectError(page, /是公式/, '"CLOSE/REF(CLOSE,20)"');
  await formula.getByRole("button", { name: '改成 {"text": "CLOSE/REF(CLOSE,20)"}' }).click();
  await expect(box).toHaveValue(code.replace('"CLOSE/REF(CLOSE,20)"', '{"text": "CLOSE/REF(CLOSE,20)"}'));
  await expect(codeState(page)).toHaveText(/^没有错误/);
  await box.fill(code.replace('"CLOSE/REF(CLOSE,20)"', '"closee"'));
  const field = await expectError(page, /closee/, '"closee"');
  await field.getByRole("button", { name: /close/ }).last().click();
  await expect(box).toHaveValue(code.replace('"CLOSE/REF(CLOSE,20)"', '"close"'));
  await expect(codeState(page)).toHaveText(/^没有错误/);
});

test("代码模式: 检查 runs the whole check with a trial on the latest day, each step's count and the picks; format re-indents without touching a formula and leaves broken text alone", async ({ page }) => {
  await page.goto(`#/strategy?id=${codeId}`);
  const box = codeBox(page);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  await page.getByRole("button", { name: "检查", exact: true }).click();
  const full = page.getByRole("region", { name: "完整检查" });
  await expect(full.getByText(/最后入选 \d+ 只/)).toBeVisible({ timeout: 60_000 });
  await expect(full.getByRole("list", { name: "检查的各层" }).getByRole("listitem")).toHaveCount(6);
  await expect(full.getByText(/^在 \d{4}-\d{2}-\d{2} 试跑$/)).toBeVisible();
  // Format: the formula text (with its \n and quotes) unchanged, the layout new.
  const before = await box.inputValue();
  const formulas = (t: string) => [...t.matchAll(/"text": ("(?:[^"\\]|\\.)*")/g)].map((m) => m[1]);
  await page.getByRole("button", { name: "格式化" }).click();
  const after = await box.inputValue();
  expect(after).not.toBe(before);
  expect(formulas(after)).toEqual(formulas(before));
  expect(JSON.parse(after)).toEqual(JSON.parse(before));
  await expect(full.getByText(/代码在检查以后改过/)).toBeVisible();
  // Not JSON: nothing changes, and the page says why.
  await box.fill(after.replace("{", "{,"));
  await page.getByRole("button", { name: "格式化" }).click();
  await expect(box).toHaveValue(after.replace("{", "{,"));
  await expect(page.getByRole("status").filter({ hasText: "格式化不了" })).toBeVisible();
  // While there is an error the preview stays on the last code without one, greyed, and says so.
  await expect(page.locator(".strat-aside").getByRole("status").filter({ hasText: "预览停在上一次正确的版本" })).toBeVisible();
  await expect(page.locator(".strat-aside .funnel.frozen")).toBeVisible();
});

test("代码模式: a check without a trial says why once: the trial's own warning when it failed, else that the code has errors or there is no data", doesNotNeed("screen"), async ({ page, request }) => {
  const saved = await (await request.post("api/strategy_save", { data: { code: await kdjExample(request), name: `e2e-code-no-trial-${STAMP}` } })).json();
  await page.goto(`#/strategy?id=${saved.id}`);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  // The whole check's answer as the backend gives it when the trial fails (the desktop app cannot do one yet), and
  // without that warning.
  const reason = "试跑要按最新一天的数据选一次股，桌面版还不能做这一步";
  let failed = true;
  let whole = 0;
  await page.route("**/api/strategy_code_check", async (route) => {
    if (!(route.request().postDataJSON() as { trial?: boolean }).trial) return route.fallback();
    whole++;
    const res = await route.fetch();
    const body = (await res.json()) as CodeCheck;
    const issues = body.issues.filter((i) => i.layer !== "trial");
    const warning: CodeIssue = { level: "warning", layer: "trial", code: "trial_failed", params: { reason }, text: `试跑没能完成：${reason}`, loc: [], path: [], position: null, formula_position: null, fix: null, replacement: null };
    const answer: CodeCheck = {
      ...body,
      trial: null,
      layers: body.layers.map((x) => (x.layer === "trial" ? { ...x, state: failed ? "warnings" : "skipped" } : x)),
      issues: failed ? [...issues, warning] : issues,
    };
    await route.fulfill({ response: res, json: answer });
  });
  const check = page.getByRole("button", { name: "检查", exact: true });
  const full = page.getByRole("region", { name: "完整检查" });
  const guess = full.getByText("这次没有试跑：代码还有错误，或者数据目录里还没有数据。");
  await check.click();
  await expect(full).toBeVisible();
  await expect(page.getByRole("list", { name: "提醒" })).toContainText(reason);
  await expect(guess).toHaveCount(0);
  await expect(full.getByText(/最后入选/)).toHaveCount(0);
  failed = false;
  await check.click();
  await expect(guess).toBeVisible();
  expect(whole).toBe(2);
});

test("代码模式: a code strategy picks and backtests like any other; its run is the run of a form strategy with the same settings", async ({ page, request }) => {
  // The same settings saved as a form strategy (before the pages load the strategy list).
  const shown = await (await request.post("api/strategy_show", { data: { id: codeId } })).json();
  const form = await (await request.post("api/strategy_save", { data: { strategy: shown.strategy, name: `表单-${STAMP}` } })).json();
  await page.goto(`#/picks?id=${codeId}`);
  await expect(page.locator(".picks-funnel .funnel button").first()).toBeVisible();
  await page.goto(`#/strategy?id=${codeId}`);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  await page.locator(".strat-bar").getByRole("link", { name: "回测" }).click();
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue(codeId);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 90_000 });
  const run = new URL(page.url()).hash.match(/run=([0-9a-f]+)/)![1];
  // Its backtest with the same dates and money is the same run.
  await page.goto("#/backtest");
  await page.getByLabel("策略", { exact: true }).selectOption(form.id);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(new RegExp(`run=${run}`), { timeout: 90_000 });
});

test("代码模式: long lines wrap by default with one number per line; an error far along a formula line is underlined on its word, wrapped or not, and the choice is kept", doesNotNeed("screen"), async ({
  page,
  request,
}) => {
  const ref = await (await request.post("api/strategy_code_reference", { data: {} })).json();
  const lines: string[] = ref.examples.find((x: { id: string }) => x.id === "weekly-kdj-rules").code.split("\n");
  // The last REF( on the longest formula line, misspelt: far past the box's width.
  const li = lines.reduce((best, l, i) => (l.length > lines[best]!.length ? i : best), 0);
  const k = lines[li]!.lastIndexOf("REF(");
  expect(k).toBeGreaterThan(200);
  lines[li] = lines[li]!.slice(0, k) + "REFF" + lines[li]!.slice(k + 3);
  await newCode(page);
  const box = codeBox(page);
  await box.fill(lines.join("\n"));
  const wrap = page.getByRole("switch", { name: "自动换行" });
  const toggle = page.locator(".code-bar label.switch");
  await expect(wrap).toBeChecked();
  await expect(page.locator(".code-num")).toHaveCount(lines.length);
  const row = page.locator(`.code-row[data-line="${li + 1}"]`);
  const under = page.getByTestId("code-underline-error").filter({ hasText: /^REFF$/ });
  for (const wrapped of [true, false]) {
    if (!wrapped) await toggle.click();
    await expect(wrap).toBeChecked({ checked: wrapped });
    // Wrapped, the line is several rows under one number; unwrapped, one row and the frame scrolls sideways.
    const high = (await row.boundingBox())!.height;
    if (wrapped) expect(high).toBeGreaterThan(60);
    else expect(high).toBeLessThan(25);
    await expectError(page, /REFF/, "REFF");
    await expect(under).toBeInViewport();
    // The underline is where the text box draws the word: a click in its middle puts the caret inside the word.
    const r = (await under.boundingBox())!;
    await page.mouse.click(r.x + r.width / 2, r.y + r.height / 2);
    const from = Number(await under.getAttribute("data-from"));
    const caret = await box.evaluate((a: HTMLTextAreaElement) => a.selectionStart);
    expect(caret).toBeGreaterThan(from);
    expect(caret).toBeLessThan(from + 4);
    // The text box never scrolls by itself (the frame does), so the copy behind it cannot drift.
    expect(await box.evaluate((a: HTMLTextAreaElement) => [a.scrollHeight - a.clientHeight, a.scrollWidth - a.clientWidth])).toEqual([0, 0]);
  }
  await page.reload();
  await expect(codeBox(page)).toHaveValue(lines.join("\n"));
  await expect(wrap).not.toBeChecked();
  await toggle.click();
  await expect(wrap).toBeChecked();
});

test("公式: a comment with an emoji before a misspelt name: the place and the underline still land on the name (columns in UTF-16)", doesNotNeed("expr_indicators", "screen"), async ({ page }) => {
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const formula = page.getByLabel("公式", { exact: true });
  await formula.fill("{📈}MA(AMOUT,5)>1");
  await expect(page.getByRole("alert", { name: "公式有问题" })).toContainText(/第 1 行第 8 列：不认识 AMOUT/);
  await expect(page.getByTestId("formula-underline")).toHaveText("AMOUT");
});

test("status bar: a failed update says when it failed and why in short; 查看原因 shows the backend's whole explanation", async ({ page }) => {
  // Replayed in the browser (nothing is downloaded): the backend's failed job when the BaoStock component is missing.
  const hint = "缺少 BaoStock 组件，没法下载数据：请在 wequant 目录里运行 uv sync --extra server 装上它，再重新启动 wequant";
  const job = {
    id: 990002, kind: "data_update", state: "failed", request: {}, data_version: null, data_version_name: null, position: null, fraction: 0, stage: "failed",
    params: { reason: hint }, text: `失败：${hint}`, created_at: "2026-12-12T05:32:00+00:00", started_at: "2026-12-12T05:32:00+00:00", ended_at: "2026-12-12T05:32:01+00:00", seq: 2,
    error: { exit: 69, name: "UNREACHABLE", message: "baostock is not installed", detail: [{ code: "source_missing", loc: [], message: "no module named baostock", hint }], complete: true },
  };
  await page.route("**/api/data_status", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), update_due: true } }));
  await page.route("**/api/jobs_start", (r) => r.fulfill({ json: job }));
  await page.route("**/api/jobs/990002/events?*", (r) => r.fulfill({ headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(job)}\n\n` }));
  await page.route("**/api/jobs_show", (r) => r.fulfill({ json: job }));
  await page.goto("#/");
  await page.getByRole("button", { name: "更新到今天" }).click();
  const last = page.getByRole("status", { name: "上次更新" });
  await expect(last).toContainText(/^12-1[12] \d{2}:\d{2} 更新失败：缺少 BaoStock 组件/);
  await last.getByRole("button", { name: "查看原因" }).click();
  await expect(page.getByRole("tooltip", { name: "更新失败的原因" })).toContainText("uv sync --extra server");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("tooltip", { name: "更新失败的原因" })).toHaveCount(0);
});

test("status bar: a running update says its stage in the backend's words and how long it has left", async ({ page }) => {
  // Replayed in the browser (nothing is downloaded): an update fetching a small by-stock list, about 4 minutes to go.
  const job = {
    id: 990003, kind: "data_update", state: "running", request: {}, data_version: null, data_version_name: null, position: null, fraction: 0.3, stage: "update_stocks",
    params: { code: "600000.SH", done: 3, total: 40 }, text: "正在下载 600000.SH 的行情（已完成 3/40 只）", eta_seconds: 230, error: null,
    created_at: "2026-12-12T05:32:00+00:00", started_at: "2026-12-12T05:32:00+00:00", ended_at: null, seq: 3,
  };
  await page.route("**/api/data_status", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), update_due: true } }));
  await page.route("**/api/jobs_start", (r) => r.fulfill({ json: job }));
  await page.route("**/api/jobs/990003/events?*", (r) => r.fulfill({ headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(job)}\n\n` }));
  await page.route("**/api/jobs_show", (r) => r.fulfill({ json: job }));
  await page.goto("#/");
  await page.getByRole("button", { name: "更新到今天" }).click();
  await expect(page.getByRole("status", { name: "正在更新" })).toHaveText("正在更新 · 正在下载 600000.SH 的行情（已完成 3/40 只），预计还要约 4 分钟");
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText("30%");
});

// Strategy files into the code window: dropped (a DataTransfer as the browser builds it) or chosen with 打开文件….
type DropFile = { name: string; text?: string; bytes?: number[]; repeat?: [string, number] };
async function dropFiles(page: Page, target: Locator, files: DropFile[], whileOver?: () => Promise<void>) {
  const dt = await page.evaluateHandle((fs: DropFile[]) => {
    const dt = new DataTransfer();
    for (const f of fs) dt.items.add(new File([f.repeat ? f.repeat[0].repeat(f.repeat[1]) : f.bytes ? new Uint8Array(f.bytes) : f.text!], f.name));
    return dt;
  }, files);
  await target.dispatchEvent("dragenter", { dataTransfer: dt });
  await target.dispatchEvent("dragover", { dataTransfer: dt });
  if (whileOver) await whileOver();
  await target.dispatchEvent("drop", { dataTransfer: dt });
}
const utf16le = (s: string) => Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(s, "utf16le")]);
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52];

async function kdjExample(request: APIRequestContext): Promise<string> {
  const ref = await (await request.post("api/strategy_code_reference", { data: {} })).json();
  return ref.examples.find((x: { id: string }) => x.id === "weekly-kdj-rules").code;
}

test("代码模式: a strategy file dropped on the code window replaces the text as one edit Ctrl+Z undoes, says so and is checked; dragging over says 松开载入策略文件; of several files the first loads", async ({ page, request }) => {
  const kdj = await kdjExample(request);
  await newCode(page);
  const box = codeBox(page);
  await dropFiles(page, box, [{ name: "周线 KDJ.json", text: kdj }], async () => {
    await expect(page.locator(".code-drop")).toHaveText("松开载入策略文件");
  });
  await expect(page.locator(".code-drop")).toHaveCount(0);
  await expect(box).toHaveValue(kdj);
  await expect(page.locator(".strat-bar").getByRole("status")).toHaveText("已载入 周线 KDJ.json（可以撤销）");
  // The caret at the start, nothing selected (a whole file is not a selection).
  expect(await box.evaluate((a: HTMLTextAreaElement) => [a.selectionStart, a.selectionEnd])).toEqual([0, 0]);
  await expect(codeState(page)).toHaveText(/^没有错误/);
  await expect(page.locator(".strat-aside .funnel")).toBeVisible();
  await box.focus();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(box).toHaveValue("{}\n");
  await dropFiles(page, page.locator(".code-bar"), [
    { name: "a.json", text: '{"top_n": 3}\n' },
    { name: "b.json", text: '{"top_n": 4}\n' },
  ]);
  await expect(box).toHaveValue('{"top_n": 3}\n');
  await expect(page.locator(".strat-bar").getByRole("status")).toHaveText(/^一次只载入一个文件：拖进来 2 个，载入的是第一个 a\.json。已载入 a\.json/);
});

test("代码模式: 打开文件… loads a UTF-16 file; a file of several strategies asks which one; an old export loads its strategy; a binary file and one over the backend's limit are refused, saying why, and the text stays", doesNotNeed("screen"), async ({ page }) => {
  await newCode(page);
  const box = codeBox(page);
  const input = page.getByRole("region", { name: "策略代码" }).locator("input[type=file]");
  const note = page.locator(".strat-bar").getByRole("status");
  const text = '{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C/REF(C,20)-1"}}],\n  "top_n": 5\n}\n';
  await input.setInputFiles({ name: "动量.json", mimeType: "application/json", buffer: utf16le(text.replace(/\n/g, "\r\n")) });
  await expect(box).toHaveValue(text);
  await expect(note).toHaveText("已载入 动量.json（可以撤销）");
  await expect(codeState(page)).toHaveText(/^没有错误/);
  const before = await box.inputValue();
  // Several strategies in one file: which one is asked; closing the choice leaves the text.
  await input.setInputFiles({ name: "两个.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify([{ top_n: 3 }, { name: "b", strategy: { top_n: 5 } }])) });
  const pick = page.getByRole("dialog", { name: "选一个策略载入" });
  await expect(pick.locator(".pick-item")).toHaveCount(2);
  await pick.getByRole("button", { name: "取消" }).click();
  await expect(pick).toHaveCount(0);
  await expect(box).toHaveValue(before);
  // An old export holds one strategy: its current version loads (as written in the file), undoably.
  const old = `动量-${STAMP}`;
  const exported = { format: 1, id: "s-x", name: old, versions: [{ note: "", strategy: { top_n: 3 } }, { note: "", strategy: { top_n: 5 } }] };
  await dropFiles(page, box, [{ name: "动量.wqstrategy", text: JSON.stringify(exported) }]);
  await expect(note).toHaveText(`已载入 动量.wqstrategy 里的“${old}”（可以撤销）`);
  await expect(box).toHaveValue('{"top_n":5}');
  await box.press("Control+z");
  await expect(box).toHaveValue(before);
  await input.setInputFiles({ name: "chart.png", mimeType: "image/png", buffer: Buffer.from(PNG) });
  await expect(note).toHaveText("没有载入 chart.png：这不是文本文件。策略文件是 .json 或 .txt 这样的文本。");
  await expect(box).toHaveValue(before);
  await input.setInputFiles({ name: "big.txt", mimeType: "text/plain", buffer: Buffer.from("a".repeat(200_001)) });
  await expect(note).toHaveText("没有载入 big.txt：策略代码最多 200,000 个字符，这个文件有 200,001 个。");
  await expect(box).toHaveValue(before);
});

test("新建策略: a strategy file dropped on the page starts a new code strategy named after the file; unsaved changes it would replace are asked about first, in the page", doesNotNeed("screen"), async ({ page, request }) => {
  const kdj = await kdjExample(request);
  await page.goto("#/strategy?new=pick");
  await expect(page.locator(".list-grid")).toBeVisible();
  await dropFiles(page, page.locator(".list-grid"), [{ name: "周线 KDJ.json", text: kdj }], async () => {
    await expect(page.locator(".page-drop")).toHaveText("松开：用这个文件新建一个代码策略");
  });
  const box = codeBox(page);
  await expect(box).toHaveValue(kdj);
  await expect(page.getByLabel("策略名称")).toHaveValue("周线 KDJ");
  await expect(page.locator(".strat-bar").getByRole("status")).toHaveText("已用 周线 KDJ.json 新建代码策略，还没保存");
  await expect(page.locator(".strat-bar .tag.code-tag")).toBeVisible();
  // The new strategy is not saved; another file dropped here would replace it: asked first.
  await page.goto("#/strategy?new=pick");
  await dropFiles(page, page.locator(".list-grid"), [{ name: "另一个.txt", text: '{"top_n": 3}\n' }]);
  const ask = page.getByRole("alertdialog", { name: "新建代码策略" });
  await expect(ask).toContainText("还有没保存的修改。用 另一个.txt 新建代码策略，这些修改会丢掉。");
  await ask.getByRole("button", { name: "取消" }).click();
  await expect(ask).toHaveCount(0);
  await expect(page.locator(".list-grid")).toBeVisible();
  await dropFiles(page, page.locator(".list-grid"), [{ name: "另一个.txt", text: '{"top_n": 3}\n' }]);
  await ask.getByRole("button", { name: "新建并载入" }).click();
  await expect(box).toHaveValue('{"top_n": 3}\n');
  await expect(page.getByLabel("策略名称")).toHaveValue("另一个");
});

test("today: each picked stock of a followed strategy opens its stock page for that day, by pointer or keyboard; the stock page says 从今日打开 and goes back there; the name opens the picks", async ({ page }) => {
  await page.goto(`#/strategy?id=${preset}`);
  await page.locator(".strat-bar label.switch").click();
  await expect(page.getByRole("switch", { name: "在今日显示" })).toBeChecked();
  await page.goto("#/");
  const card = page.getByRole("region", { name: `e2e-preset-${STAMP}` });
  const rows = card.locator("a.line");
  await expect(rows.first()).toBeVisible();
  const first = (await rows.first().getAttribute("href"))!;
  expect(first).toMatch(/^#\/stock\/[0-9A-Z.]+\?date=\d{4}-\d{2}-\d{2}&from=today$/);
  const code = decodeURIComponent(first.match(/#\/stock\/([^?]+)/)![1]!);
  await rows.first().click();
  await expect(page).toHaveURL(new RegExp(`#/stock/${code.replace(".", "\\.")}\\?date=`));
  const back = page.locator(".note", { hasText: "从今日打开" });
  await expect(back).toBeVisible();
  await back.getByRole("link", { name: "返回" }).click();
  await expect(page).toHaveURL(/#\/$/);
  await expect(rows.first()).toBeVisible();
  // Keyboard: from the strategy's name, Tab reaches the first stock; Enter opens it.
  await card.getByRole("link", { name: `e2e-preset-${STAMP}` }).focus();
  await page.keyboard.press("Tab");
  await expect(rows.first()).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(rows.nth(1)).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`#/stock/${code.replace(".", "\\.")}\\?date=.*from=today`));
  await page.goBack();
  await card.getByRole("link", { name: `e2e-preset-${STAMP}` }).click();
  await expect(page).toHaveURL(new RegExp(`#/picks\\?id=${preset}`));
});

// F12 (S4.10): strategy files are plain JSON, one strategy or several; 我的策略 exports a selection and imports with a
// preview; the code window loads one of several.
const exportedText = async (request: APIRequestContext, ids: string[], history: boolean) => {
  const out = await (await request.post("api/strategy_export", { data: { ids, history } })).json();
  return (await request.get(`api/exports/${encodeURIComponent(basename(out.path))}`)).text();
};
const download = async (page: Page, click: () => Promise<void>) => {
  const d = page.waitForEvent("download");
  await click();
  const got = await d;
  return { name: got.suggestedFilename(), text: (await import("node:fs")).readFileSync((await got.path())!, "utf8") };
};
const listRegion = (page: Page) => page.getByRole("region", { name: "我的策略" });
const importDialog = (page: Page) => page.getByRole("dialog", { name: "导入策略" });
const indeterminate = (box: Locator) => box.evaluate((x: HTMLInputElement) => x.indeterminate);

/** strategy_list with the App's own field: saved strategies whose files do not read (absent when there are none). */
const UNREADABLE = [
  { id: "s-lost", name: "读不出来的动量", code: "hash_mismatch", hint: "〔后端〕版本 1、2 的文件都读不出来。" },
  { id: "s-newer", name: null, code: "saved_by_newer", hint: "〔后端〕这个策略是用更新版本的 WeQuant 保存的，它没有坏。" },
];

test("我的策略: strategies whose files do not read are named under the list with the backend's reason and no buttons, those a newer WeQuant saved apart as not damaged; with none, nothing is said", async ({ page, request }) => {
  const saved = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-unreadable-${STAMP}` } })).json();
  const list = listRegion(page);
  const block = page.getByRole("region", { name: "读不出来的策略" });
  const newer = page.getByRole("region", { name: "更新版本的 WeQuant 保存的策略" });
  const row = list.locator(".strategy-item", { hasText: saved.name });
  // The answer as it is, without the field.
  await page.goto("#/strategy?view=list");
  await expect(row).toBeVisible();
  await expect(block).toHaveCount(0);
  await expect(newer).toHaveCount(0);
  await expect(page.getByText("读不出来")).toHaveCount(0);
  // With the field, beside the strategies that read.
  await page.route("**/api/strategy_list", async (route) => {
    const body = await (await route.fetch()).json();
    await route.fulfill({ json: { ...body, unreadable: UNREADABLE } });
  });
  await page.reload();
  await expect(block.getByRole("heading")).toHaveText("有 1 个策略读不出来，文件还在，没有被删除");
  await expect(block.getByRole("listitem")).toHaveText([`读不出来的动量${UNREADABLE[0]!.hint}`]);
  await expect(newer.getByRole("heading")).toHaveText("有 1 个策略是更新版本的 WeQuant 保存的，没有坏，更新 WeQuant 以后就能看");
  await expect(newer.getByRole("listitem")).toHaveText([`s-newer${UNREADABLE[1]!.hint}`]);
  for (const b of [block, newer]) await expect(b.locator("a, button, input, select")).toHaveCount(0);
  // Under the list, and no part of it: neither counted nor chosen with 全选.
  await expect(row).toBeVisible();
  expect((await block.boundingBox())!.y).toBeGreaterThan((await list.locator(".list-grid").boundingBox())!.y);
  const n = await list.locator(".strategy-item").count();
  await expect(list.getByText(`${n} 个策略`, { exact: true })).toBeVisible();
  await list.getByRole("checkbox", { name: "全选" }).check();
  await expect(list.getByRole("button", { name: `导出选中的 ${n} 个` })).toBeVisible();
  // Alone, they are not "nothing saved yet".
  await page.unroute("**/api/strategy_list");
  await page.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [], unreadable: UNREADABLE } }));
  await page.reload();
  await expect(block.getByRole("listitem")).toHaveCount(1);
  await expect(newer.getByRole("listitem")).toHaveCount(1);
  await expect(page.getByText("还没有保存过策略")).toHaveCount(0);
});

/** A strategy of the test's own: no other has its content, as a run is named after every strategy with the content. */
const ownStrategy = async (request: APIRequestContext, name: string, top_n: number) =>
  (await (await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n, backups: 1 }, name: `${name}-${STAMP}` } })).json()) as { id: string; name: string };

/** 开始回测 pressed on 回测: the strategy its request names, which must be the one the selector has chosen and shows.
 * Nothing is run; the page is loaded afresh after. */
async function startedStrategy(page: Page): Promise<string | undefined> {
  const choice = page.getByLabel("策略", { exact: true });
  const [value, option] = await choice.evaluate((x: HTMLSelectElement) => [x.value, x.selectedOptions[0]?.value]);
  expect(option).toBe(value);
  await page.route("**/api/jobs_start", () => undefined); // never answered; the reload below drops it
  const sent = page.waitForRequest("**/api/jobs_start");
  await page.getByRole("button", { name: "开始回测" }).click();
  const id = ((await sent).postDataJSON() as { request: { saved?: { id: string } } }).request.saved?.id;
  await page.unroute("**/api/jobs_start");
  await page.reload();
  expect(id).toBe(value);
  return id;
}

test.describe("a saved strategy whose files do not read, on the other pages", () => {
  // The strategy itself is refused (422, logged by Chrome).
  test.use({ allowConsole: [/status of 422/] });
  const hint = "〔后端〕这个策略的版本文件都读不出来。";

  /** A saved strategy left out of strategy_list as the App leaves it (with `only`, every other one too), and refused. */
  async function unreadable(page: Page, { id, name }: { id: string; name: string }, only = false, code = "hash_mismatch") {
    await page.route("**/api/strategy_list", async (route) => {
      const body = await (await route.fetch()).json();
      const rows = only ? [] : (body.rows as { id: string }[]).filter((s) => s.id !== id);
      await route.fulfill({ json: { ...body, rows, unreadable: [{ id, name, code, hint }] } });
    });
    for (const op of ["strategy_show", "screen"])
      await page.route(`**/api/${op}`, async (route) => {
        const asked = route.request().postDataJSON() as { id?: string; saved?: { id?: string } };
        if ((asked.id ?? asked.saved?.id) !== id) return route.fallback();
        const detail = [{ code, message: "none of its version files can be read: 1", loc: [], path: [], position: null, hint }];
        await route.fulfill({ status: 422, json: { name: "USAGE", exit: 2, message: "refused", detail, complete: true } });
      });
  }

  test("今日 says why a followed one is missing, its backtests keep its name, 回测 and 选股 show it as chosen, and 策略 opened on it says why", async ({ page, request }) => {
    const own = await ownStrategy(request, "e2e-lost", 3);
    const { id, name } = own;
    const run = await apiRun(request, { saved: { id } });
    await unreadable(page, own);
    await page.addInitScript((id) => {
      localStorage.setItem("wequant.follow", JSON.stringify([id]));
      localStorage.setItem("wequant.strategy.last", id);
    }, id);
    const shown = () => page.getByLabel("策略", { exact: true }).evaluate((x: HTMLSelectElement) => x.selectedOptions[0]?.textContent);
    await page.goto("#/");
    const follow = page.getByRole("region", { name: "我关注的策略" });
    await expect(follow.getByText(`${name}（读不出来）`, { exact: true })).toBeVisible();
    await expect(follow.getByText(hint, { exact: true })).toBeVisible();
    await expect(follow.getByText("还没有关注的策略")).toHaveCount(0);
    const runs = page.getByRole("region", { name: "最近的回测" });
    await expect(runs.locator(`a[href*="${run}"]`)).toContainText(name);
    await expect(runs.locator(`a[href*="${run}"]`)).not.toContainText("未保存的策略");
    // The strategy the new backtest would run is the one the selector shows.
    await page.goto(`#/backtest?run=${run}`);
    await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
    await expect.poll(shown).toBe(`${name}（读不出来）`);
    expect(await startedStrategy(page)).toBe(id);
    await page.goto(`#/picks?id=${id}`);
    await expect.poll(shown).toBe(`${name}（读不出来）`);
    await page.goto("#/strategy");
    await expect(page.getByText("打不开这个策略")).toBeVisible();
    await expect(page.getByText(hint)).toBeVisible();
  });

  test("今日, 回测 and 选股 name one a newer WeQuant saved as needing the update, not as damaged; alone, it is said so too", async ({ page, request }) => {
    const own = await ownStrategy(request, "e2e-newer", 5);
    const { id, name } = own;
    await page.route("**/api/runs_list", (r) => r.fulfill({ json: { total: 0, offset: 0, limit: 100, rows: [] } }));
    await unreadable(page, own, false, "saved_by_newer");
    await page.addInitScript((id) => {
      localStorage.setItem("wequant.follow", JSON.stringify([id]));
      localStorage.setItem("wequant.strategy.last", id);
    }, id);
    const shown = () => page.getByLabel("策略", { exact: true }).evaluate((x: HTMLSelectElement) => x.selectedOptions[0]?.textContent);
    const said = `${name}（要更新 WeQuant）`;
    await page.goto("#/");
    await expect(page.getByRole("region", { name: "我关注的策略" }).getByText(said, { exact: true })).toBeVisible();
    await page.goto(`#/backtest?use=${id}`);
    await expect.poll(shown).toBe(said);
    await page.goto(`#/picks?id=${id}`);
    await expect.poll(shown).toBe(said);
    await expect(page.locator("main")).not.toContainText("（读不出来）");
    await page.unroute("**/api/strategy_list");
    await unreadable(page, own, true, "saved_by_newer");
    for (const [hash, block] of [["#/picks", "选股设置"], ["#/backtest", "回测结果"]] as const) {
      await page.goto(hash);
      await page.reload();
      await expect(page.getByRole("region", { name: block })).toContainText("已保存的策略都是更新版本的 WeQuant 保存的，没有坏，更新 WeQuant 以后就能看。");
    }
  });

  test("with no other strategy: 选股 and 回测 say that none reads and lead to 我的策略, which 策略 opens on", async ({ page }) => {
    await unreadable(page, { id: preset, name: `e2e-preset-${STAMP}` }, true);
    await page.route("**/api/runs_list", (r) => r.fulfill({ json: { total: 0, offset: 0, limit: 100, rows: [] } }));
    const all = "已保存的策略都读不出来，文件还在，没有被删除。";
    for (const [hash, block] of [["#/picks", "选股设置"], ["#/backtest", "回测结果"]] as const) {
      await page.goto(hash);
      const card = page.getByRole("region", { name: block });
      await expect(card.getByText(all)).toBeVisible();
      await expect(card.getByText("还没有策略")).toHaveCount(0);
      await expect(card.getByRole("link", { name: "去策略页新建" })).toHaveCount(0);
      await card.getByRole("link", { name: "去我的策略看原因" }).click();
      await expect(page).toHaveURL(/#\/strategy\?view=list$/);
    }
    await page.goto("#/strategy");
    await expect(page.getByRole("region", { name: "读不出来的策略" }).getByText(hint)).toBeVisible();
    await expect(page.getByRole("region", { name: "新建策略" })).toHaveCount(0);
  });
});

test("回测: a run's strategy that is not in 我的策略 any more is chosen as such, not shown as another strategy", async ({ page, request }) => {
  const { id } = await ownStrategy(request, "e2e-gone", 4);
  const run = await apiRun(request, { saved: { id } });
  await page.route("**/api/strategy_list", async (route) => {
    const body = await (await route.fetch()).json();
    await route.fulfill({ json: { ...body, rows: (body.rows as { id: string }[]).filter((s) => s.id !== id) } });
  });
  await page.goto(`#/backtest?run=${run}`);
  const choice = page.getByLabel("策略", { exact: true });
  await expect.poll(() => choice.evaluate((x: HTMLSelectElement) => x.selectedOptions[0]?.textContent)).toBe("（不在我的策略里）");
  expect(await startedStrategy(page)).toBe(id);
  // Another one chosen: shown and sent alike.
  await expect(choice.locator("option").nth(1)).toBeAttached();
  const other = (await choice.locator("option").evaluateAll((all) => all.map((x) => (x as HTMLOptionElement).value))).find((v) => v !== id && v !== "__draft")!;
  await choice.selectOption(other);
  await expect(choice).toHaveValue(other);
  expect(await startedStrategy(page)).toBe(other);
});

test("导入: a name that a strategy whose files do not read has is said to be taken, by one a newer WeQuant saved as such; one without a name is not compared", async ({ page }) => {
  const [lost, free] = [`e2e-import-lost-${STAMP}`, `e2e-import-free-${STAMP}`];
  await page.route("**/api/strategy_list", async (route) => {
    const body = await (await route.fetch()).json();
    const row = { code: "hash_mismatch", hint: "〔后端〕读不出来。" };
    await route.fulfill({ json: { ...body, unreadable: [{ ...row, id: "s-lost", name: lost }, { ...row, id: "s-nameless", name: null }, { ...row, id: "s-newer", name: `${lost}-新`, code: "saved_by_newer" }] } });
  });
  await page.goto("#/strategy?view=list");
  const file = JSON.stringify([{ name: lost, strategy: { ...spec, top_n: 12 } }, { name: free, strategy: { ...spec, top_n: 13 } }]);
  await listRegion(page).locator("input[type=file]").setInputFiles({ name: "两个.json", mimeType: "application/json", buffer: Buffer.from(file) });
  const rows = importDialog(page).getByRole("table", { name: "文件里的策略" }).locator("tbody tr");
  const said = "已有同名，那个策略现在读不出来";
  await expect(rows.nth(0)).toContainText(said);
  await expect(rows.nth(1)).not.toContainText(said);
  await rows.nth(0).getByLabel("第 1 个策略的名字").fill(`${lost}-改`);
  await expect(rows.nth(0)).not.toContainText(said);
  await rows.nth(1).getByLabel("第 2 个策略的名字").fill(lost);
  await expect(rows.nth(1)).toContainText(said);
  await rows.nth(1).getByLabel("第 2 个策略的名字").fill(`${lost}-新`);
  await expect(rows.nth(1)).toContainText("已有同名，那个策略要更新 WeQuant 才能看");
  await rows.nth(1).getByLabel("第 2 个策略的名字").fill("");
  await expect(rows.nth(1)).not.toContainText(said);
});

test("我的策略: 全选 is checked, half or not as strategies are chosen; one chosen exports the strategy itself named after it (a code strategy as typed); several with their history export one array; a row's 导出 exports that one alone", async ({ page, request }) => {
  const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;
  const a = await (await request.post("api/strategy_save", { data: { code, name: `e2e-f12-code-${STAMP}` } })).json();
  const b = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 7 }, name: `e2e-f12-form-${STAMP}` } })).json();
  await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 8 }, id: b.id, note: "改成 8 只" } });
  await page.goto("#/strategy?view=list");
  const list = listRegion(page);
  const all = list.getByRole("toolbar", { name: "选中的策略" }).getByRole("checkbox", { name: "全选" });
  await expect(all).not.toBeChecked();
  expect(await indeterminate(all)).toBe(false);
  await list.getByRole("checkbox", { name: `选中 ${a.name}` }).check();
  expect(await indeterminate(all)).toBe(true);
  const one = await download(page, () => list.getByRole("button", { name: "导出选中的 1 个" }).click());
  expect(one.name).toBe(`${a.name}.json`);
  expect(one.text).toBe(`${code}\n`);
  await list.getByRole("checkbox", { name: `选中 ${b.name}` }).check();
  await list.getByLabel("带上历史版本").check();
  const two = await download(page, () => list.getByRole("button", { name: "导出选中的 2 个" }).click());
  expect(two.name).toMatch(/^策略-\d{4}-\d{2}-\d{2}\.json$/);
  const doc = JSON.parse(two.text) as { name: string; mode: string; strategy: object; history?: { note?: string }[] }[];
  expect(doc.map((x) => x.name).sort()).toEqual([a.name, b.name].sort());
  const form = doc.find((x) => x.name === b.name)!;
  expect(form.mode).toBe("form");
  expect(form.history).toHaveLength(1);
  expect(doc.find((x) => x.name === a.name)!.history).toBeUndefined();
  // 全选 chooses every strategy, again none.
  await all.click();
  await expect(all).toBeChecked();
  expect(await indeterminate(all)).toBe(false);
  const n = await list.locator(".strategy-item").count();
  await expect(list.getByRole("button", { name: `导出选中的 ${n} 个` })).toBeVisible();
  await all.click();
  await expect(all).not.toBeChecked();
  await expect(list.getByRole("button", { name: /^导出选中的/ })).toHaveCount(0);
  // A row's 导出: that strategy alone, without its history.
  const row = await download(page, () => list.locator(".strategy-item", { has: page.getByRole("link", { name: b.name, exact: true }) }).getByRole("button", { name: "导出" }).click());
  expect(row.name).toBe(`${b.name}.json`);
  expect(Array.isArray(JSON.parse(row.text))).toBe(false);
  expect(JSON.parse(row.text).top_n).toBe(8);
});

test("导入: an export of several with history imports back the same strategies (same hashes and versions); ones already in the library start unchosen, names taken get (2) as the dialog says, a name edited is kept; the list says what came and marks it", async ({ page, request }) => {
  const a = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 9 }, name: `e2e-f12-trip-a-${STAMP}` } })).json();
  await request.post("api/strategy_save", { data: { strategy: { ...spec, top_n: 10 }, id: a.id, note: "第二版" } });
  const b = await (await request.post("api/strategy_save", { data: { code: '{"top_n": 4, "factors": [{"name": "量", "expr": {"text": "MA(V, 5)"}}]}', name: `e2e-f12-trip-b-${STAMP}` } })).json();
  const text = await exportedText(request, [a.id, b.id], true);
  await page.goto("#/strategy?view=list");
  await listRegion(page).locator("input[type=file]").setInputFiles({ name: "两个.json", mimeType: "application/json", buffer: Buffer.from(text) });
  const d = importDialog(page);
  const rows = d.getByRole("table", { name: "文件里的策略" }).locator("tbody tr");
  await expect(rows).toHaveCount(2);
  await expect(d.getByRole("status", { name: "已选" })).toHaveText("已选 0 / 共 2 个");
  await expect(rows.nth(0)).toContainText(`已有同名，改为 ${a.name} (2)`);
  await expect(rows.nth(0)).toContainText(`库里已经有：${a.name}`);
  await expect(rows.nth(0).getByRole("checkbox")).not.toBeChecked();
  await expect(rows.nth(0).locator("td").nth(3)).toHaveText("2");
  await expect(rows.nth(1).getByLabel("第 2 个策略的模式")).toHaveValue("code");
  await expect(d.getByRole("button", { name: "导入选中的 0 个" })).toBeDisabled();
  await d.getByRole("checkbox", { name: "全选" }).check();
  await expect(d.getByRole("status", { name: "已选" })).toHaveText("已选 2 / 共 2 个");
  await rows.nth(1).getByLabel("第 2 个策略的名字").fill(`${b.name}-改`);
  await d.getByRole("button", { name: "导入选中的 2 个" }).click();
  await expect(d).toHaveCount(0);
  await expect(page).toHaveURL(/view=list/);
  await expect(page.getByRole("status", { name: "导入结果" })).toContainText(`已导入 2 个策略：${a.name} (2)、${b.name}-改`);
  await expect(listRegion(page).locator(".strategy-item.fresh")).toHaveCount(2);
  const rowsNow = (await (await request.post("api/strategy_list", { data: {} })).json()).rows as { name: string; current_hash: string; versions: number; mode: string }[];
  const got = (name: string) => rowsNow.find((r) => r.name === name)!;
  expect(got(`${a.name} (2)`).current_hash).toBe(got(a.name).current_hash);
  expect(got(`${a.name} (2)`).versions).toBe(2);
  expect(got(`${b.name}-改`).current_hash).toBe(got(b.name).current_hash);
  expect(got(`${b.name}-改`).mode).toBe("code");
  // Another strategy page forgets the mark.
  await page.goto("#/strategy?new=pick");
  await page.goto("#/strategy?view=list");
  await expect(listRegion(page).locator(".strategy-item.fresh")).toHaveCount(0);
});

test("导入: rows with errors cannot be chosen and open in the code window to be fixed; 全选 takes every row that can be imported; a file that is not JSON says where and opens in the code window", async ({ page }) => {
  // The preset once more (the same content: no new version), so that ops.json has strategy_save for this test: what
  // beforeAll calls is not recorded there, and the third row needs the preset.
  await page.request.post("api/strategy_save", { data: { strategy: spec, id: preset } });
  const good = `e2e-f12-good-${STAMP}`;
  const bad = `e2e-f12-bad-${STAMP}`;
  const file = JSON.stringify([{ name: good, strategy: { ...spec, top_n: 11 } }, { name: bad, strategy: { top_n: 3, factors: [{ name: "x", expr: { text: "CROS(C, MA(C, 5))" } }] } }, spec], null, 2);
  await page.goto("#/strategy?view=list");
  const list = listRegion(page);
  await list.locator("input[type=file]").setInputFiles({ name: "三个.json", mimeType: "application/json", buffer: Buffer.from(file) });
  const d = importDialog(page);
  const rows = d.locator("tbody tr");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0).getByRole("checkbox")).toBeChecked();
  await expect(rows.nth(0)).toContainText("通过");
  await expect(rows.nth(1).getByRole("checkbox")).toBeDisabled();
  await expect(rows.nth(1)).toContainText("1 个错误");
  await expect(rows.nth(1)).toContainText(/第 \d+ 行第 \d+ 列：.*CROS/);
  // Already in the library (the same strategy as the preset): not chosen at first, 全选 takes it.
  await expect(rows.nth(2)).toContainText("库里已经有：");
  await expect(rows.nth(2).getByRole("checkbox")).not.toBeChecked();
  const all = d.getByRole("checkbox", { name: "全选" });
  expect(await indeterminate(all)).toBe(true);
  await all.click();
  await expect(d.getByRole("status", { name: "已选" })).toHaveText("已选 2 / 共 3 个");
  expect(await indeterminate(all)).toBe(false);
  await all.click();
  await expect(d.getByRole("status", { name: "已选" })).toHaveText("已选 0 / 共 3 个");
  // The row with an error opens as a new code strategy with its text.
  await rows.nth(1).getByRole("button", { name: "在代码窗口打开" }).click();
  await expect(d).toHaveCount(0);
  const box = codeBox(page);
  await expect(box).toHaveValue(/"CROS\(C, MA\(C, 5\)\)"/);
  expect(JSON.parse(await box.inputValue()).top_n).toBe(3);
  await expect(page.getByLabel("策略名称")).toHaveValue(bad);
  await expect(page.locator(".strat-bar").getByRole("status")).toHaveText(`已用 三个.json 里的“${bad}”新建代码策略，还没保存`);
  await expect(codeState(page)).toHaveText(/1 个错误/);
  // A file that is not JSON: where it breaks, and the code window for it.
  await page.goto("#/strategy?view=list");
  await list.locator("input[type=file]").setInputFiles({ name: "坏.json", mimeType: "application/json", buffer: Buffer.from('{\n  "top_n": 3,,\n}\n') });
  await expect(d).toContainText("文件本身有问题，读不出策略：");
  await expect(d.locator(".serrors")).toContainText(/第 2 行第 \d+ 列/);
  await d.getByRole("button", { name: "在代码窗口打开" }).click();
  const ask = page.getByRole("alertdialog", { name: "新建代码策略" });
  await ask.getByRole("button", { name: "新建并载入" }).click();
  await expect(box).toHaveValue('{\n  "top_n": 3,,\n}\n');
});

test("导入: a file dropped on 我的策略 opens the import dialog (松开导入策略文件 while dragging); its one strategy is chosen and imports as typed; an old .wqstrategy imports with its versions", async ({ page, request }) => {
  const one = `{\n    "top_n": 12,\n    "factors": [{"name": "动量", "expr": {"text": "C / REF(C, 10) - 1"}}]\n}\n`;
  await page.goto("#/strategy?view=list");
  const list = listRegion(page);
  await dropFiles(page, list, [{ name: `单个-${STAMP}.json`, text: one }], async () => {
    await expect(list.locator(".code-drop")).toHaveText("松开导入策略文件");
  });
  const d = importDialog(page);
  await expect(d.locator("tbody tr")).toHaveCount(1);
  await expect(d.locator("tbody tr").getByRole("checkbox")).toBeChecked();
  await expect(d.getByLabel("第 1 个策略的名字")).toHaveValue(`单个-${STAMP}`);
  await d.getByRole("button", { name: "导入选中的 1 个" }).click();
  await expect(page.getByRole("status", { name: "导入结果" })).toContainText(`已导入 1 个策略：单个-${STAMP}`);
  const rows = (await (await request.post("api/strategy_list", { data: {} })).json()).rows as { id: string; name: string; versions: number }[];
  const made = rows.find((r) => r.name === `单个-${STAMP}`)!;
  expect((await (await request.post("api/strategy_show", { data: { id: made.id } })).json()).code).toBe(one);
  // An old .wqstrategy (no longer written): imported in the form, with both versions.
  const old = { format: 1, id: "s-old", name: `旧-${STAMP}`, versions: [{ note: "第一版", strategy: { ...spec, top_n: 13 } }, { note: "", strategy: { ...spec, top_n: 14 } }] };
  await list.locator("input[type=file]").setInputFiles({ name: "旧.wqstrategy", mimeType: "application/octet-stream", buffer: Buffer.from(JSON.stringify(old)) });
  await expect(d.getByText("旧的 .wqstrategy 文件")).toBeVisible();
  await expect(d.getByLabel("第 1 个策略的模式")).toHaveValue("form");
  await d.getByRole("button", { name: "导入选中的 1 个" }).click();
  await expect(page.getByRole("status", { name: "导入结果" })).toContainText(`已导入 1 个策略：旧-${STAMP}`);
  const after = (await (await request.post("api/strategy_list", { data: {} })).json()).rows as { name: string; versions: number; mode: string }[];
  expect(after.find((r) => r.name === `旧-${STAMP}`)).toMatchObject({ versions: 2, mode: "form" });
});

test("代码模式: a file of several strategies dropped on the code window asks which one; the one chosen loads as written in the file (undoably); 全部导入… opens the import dialog on the same file", doesNotNeed("screen"), async ({ page }) => {
  const items = [{ name: `甲-${STAMP}`, strategy: { top_n: 2 } }, { name: `乙-${STAMP}`, strategy: { ...spec, top_n: 15 } }, { top_n: 1 }];
  const file = JSON.stringify(items, null, 2);
  await newCode(page);
  const box = codeBox(page);
  await dropFiles(page, box, [{ name: "几个.json", text: file }]);
  const pick = page.getByRole("dialog", { name: "选一个策略载入" });
  await expect(pick).toContainText("几个.json 里有 3 个策略，选一个载入代码窗口。");
  await expect(pick.locator(".pick-item")).toHaveCount(3);
  await pick.getByRole("button", { name: new RegExp(`乙-${STAMP}`) }).click();
  await expect(pick).toHaveCount(0);
  expect(JSON.parse(await box.inputValue())).toEqual(items[1]!.strategy);
  await expect(box).toHaveValue(JSON.stringify(items[1]!.strategy, null, 2).replace(/\n/g, "\n    "));
  await expect(page.locator(".strat-bar").getByRole("status")).toHaveText(`已载入 几个.json 里的“乙-${STAMP}”（可以撤销）`);
  await box.press("Control+z");
  await expect(box).toHaveValue("{}\n");
  await dropFiles(page, box, [{ name: "几个.json", text: file }]);
  await pick.getByRole("button", { name: "全部导入…" }).click();
  const d = importDialog(page);
  await expect(d.locator("tbody tr")).toHaveCount(3);
  await d.getByRole("button", { name: "取消" }).click();
  await expect(d).toHaveCount(0);
  await expect(box).toHaveValue("{}\n");
});

test("backtest 高级: a number typed key by key stays as typed (0.0005, not 5), an emptied one shows the default again, and the run uses them; 保留 keeps a run from 删除 until taken back", async ({ page }) => {
  await page.goto("#/backtest");
  const form = page.getByRole("region", { name: "新建回测" });
  await form.getByLabel("策略", { exact: true }).selectOption(preset);
  await form.getByRole("button", { name: /^高级/ }).click();
  const rate = form.getByLabel("佣金率");
  const least = form.getByLabel("最低佣金（元）");
  const slip = form.getByLabel("滑点（基点）");
  const leastDefault = await least.inputValue();
  expect(leastDefault).not.toBe("");
  await rate.selectText();
  await rate.pressSequentially("0.0005");
  await expect(rate).toHaveValue("0.0005");
  await slip.selectText();
  await slip.pressSequentially("2.5");
  await expect(slip).toHaveValue("2.5");
  await least.selectText();
  await page.keyboard.press("Backspace");
  await expect(least).toHaveValue("");
  await least.blur();
  await expect(least).toHaveValue(leastDefault);
  await form.getByLabel("成交价").selectOption("close");
  await expect(form).toContainText("下一交易日按收盘价成交");
  const started = page.waitForRequest("**/api/jobs_start");
  await form.getByRole("button", { name: "开始回测" }).click();
  const execution = (await started).postDataJSON().request.execution;
  expect(execution).toMatchObject({ commission_rate: 0.0005, slippage_bps: 2.5, min_commission: Number(leastDefault), price: "close" });
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 90_000 });
  const run = new URL(page.url()).hash.match(/run=([0-9a-f]+)/)![1];
  const done = await (await page.request.post("api/runs_show", { data: { id: run } })).json();
  expect(done.execution).toMatchObject({ commission_rate: 0.0005, slippage_bps: 2.5, min_commission: Number(leastDefault), price: "close" });
  // 保留: the run cannot be deleted while kept; taken back, it can.
  const row = page.getByRole("region", { name: "运行记录" }).locator("tbody tr").filter({ has: page.locator(".current-tag") });
  const keep = row.getByRole("button", { name: /^(保留|已保留)$/ });
  await expect(keep).toHaveText("保留");
  await expect(row.getByRole("button", { name: "删除" })).toBeEnabled();
  await keep.click();
  await expect(keep).toHaveText("已保留");
  await expect(keep).toHaveAttribute("aria-pressed", "true");
  await expect(row.getByRole("button", { name: "删除" })).toBeDisabled();
  const kept = await (await page.request.post("api/runs_show", { data: { id: run } })).json();
  expect(kept.pinned).toBe(true);
  await keep.click();
  await expect(keep).toHaveText("保留");
  await expect(row.getByRole("button", { name: "删除" })).toBeEnabled();
});

/** A backtest of the preset through the API (no page), waited for: its run id. */
async function apiRun(request: APIRequestContext, extra: Record<string, unknown> = {}): Promise<string> {
  const job = (await (await request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id: preset }, save: true, ...extra } } })).json()) as { id: number };
  await expect.poll(async () => ((await (await request.post("api/jobs_show", { data: { id: job.id } })).json()) as { state: string }).state, { timeout: 90_000 }).toBe("succeeded");
  return ((await (await request.post("api/jobs_result", { data: { id: job.id } })).json()) as { run_id: string }).run_id;
}
type RunDays = { daily: { date: string }[]; warnings: unknown[]; anomalies?: { cells?: number } | null };
const runDays = async (request: APIRequestContext, id: string) => (await (await request.post("api/runs_show", { data: { id } })).json()) as RunDays;

test("backtest result: 年度月度 has a row per year of the run, 持仓 draws the holdings, 退市与异常 is marked when the run warns; each range button zooms the curve to its span", async ({ page, request }) => {
  const id = await apiRun(request);
  const run = await runDays(request, id);
  const days = run.daily.map((d) => d.date);
  await page.goto(`#/backtest?run=${id}`);
  const more = page.getByRole("region", { name: "更多结果" });
  // A tab with something to see says so in its name (the dot is read out).
  const tab = (name: string) => more.getByRole("tab", { name: new RegExp(`^${name}( 有提示)?$`) });
  await expect(tab("年度月度")).toHaveAttribute("aria-selected", "true");
  const years = [...new Set(days.map((d) => d.slice(0, 4)))];
  await expect(more.locator("table").first().locator("tbody tr td:first-child")).toHaveText(years);
  await tab("持仓").click();
  await expect(tab("持仓")).toHaveAttribute("aria-selected", "true");
  await expect(more.getByRole("img", { name: "持仓数与仓位" }).locator("canvas")).toBeVisible();
  const warned = run.warnings.length > 0 || (run.anomalies?.cells ?? 0) > 0;
  await expect(tab("退市与异常").getByLabel("有提示")).toHaveCount(warned ? 1 : 0);
  await tab("退市与异常").click();
  const notes = more.getByRole("region", { name: "提示" });
  await expect(notes).toBeVisible();
  if (!run.warnings.length) await expect(notes).toContainText("没有提示。");
  // A range is pressed when the curve shows exactly its last days: a click that did not zoom leaves it off.
  const ranges = page.getByRole("group", { name: "区间" });
  const spans: [string, number][] = [["3 个月", 60], ["半年", 121], ["1 年", 242], ["3 年", 726], ["全部", 0]];
  const span = (k: number) => (k ? Math.min(days.length, k) : days.length);
  for (const [label, k] of spans) {
    await ranges.getByRole("button", { name: label, exact: true }).click();
    for (const [other, j] of spans) await expect(ranges.getByRole("button", { name: other, exact: true })).toHaveAttribute("aria-pressed", String(span(j) === span(k)));
  }
});

test("backtest day card: its date moves it to that day; a decision's row opens the judgment chain, named without the command", async ({ page, request }) => {
  const id = await apiRun(request);
  const days = (await runDays(request, id)).daily.map((d) => d.date);
  // A decision day past the middle of the run (the preset rebalances weekly).
  let open = "";
  for (const d of days.slice(Math.floor(days.length / 2))) {
    const day = (await (await request.post("api/runs_day", { data: { id, date: d } })).json()) as { decisions: unknown[] };
    if (day.decisions.length) {
      open = d;
      break;
    }
  }
  expect(open).not.toBe("");
  await page.goto(`#/backtest?run=${id}&day=${open}`);
  const card = page.getByTestId("day");
  const head = card.getByRole("heading", { level: 2 });
  await expect(head).toHaveText(`某一天 · ${open}`);
  const input = card.getByLabel("某一天");
  await expect(input).toHaveValue(open);
  await expect(input).toHaveAttribute("min", days[0]!);
  await expect(input).toHaveAttribute("max", days.at(-1)!);
  const row = card.locator("tr.clickable").first();
  const code = ((await row.locator("td").first().innerText()).trim().split(/\s+/).at(-1))!;
  await row.click();
  await expect(row).toHaveAttribute("aria-selected", "true");
  const chain = card.locator(".card.inset").filter({ hasText: "判断链" });
  await expect(chain.getByRole("heading")).toHaveText(`判断链 · ${code}`);
  await expect(chain).toContainText("综合分");
  expect(await card.innerText()).not.toMatch(/explain|--[a-z]/);
  const later = days[days.indexOf(open) + 3]!;
  await input.fill(later);
  await expect(page).toHaveURL(new RegExp(`day=${later}`));
  await expect(head).toHaveText(`某一天 · ${later}`);
  // A day that decided nothing has no chain: none is asked for (the backend refuses it), and the stock's is back with
  // its day.
  expect(((await (await request.post("api/runs_day", { data: { id, date: later } })).json()) as { decisions: unknown[] }).decisions).toEqual([]);
  await expect(card.getByRole("heading", { name: "当天的成交" })).toBeVisible();
  await page.waitForLoadState("networkidle");
  await expect(chain).toHaveCount(0);
  await expect(card.getByRole("alert")).toHaveCount(0);
  await input.fill(open);
  await expect(chain.getByRole("heading")).toHaveText(`判断链 · ${code}`);
});

test("backtest day card: a date that is not one of the run's days is said so without asking the backend, with the trading days before and after it; past either end, the one there is", async ({ page, request }) => {
  const runs = await (await request.post("api/runs_list", { data: { limit: 1 } })).json();
  const id = (runs.rows[0]?.id as string | undefined) ?? (await apiRun(request));
  const days = (await runDays(request, id)).daily.map((d) => d.date);
  const traded = new Set(days);
  const open = days[Math.floor(days.length / 2)]!;
  // The first calendar day after it that the run has no row for (a weekend or a holiday), and its neighbours.
  let off = open;
  do off = new Date(Date.parse(`${off}T00:00:00Z`) + 86_400_000).toISOString().slice(0, 10);
  while (traded.has(off));
  const before = days.filter((d) => d < off).at(-1)!;
  const after = days.find((d) => d > off)!;
  await page.goto(`#/backtest?run=${id}&day=${open}`);
  const card = page.getByTestId("day");
  await expect(card.locator("tbody tr").first()).toBeVisible();
  const asked: string[] = [];
  page.on("request", (r) => /\/api\/(runs_day|explain)$/.test(r.url()) && asked.push(r.url()));
  const input = card.getByLabel("某一天");
  const note = card.getByRole("note", { name: "这天不是这次回测的交易日" });
  await input.fill(off);
  await expect(card.getByRole("heading", { level: 2 })).toHaveText(`某一天 · ${off}`);
  await expect(note).toBeVisible();
  await expect(note.getByRole("button")).toHaveText([`前一个交易日 ${before}`, `后一个交易日 ${after}`]);
  await expect(card.locator("table")).toHaveCount(0);
  expect(asked).toEqual([]);
  await note.getByRole("button", { name: `后一个交易日 ${after}` }).click();
  await expect(page).toHaveURL(new RegExp(`day=${after}`));
  await expect(note).toHaveCount(0);
  await expect(card.locator("tbody tr").first()).toBeVisible();
  // Past either end of the run: the one neighbour there is.
  asked.length = 0;
  await input.fill("2000-01-03");
  await expect(note.getByRole("button")).toHaveText([`后一个交易日 ${days[0]}`]);
  await input.fill("2099-12-31");
  await expect(note.getByRole("button")).toHaveText([`前一个交易日 ${days.at(-1)}`]);
  expect(asked).toEqual([]);
  await note.getByRole("button").click();
  await expect(page).toHaveURL(new RegExp(`day=${days.at(-1)}`));
});

test("compare: two ticked runs are lettered in the order ticked, the chart names them, the differences use the letters (with each range when they differ); a third is overlaid without differences; unticked to one, no comparison; the run list holds back all but the latest 5 until asked; a row opens its run", async ({ page, request }) => {
  // Enough runs for the list to hold some back, then the two compared (the latest two).
  let total = ((await (await request.post("api/runs_list", { data: { limit: 100 } })).json()) as { rows: unknown[] }).rows.length;
  for (; total < 5; total++) await apiRun(request, { start: "2024-01-02", end: "2024-06-28", cash: 1_000_000 + total });
  const a = await apiRun(request, { start: "2024-01-03", end: "2024-11-29" });
  const b = await apiRun(request, { start: "2024-02-01", end: "2024-11-29", cash: 2_000_000 });
  total += 2;
  await page.goto(`#/backtest?run=${b}`);
  const list = page.getByRole("region", { name: "运行记录" });
  const rows = list.locator("tbody tr");
  await expect(rows).toHaveCount(5);
  await list.getByRole("button", { name: `全部 ${total} 条` }).click();
  await expect(rows).toHaveCount(total);
  await list.getByRole("button", { name: "只看最近 5 条" }).click();
  await expect(rows).toHaveCount(5);
  const rowA = rows.filter({ hasText: "2024-01-03 至 2024-11-29" }).first();
  const rowB = rows.filter({ hasText: "2024-02-01 至 2024-11-29" }).first();
  const tick = (row: Locator) => row.getByRole("checkbox", { name: "勾选比较" });
  await tick(rowA).click();
  await expect(page).toHaveURL(new RegExp(`cmp=${a}$`));
  await expect(tick(rowA)).toBeChecked();
  const cmp = page.getByRole("region", { name: "比较" });
  await expect(cmp).toHaveCount(0);
  await tick(rowB).click();
  await expect(tick(rowB)).toBeChecked();
  await expect(cmp.getByRole("heading", { name: "比较 2 次回测" })).toBeVisible();
  // Each ticked run says its letter, also when the names and times are alike.
  await expect(rowA.locator("td").first()).toHaveText("A");
  await expect(rowB.locator("td").first()).toHaveText("B");
  // Each run as its row names it (the first saved strategy with its content) and when it ran.
  const named = async (row: Locator) =>
    `${await row.locator("td").nth(1).evaluate((td) => td.firstChild?.textContent ?? "")} · ${(await row.locator("td").nth(7).innerText()).trim()}`;
  await expect(cmp.getByRole("img", { name: /^叠加净值：/ })).toHaveAttribute("aria-label", `叠加净值：A · ${await named(rowA)}；B · ${await named(rowB)}`);
  await expect(cmp.locator("table").first().locator("thead th")).toHaveText(["指标", "A", "B"]);
  // The same strategy and settings but the range (and the cash): those alone, by the form's names.
  await expect(cmp.getByRole("region", { name: "设置不同" }).locator("tbody tr")).toHaveText(["区间2024-01-03 至 2024-11-292024-02-01 至 2024-11-29", "初始资金1,000,000 元2,000,000 元"]);
  await expect(cmp.getByRole("region", { name: "策略不同" })).toHaveCount(0);
  await expect(cmp.getByRole("region", { name: "卖出规则不同" })).toHaveCount(0);
  let k = 0;
  while (await tick(rows.nth(k)).isChecked()) k++;
  const third = rows.nth(k);
  await tick(third).click();
  await expect(cmp.getByRole("heading", { name: "比较 3 次回测" })).toBeVisible();
  await expect(cmp.getByRole("img", { name: /^叠加净值：/ })).toHaveAttribute("aria-label", /；C · /);
  await expect(third.locator("td").first()).toHaveText("C");
  await expect(cmp.locator("table")).toHaveCount(0);
  await tick(third).click();
  await tick(rowB).click();
  await expect(page).toHaveURL(new RegExp(`cmp=${a}$`));
  await expect(cmp).toHaveCount(0);
  await expect(rowB.locator("td").first()).toHaveText("");
  // A row opens its run; the tick stays.
  await rowA.locator("td").nth(2).click();
  await expect(page).toHaveURL(new RegExp(`run=${a}`));
  await expect(rowA).toHaveAttribute("aria-selected", "true");
  await expect(tick(rowA)).toBeChecked();
});

/** A saved copy of the preset's strategy with these changes (a name of its own): its id. */
async function savedVariant(request: APIRequestContext, name: string, changes: Record<string, unknown>): Promise<string> {
  const saved = await (await request.post("api/strategy_save", { data: { strategy: { ...spec, ...changes }, name } })).json();
  return saved.id as string;
}

test("compare, what else differs: only the settings (the sell rules and the sentences not shown), only the sell rules (by their names, the alike sentences left out), or nothing (no such section)", async ({ page, request }) => {
  const range = { start: "2024-03-01", end: "2024-09-30" };
  const plain = await apiRun(request, range);
  const dearer = await apiRun(request, { ...range, execution: { commission_rate: 0.001 } });
  const twin = await apiRun(request, range);
  const sells = await savedVariant(request, `卖出-${STAMP}`, { sell: { mode: "rules", stop_loss: 0.1, max_hold_days: 40 } });
  const ruled = await apiRun(request, { ...range, saved: { id: sells } });
  const cmp = page.getByRole("region", { name: "比较" });
  const section = (name: string) => cmp.getByRole("region", { name });
  const rows = (name: string) => section(name).locator("tbody tr");
  // Only a setting: the commission rate.
  await page.goto(`#/backtest?run=${plain}&cmp=${plain},${dearer}`);
  await expect(rows("设置不同")).toHaveText(["佣金率0.00030.001"]);
  await expect(cmp.getByText("两次的设置和策略都一样")).toHaveCount(0);
  await expect(section("卖出规则不同")).toHaveCount(0);
  await expect(section("策略不同")).toHaveCount(0);
  // Only the sell rules: strategy_summary says the same of both, so the sentences are left out.
  await page.goto(`#/backtest?run=${plain}&cmp=${plain},${ruled}`);
  await expect(rows("卖出规则不同")).toHaveText(["卖出方式调仓时不再入选就卖入选只决定买入", "止损不设10%", "持满卖出不设40 个交易日"]);
  await expect(section("设置不同")).toHaveCount(0);
  await expect(section("策略不同")).toHaveCount(0);
  // Nothing: no section; the inputs say they are alike, and so do the numbers (in the metrics' place).
  await page.goto(`#/backtest?run=${plain}&cmp=${plain},${twin}`);
  await expect(cmp.getByText("两次的设置和策略都一样")).toBeVisible();
  await expect(cmp.getByText("两次的指标都一样")).toBeVisible();
  for (const name of ["设置不同", "策略不同", "卖出规则不同"]) await expect(section(name)).toHaveCount(0);
});

test("a run made from content several saved strategies share is named by all of them, the rest counted past two; none is guessed", async ({ page, request }) => {
  // Content no other test saves: a filter named after this run.
  const shared = { filters: [{ ...spec.filters[0], name: `同内容-${STAMP}` }] };
  const names = ["同甲", "同乙", "同丙"].map((n) => `${n}-${STAMP}`);
  const ids: string[] = [];
  for (const n of names.slice(0, 2)) ids.push(await savedVariant(request, n, shared));
  const run = await apiRun(request, { start: "2024-03-01", end: "2024-06-28", saved: { id: ids[0] } });
  await page.goto(`#/backtest?run=${run}`);
  const head = page.getByRole("region", { name: "回测结果" }).getByRole("heading", { level: 2 }).first();
  const pair = new RegExp(`^(${names[0]}、${names[1]}|${names[1]}、${names[0]})（内容相同）$`);
  await expect(head).toHaveText(pair);
  const cell = page.getByRole("region", { name: "运行记录" }).locator("tbody tr").filter({ has: page.locator(".current-tag") }).locator("td").nth(1);
  expect(await cell.evaluate((td) => td.firstChild?.textContent ?? "")).toMatch(pair);
  ids.push(await savedVariant(request, names[2]!, shared));
  await page.reload();
  await expect(head).toHaveText(/^同.-\d+、同.-\d+ 等 3 个（内容相同）$/);
});
