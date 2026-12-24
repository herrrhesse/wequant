// A read that fails, or gives only a part, is said, and never shown as "there is none": the cases with more to them than
// reads.spec.ts checks of every read (最近回测, the decision day, the stock pools, the stock searches, the setup). With no
// strategy, the pages do not read what they would not show.
import type { Locator, Page, Route } from "@playwright/test";
import { asPython } from "./backend";
import { expect, rust, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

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
  const none = list.getByText(/还没有?回测过/);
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
  await expect(row).toContainText("这个策略还没有回测过");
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

test("选股: while the strategies are read, and when that fails, the selector does not show the draft for the strategy picked from", doesNotNeed("screen"), async ({ page }) => {
  const own = await save(page, "e2e-picks-list-unread");
  await page.addInitScript((s) => localStorage.setItem("wequant.strategy.draft", JSON.stringify({ id: null, name: "草稿", spec: s })), spec);
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route("**/api/strategy_list", async (route) => {
    await gate;
    await fail(route);
  });
  const chosen = page.getByRole("region", { name: "选股设置" }).getByLabel("策略", { exact: true }).locator("option:checked");
  await page.goto(`#/picks?id=${own.id}`);
  await expect(chosen).toHaveText("正在读取…");
  release();
  await expect(chosen).toHaveText(own.name);
  // With none asked for, none is chosen: the draft is not either.
  await page.goto("#/picks");
  await expect(chosen).toHaveText("（策略没有读出来）");
  await page.unroute("**/api/strategy_list");
  await page.reload();
  // Once they are read, one of them. By its id: a saved strategy's name can hold any words, 草稿 too.
  const { rows } = (await (await page.request.post("api/strategy_list", { data: {} })).json()) as { rows: { id: string }[] };
  await expect.poll(async () => rows.map((r) => r.id).includes(await chosen.evaluate((x: HTMLOptionElement) => x.value))).toBe(true);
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

test("stock pools that fail to read are not 还没有股票池, and a pool that does cannot be edited as an empty one", doesNotNeed("screen"), async ({ page }) => {
  const pool = await (await page.request.post("api/pools_save", { data: { name: `e2e-pool-unread-${STAMP}`, codes: ["600030.SH", "600036.SH"] } })).json();
  const own = await save(page, "e2e-pools-unread", { pool: { stocks: { codes: ["600030.SH", "600036.SH"], pool_id: pool.id, pool_name: pool.name } } });
  const picker: Locator = page.locator(".pool-picker");
  const choice = picker.getByLabel("股票池", { exact: true });
  await page.route("**/api/pools_list", fail);
  await page.goto(`#/strategy?id=${own.id}`);
  await expect(choice.locator("option:checked")).toHaveText("股票池没有读出来");
  await expect(picker.getByRole("alert")).toBeVisible();
  await page.unroute("**/api/pools_list");
  await page.reload();
  await expect(choice.locator("option").first()).toHaveText("选一个股票池");
  await expect(choice.locator("option:checked")).toHaveText(`${pool.name}（2 只）`);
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

/** A run of the strategy, by the backend. */
async function backtest(page: Page, id: string): Promise<string> {
  const job = (await (await page.request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id }, save: true } } })).json()) as { id: number };
  await expect.poll(async () => ((await (await page.request.post("api/jobs_show", { data: { id: job.id } })).json()) as { state: string }).state, { timeout: 90_000 }).toBe("succeeded");
  return ((await (await page.request.post("api/jobs_result", { data: { id: job.id } })).json()) as { run_id: string }).run_id;
}

test("runs older than those read: a strategy without one among them is not said never to have been run, on 我的策略 and 回测 alike; a run asked for is still its strategy's", async ({ page }) => {
  const own = await save(page, "e2e-runs-older", { top_n: 12, backups: 4 });
  const run = await backtest(page, own.id);
  // The answer without that run, as if the newest left no room for it; at least 6 rows, for the list to hold some back.
  let read = 0;
  const asked: unknown[] = [];
  await page.route("**/api/runs_list", async (route) => {
    asked.push(route.request().postDataJSON());
    const body = (await (await route.fetch()).json()) as { rows: { id: string }[] };
    const newer = body.rows.filter((r) => r.id !== run);
    const rows = newer.length ? Array.from({ length: Math.max(6, newer.length) }, (_, i) => newer[i] ?? { ...newer[0]!, id: `copy-${i}` }) : [];
    read = rows.length;
    await route.fulfill({ json: { ...body, total: rows.length + 1, rows } });
  });
  await backtest(page, (await save(page, "e2e-runs-newer", { top_n: 14, backups: 4 })).id);
  const said = () => `最近 ${read} 次回测里没有这个策略`;
  await page.goto("#/strategy?view=list");
  const row = page.locator(".strategy-item", { hasText: own.name });
  await expect(row).toContainText("次回测里没有这个策略");
  await expect(row).toContainText(said());
  await page.goto(`#/backtest?use=${own.id}`);
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result).toContainText(`${said()}，设好日期和资金后点开始回测。`);
  await expect(page.locator("main")).not.toContainText(/还没有?回测过/);
  await expect(page.getByRole("region", { name: "运行记录" }).getByRole("button", { name: `最近 ${read} 条（共 ${read + 1} 条）` })).toBeVisible();
  expect(asked.every((r) => (r as { limit: number }).limit === 500)).toBe(true);
  // Its result, opened by a link: the form chooses the strategy that made it, not the newest run's.
  await page.goto(`#/backtest?run=${run}`);
  await expect(result.getByRole("heading", { level: 2 }).first()).toHaveText(own.name);
  await expect(page.getByLabel("策略", { exact: true })).toHaveValue(own.id);
});

test("退市与异常: when the full list of anomalies fails to read, the first few shown are said to be only those", async ({ page }) => {
  const own = await save(page, "e2e-anomalies-unread", { top_n: 15, backups: 4 });
  const run = await backtest(page, own.id);
  // The run with some anomalies of its own, whatever the demo data has.
  const use = { date: "2024-01-02", code: "600030.SH", channel: "signal", seq: 0, anomaly_date: "2024-01-02", kind: "price_gap", level: "notice", anomaly_class: "gap", root: null, decision: null, order_status: null };
  const anomalies = { codes: 1, cells: 9, levels: { error: 0, suspicious: 0, notice: 9 }, kinds: {}, decisions: 0, fills: 0, max_share: 0, max_share_day: null, unavoidable: 0, sample: [use, { ...use, seq: 1 }] };
  await page.route("**/api/runs_show", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...((await res.json()) as object), anomalies } });
  });
  const part = page.getByText("完整的清单没有读出来，上面是按日期最早的 2 条，可能还有更多。");
  const open = async () => {
    await page.goto(`#/backtest?run=${run}`);
    await page.reload();
    await page.getByRole("tab", { name: "退市与异常" }).click();
  };
  await page.route("**/api/runs_anomalies", fail);
  await open();
  await expect(part).toBeVisible();
  await expect(page.getByRole("region", { name: "更多结果" }).getByRole("alert")).toBeVisible();
  // Read: how many there are, and nothing of a part.
  await page.unroute("**/api/runs_anomalies");
  await page.route("**/api/runs_anomalies", (r) => r.fulfill({ json: { total: 9, offset: 0, limit: 500, rows: Array.from({ length: 9 }, (_, seq) => ({ ...use, seq })) } }));
  await open();
  await expect(page.getByText("显示 9 条，共 9 条")).toBeVisible();
  await expect(part).toHaveCount(0);
});

test("策略: strategies that fail to read are not none: no blank new strategy opens; a check that fails is no unsaved change", doesNotNeed("expr_indicators"), async ({ page }) => {
  await page.route("**/api/strategy_list", fail);
  await page.goto("#/strategy");
  await expect(page.getByText("已保存的策略没有读出来，所以没有打开任何一个。")).toBeVisible();
  await expect(page.locator("main").getByRole("alert")).toBeVisible();
  await expect(page.getByLabel("策略名称")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "新建策略" })).toHaveCount(0);
  await page.getByRole("link", { name: "新建", exact: true }).click();
  await expect(page.getByRole("region", { name: "新建策略" })).toBeVisible();
  await page.unroute("**/api/strategy_list");
  // One opened as saved, whose check the backend fails at: neither changed nor to be put right on the left.
  const own = await save(page, "e2e-check-unread");
  await page.route("**/api/strategy_validate", fail);
  await page.goto(`#/strategy?id=${own.id}`);
  const funnel = page.getByRole("region", { name: "漏斗" });
  await expect(funnel.getByRole("alert")).toBeVisible();
  await expect(funnel).toContainText("预览没有算出来");
  await expect(funnel).not.toContainText("需要修改");
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
  // Left and come back to, with the draft the page keeps: still the strategy as saved.
  await page.reload();
  await expect(funnel.getByRole("alert")).toBeVisible();
  await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
  await page.getByLabel("策略名称").fill(`${own.name}-改`);
  await expect(page.locator(".strat-bar .state")).toHaveText("草稿：有未保存的修改");
});

test("a stock search that fails says 搜索失败, never that no stock matches: in the top bar, the formula's trial and a stock pool", async ({ page }) => {
  const own = await save(page, "e2e-search-unread", { pool: { stocks: { codes: ["600030.SH", "600036.SH"] } } });
  await page.route("**/api/data_securities", fail);
  await page.goto(`#/strategy?id=${own.id}`);
  const failed = async (box: Locator) => {
    await box.fill("6000");
    const pop = box.locator("xpath=..").locator(".search-pop");
    await expect(pop.getByRole("alert")).toHaveText("搜索失败");
    await expect(pop).toHaveText("搜索失败");
  };
  await failed(page.getByRole("searchbox", { name: "搜索股票" }));
  await page.locator(".pool-picker").getByRole("button", { name: "新建" }).click();
  const pool = page.getByRole("dialog", { name: "编辑股票池" });
  await failed(pool.getByRole("searchbox", { name: "添加股票" }));
  await pool.getByRole("button", { name: "关闭" }).click();
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  await page.getByRole("button", { name: "展开编辑、帮助和试算" }).click();
  await failed(page.getByRole("dialog").getByRole("searchbox", { name: "试算的股票" }));
});

test("the status bar says one failure at a time, the data status' first, and the labels and the setup's progress in one small line each", async ({ page }) => {
  // The App has no data problems to decide on, and does not ask for them: here told to be the Python version.
  await asPython(page);
  const reads = ["data_status", "data_resolve_list", "labels", "setup_status"];
  for (const op of reads) await page.route(`**/api/${op}`, fail);
  const bar = page.getByRole("region", { name: "数据状态" });
  const labels = "名称和提示的中文说明没有读出来。页面上有些地方会空着，刷新页面再试。";
  const setup = "首次设置的进度没有读出来。已有的数据照常可用。";
  // What is left to say once the ones before it read.
  const says = async (big: boolean, text: string | null) => {
    await page.goto("about:blank");
    await page.goto("#/strategy?view=list");
    await expect(bar.getByRole("alert")).toHaveCount(1);
    await expect(bar.locator(".problem")).toHaveCount(big ? 1 : 0);
    if (text) await expect(bar.getByRole("alert")).toHaveText(text);
    // The folder has data: the page asked for, not the setup.
    await expect(page.getByRole("region", { name: "我的策略" })).toBeVisible();
  };
  await says(true, null);
  await expect(bar).not.toContainText("本地最新交易日");
  await page.unroute("**/api/data_status");
  await says(true, null);
  await expect(bar).toContainText("本地最新交易日");
  await page.unroute("**/api/data_resolve_list");
  await says(false, labels);
  await page.unroute("**/api/labels");
  await says(false, setup);
});

test.describe("the first-run setup", () => {
  test.skip(!process.env.WQ_EMPTY_URL, "needs npm run e2e's empty serve (release shape)");
  test.use({ baseURL: process.env.WQ_EMPTY_URL });

  test.describe("its progress fails to read", () => {
    // The data status of a folder without data.
    test.use({ allowConsole: [/status of (404|500)/] });

    test("without data every page still opens the setup, which says why it cannot go on and tries again on 重试", doesNotNeed("data_build_estimate"), async ({ page }) => {
      await page.request.post("api/setup_save", { data: { clear: true } });
      await page.route("**/api/setup_status", fail);
      const asked = new Set<string>();
      page.on("request", (r) => asked.add(new URL(r.url()).pathname));
      const setup = page.getByRole("region", { name: "首次启动" });
      const failed = setup.getByRole("heading", { name: "首次设置没有打开" });
      for (const at of ["#/", "#/data", "#/strategy", "#/picks", "#/backtest", "#/stock/600000.SH", "#/setup"]) {
        await page.goto("about:blank");
        await page.goto(at);
        await expect(failed, at).toBeVisible();
        await expect(page).toHaveURL(/#\/setup$/);
        await expect(setup.getByRole("alert")).toHaveCount(1);
      }
      // No page asked the empty folder for its data. Its settings are no data, and are the defaults where there are none.
      expect([...asked].filter((x) => x.startsWith("/api/")).sort()).toEqual(["/api/data_status", "/api/labels", "/api/settings_show", "/api/setup_status"].concat(asked.has("/api/token") ? ["/api/token"] : []).sort());
      const again = page.waitForRequest("**/api/setup_status");
      await setup.getByRole("button", { name: "重试" }).click();
      await again;
      await expect(failed).toBeVisible();
      await page.unroute("**/api/setup_status");
      await setup.getByRole("button", { name: "重试" }).click();
      await expect(setup.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
      await expect(failed).toHaveCount(0);
      await expect(page.getByRole("alert")).toHaveCount(0);
    });
  });

  test("labels that fail to read are said on the setup too, once", doesNotNeed("data_build_estimate"), async ({ page }) => {
    await page.request.post("api/setup_save", { data: { clear: true } });
    await page.route("**/api/labels", fail);
    await page.goto("#/setup");
    await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
    await expect(page.getByText("名称和提示的中文说明没有读出来。")).toHaveCount(1);
  });

  test("an estimate that fails is one small line, once, and holds nothing back; templates that fail to read are said", async ({ page }) => {
    await page.request.post("api/setup_save", { data: { clear: true } });
    await page.route("**/api/data_build_estimate", fail);
    await page.goto("#/setup");
    const line = page.getByText("股票数和预计耗时没有读出来。", { exact: true });
    await expect(line).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(1);
    await expect(page.locator(".problem")).toHaveCount(0);
    await expect(page.getByRole("status", { name: "预计耗时" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "下一步" })).toBeEnabled();
    // Only the total of what is chosen: said too.
    await page.unroute("**/api/data_build_estimate");
    await page.route("**/api/data_build_estimate", (route) => ((route.request().postDataJSON() as { scope: { indexes: string[] } }).scope.indexes.length > 1 ? fail(route) : route.fallback()));
    await page.reload();
    await expect(page.getByLabel("沪深300的股票数和耗时")).toContainText("预计");
    await expect(line).toBeVisible();
    await page.request.post("api/setup_save", { data: { step: "ready", source: "baostock" } });
    await page.route("**/api/strategy_templates", fail);
    await page.reload();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    await expect(page.getByRole("alert")).toBeVisible();
    await page.request.post("api/setup_save", { data: { clear: true } });
  });
});

test.describe("首次启动", () => {
  test.skip(rust, "the backend has no fs_list: folder_check answers in its place (not-ported.spec.ts)");
  test.use({ allowConsole: [/status of (404|500)/] });

  test("a folder fs_list does not find is one to make, and one it fails to read is said: folder_check is not asked where there is fs_list", async ({ page }) => {
    const path = `/tmp/e2e-还没有的文件夹-${STAMP}`;
    const asked: string[] = [];
    page.on("request", (r) => asked.push(new URL(r.url()).pathname.split("/").at(-1)!));
    await page.route("**/api/setup_status", async (route) => {
      const res = await route.fetch();
      const real = (await res.json()) as { setup: object };
      await route.fulfill({ response: res, json: { ...real, home: path, setup: { ...real.setup, home: null, step: "source" } } });
    });
    await page.goto("#/setup");
    await expect(page.getByLabel("数据文件夹")).toHaveText(path);
    await expect(page.getByLabel("文件夹情况")).toContainText("这个文件夹还不存在");
    await page.route("**/api/fs_list", fail);
    await page.reload();
    await expect(page.getByRole("main").getByRole("alert")).toBeVisible();
    await expect(page.getByText("这个文件夹还不存在")).toHaveCount(0);
    await page.waitForLoadState("networkidle");
    expect(asked).toContain("fs_list");
    expect(asked).not.toContain("folder_check");
  });
});
