// A read that fails is said, and never shown as "there is none": 最近回测 on 我的策略, the decision day on 选股, the
// stock pools. With no strategy, the pages do not read what they would not show.
import type { Locator, Page, Route } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";

test.skip(!withApi, "needs the API");
// The failures below are on purpose; Chrome logs each.
test.use({ allowConsole: [/status of 500/] });

const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }], top_n: 9, backups: 3 };
const fail = (route: Route) => route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } });
const save = async (page: Page, name: string, change: object = {}): Promise<{ id: string; name: string }> =>
  (await page.request.post("api/strategy_save", { data: { strategy: { ...spec, ...change }, name: `${name}-${STAMP}` } })).json();

test("我的策略: backtests that fail to read are said, and no strategy is then (or while they are read) said to have none", async ({ page }) => {
  const own = await save(page, "e2e-runs-unread");
  const list = page.getByRole("region", { name: "我的策略" });
  const row = list.locator(".strategy-item", { hasText: own.name });
  const none = list.getByText("还没回测过");
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route("**/api/runs_list", async (route) => {
    await gate;
    await fail(route);
  });
  await page.goto("#/strategy?view=list");
  await expect(row).toContainText("最近回测：—");
  await expect(none).toHaveCount(0);
  await expect(list.getByRole("alert")).toHaveCount(0);
  release();
  await expect(list.getByRole("alert")).toBeVisible();
  await expect(list.getByText("回测记录没有读出来，不知道这些策略最近的回测。")).toBeVisible();
  await expect(row).toContainText("最近回测：—");
  await expect(none).toHaveCount(0);
  // Read: this one has none, and it is said.
  await page.unroute("**/api/runs_list");
  await page.reload();
  await expect(row).toContainText("这个策略还没回测过");
  await expect(list.getByText("回测记录没有读出来")).toHaveCount(0);
  await expect(list.getByRole("alert")).toHaveCount(0);
});

test("选股: a trading calendar that fails to read is said beside the decision day", async ({ page }) => {
  const own = await save(page, "e2e-calendar-unread");
  const card = page.getByRole("region", { name: "选股设置" });
  const said = card.getByText("交易日历没有读出来，不知道能选哪些日期；留空就按数据的最新一天选股。");
  await page.route("**/api/data_calendar", fail);
  await page.goto(`#/picks?id=${own.id}`);
  await expect(said).toBeVisible();
  await expect(card.getByRole("alert")).toBeVisible();
  // As it says: with no day set, the latest day's picks.
  await expect(card.getByLabel("决策日")).toHaveValue("");
  await expect(page.locator(".picks-main tbody tr").first()).toBeVisible();
  await page.unroute("**/api/data_calendar");
  await page.reload();
  await expect(card.getByLabel("决策日")).not.toHaveValue("");
  await expect(said).toHaveCount(0);
  await expect(card.getByRole("alert")).toHaveCount(0);
});

test("回测: while the strategies are read, and when that fails, the selector does not show the draft for the strategy 开始回测 sends", async ({ page }) => {
  // Content of its own: a run belongs to every strategy with its content.
  const own = await save(page, "e2e-list-unread", { top_n: 11, backups: 4 });
  const job = (await (await page.request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id: own.id }, save: true } } })).json()) as { id: number };
  await expect.poll(async () => ((await (await page.request.post("api/jobs_show", { data: { id: job.id } })).json()) as { state: string }).state, { timeout: 90_000 }).toBe("succeeded");
  const run = ((await (await page.request.post("api/jobs_result", { data: { id: job.id } })).json()) as { run_id: string }).run_id;
  await page.addInitScript((s) => localStorage.setItem("wequant.strategy.draft", JSON.stringify({ id: null, name: "草稿", spec: s })), spec);
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route("**/api/strategy_list", async (route) => {
    await gate;
    await fail(route);
  });
  await page.goto(`#/backtest?run=${run}`);
  const choice = page.getByLabel("策略", { exact: true });
  const shown = () => choice.evaluate((x: HTMLSelectElement) => [x.value, x.selectedOptions[0]?.textContent]);
  await expect(choice.locator("option", { hasText: "草稿" })).toBeAttached();
  await expect.poll(shown).toEqual([own.id, "正在读取…"]);
  release();
  await expect.poll(shown).toEqual([own.id, "（名字没有读出来）"]);
  await expect(page.getByRole("region", { name: "新建回测" }).getByRole("alert")).toBeVisible();
  const sent = page.waitForRequest("**/api/jobs_start");
  await page.route("**/api/jobs_start", () => undefined);
  await page.getByRole("button", { name: "开始回测" }).click();
  expect((await sent).postDataJSON()).toMatchObject({ request: { saved: { id: own.id } } });
});

test("with no strategy, 我的策略 does not read the backtests nor 选股 the calendar: neither would be shown", async ({ page }) => {
  await page.route("**/api/strategy_list", (r) => r.fulfill({ json: { rows: [] } }));
  const asked: string[] = [];
  page.on("request", (r) => asked.push(new URL(r.url()).pathname.split("/").at(-1)!));
  for (const [hash, empty] of [["#/strategy?view=list", "还没有保存过策略"], ["#/picks", "还没有策略"]] as const) {
    await page.goto(hash);
    await expect(page.getByText(empty)).toBeVisible();
    await page.waitForLoadState("networkidle");
  }
  expect(asked).toContain("strategy_list");
  expect(asked).not.toContain("runs_list");
  expect(asked).not.toContain("data_calendar");
});

test("stock pools that fail to read are not 还没有股票池, and a pool that does cannot be edited as an empty one", async ({ page }) => {
  const pool = await (await page.request.post("api/pools_save", { data: { name: `e2e-pool-unread-${STAMP}`, codes: ["600030.SH", "600036.SH"] } })).json();
  const own = await save(page, "e2e-pools-unread", { pool: { stocks: { codes: ["600030.SH", "600036.SH"], pool_id: pool.id, pool_name: pool.name } } });
  const picker: Locator = page.locator(".pool-picker");
  const choice = picker.getByLabel("股票池");
  await page.route("**/api/pools_list", fail);
  await page.goto(`#/strategy?id=${own.id}`);
  await expect(choice.locator("option").first()).toHaveText("股票池没有读出来");
  await expect(picker.getByRole("alert")).toBeVisible();
  await page.unroute("**/api/pools_list");
  await page.reload();
  await expect(choice.locator("option").first()).toHaveText("选一个股票池");
  await expect(picker.getByRole("alert")).toHaveCount(0);
  // The pool itself: not read, it is no empty list that 保存 would put in its place.
  await page.route("**/api/pools_show", fail);
  await picker.getByRole("button", { name: "编辑" }).click();
  const dialog = page.getByRole("dialog", { name: "编辑股票池" });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByText("名单还是空的")).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "保存" })).toHaveCount(0);
  await dialog.getByRole("button", { name: "关闭" }).click();
  // Chosen from the list, it fails where it was chosen.
  const other = await (await page.request.post("api/pools_save", { data: { name: `e2e-pool-other-${STAMP}`, codes: ["600036.SH"] } })).json();
  await page.reload();
  await choice.selectOption(other.id);
  await expect(picker.getByRole("alert")).toBeVisible();
  await page.unroute("**/api/pools_show");
  await choice.selectOption(other.id);
  await expect(picker).toContainText(`来自股票池“${other.name}”（1 只）`);
  await expect(picker.getByRole("alert")).toHaveCount(0);
});
