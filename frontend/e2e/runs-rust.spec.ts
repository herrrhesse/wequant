// Run records as the desktop app makes and reads them: backtests of the demo data in an App of these tests' own, some of
// the records damaged there. run-records.spec.ts poses what is not brought about here.
import { chmodSync, cpSync, existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { asPython } from "./backend";
import { expect, test as base } from "./fixtures";
import { openApp, ownFolder } from "./ownApp";
import { type Job, replay } from "./replayJobs";

const NAME = "演示：20 日动量前 10"; // demo-momentum's, saved in the demo data
/** Their first days: the records' order in the list is the other way round, newest first. */
const STARTS = ["2024-02-01", "2024-03-01"] as const;
const END = "2024-10-31";

interface App {
  url: string;
  data: string;
  /** Runs a backtest (of a saved strategy, or one given here) from this day: its record's id. */
  add: (strategy: string | object, start: string, end?: string) => Promise<string>;
}
/** An App with the two records. One for all the tests, which put back what they change. */
const test = base.extend<object, { app: App }>({
  app: [
    async ({}, use, info) => {
      const own = ownFolder(`runs-${info.workerIndex}`);
      const data = join(own, "data");
      cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
      const { url, close } = await openApp(own, { home: data, source: null });
      const ask = async <T>(op: string, body: object) => {
        const r = await fetch(`${url}api/${op}`, { method: "POST", headers: { "content-type": "application/json", "X-WeQuant-Token": process.env.WEQUANT_TOKEN ?? "" }, body: JSON.stringify(body) });
        if (!r.ok) throw new Error(`${op}: ${await r.text()}`);
        return (await r.json()) as T;
      };
      const add: App["add"] = async (strategy, start, end = END) => {
        const of = typeof strategy === "string" ? { saved: { id: strategy } } : { strategy };
        const { id } = await ask<{ id: number }>("jobs_start", { kind: "backtest", request: { ...of, start, end, save: true } });
        await expect.poll(async () => (await ask<{ state: string }>("jobs_show", { id })).state, { timeout: 60_000 }).toBe("succeeded");
        await new Promise((ok) => setTimeout(ok, 1100)); // records of the same second are listed by their ids, which come as they may
        return (await ask<{ run_id: string }>("jobs_result", { id })).run_id;
      };
      for (const start of STARTS) await add("demo-momentum", start);
      await use({ url, data, add });
      await close();
      rmSync(own, { recursive: true, force: true });
    },
    { scope: "worker", timeout: 120_000 },
  ],
});
// The refusals of a damaged record: Chrome logs their 422.
test.use({ allowConsole: [/status of 422/] });

test.beforeEach(({ app }) => cpSync(join(app.data, "runs"), join(app.data, "..", "kept"), { recursive: true }));
test.afterEach(({ app }) => {
  // The settings of the start: none, or what the demo App came with.
  for (const f of readdirSync(app.data)) if (/^settings.*\.json$/.test(f)) rmSync(join(app.data, f));
  const [runs, kept] = [join(app.data, "runs"), join(app.data, "..", "kept")];
  if (!existsSync(kept)) return;
  rmSync(runs, { recursive: true, force: true });
  cpSync(kept, runs, { recursive: true });
  rmSync(kept, { recursive: true, force: true });
});

const records = (page: Page) => page.getByRole("region", { name: "回测记录" });
const rows = (page: Page) => records(page).locator("tbody tr");
const listOf = async (page: Page, app: App) => (await (await page.request.post(`${app.url}api/runs_list`, { data: {} })).json()) as { rows: { id: string }[] };
const rowsById = (list: { rows: { id: string }[] }) => list.rows.map((r) => r.id);
const files = (data: string) => readdirSync(join(data, "runs")).filter((f) => f.endsWith(".wqrun"));

test("the records are listed, the newest first, open with their numbers, and one run again is the same byte for byte", async ({ page, app }) => {
  await page.goto(`${app.url}#/backtest`);
  await expect(rows(page)).toHaveCount(2);
  for (const [i, start] of [...STARTS].reverse().entries()) {
    const cells = rows(page).nth(i).locator("td");
    await expect(cells.nth(1)).toContainText(NAME);
    await expect(cells.nth(2)).toHaveText(`${start} 至 ${END} · 100 万`);
    await expect(cells.nth(3)).toHaveText(/^[+-]\d+\.\d%$/);
    await expect(cells.nth(6)).toHaveText("20251231.1");
  }
  await expect(records(page)).not.toContainText("读不出来");
  await rows(page).nth(1).click();
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result.getByRole("heading").first()).toHaveText(NAME);
  await expect(result).toContainText("2024-02-01 至 2024-10-31 · 基准 沪深300 · 数据版本 20251231.1 · ");
  await expect(result.locator(".stat").filter({ hasText: "年化收益" }).first().locator(".stat-v")).toHaveText(/^-?\d+\.\d+%$/);
  const main = result.locator(".kpis").first().locator(".stat");
  await expect(main.locator(".stat-l")).toHaveText(["总收益", "年化收益", "超额收益", "最大回撤", "夏普比率", "年化换手率"]);
  await expect(main.nth(2).locator(".stat-v")).toHaveText(/^-?\d+\.\d+%$/);
  // The others are folded, until the user opens them for good.
  const more = result.locator("details").filter({ hasText: "其他指标" });
  await expect(more.locator(".stat").first()).toBeHidden();
  await more.getByText("其他指标").click();
  await expect(more.locator(".stat").filter({ hasText: "信息比率" })).toBeVisible();
  await page.reload();
  await expect(more.locator(".stat").filter({ hasText: "信息比率" })).toBeVisible();
  await page.getByRole("tab", { name: "持仓" }).click();
  const [held] = await Promise.all([page.waitForEvent("download"), page.getByRole("tabpanel").getByRole("button", { name: "导出表格" }).click()]);
  expect(readFileSync(await held.path(), "utf8")).toMatch(/^\uFEFF日期,代码,名称,股数,市值（元）,权重（%）\r\n2024-02-\d\d,\d{6}\.S[HZ],演示\d+,\d+,[\d.]+,[\d.]+\r\n/);
  await page.getByRole("tab", { name: "运行信息" }).click();
  const card = page.getByRole("region", { name: "重跑核对" });
  await card.getByRole("button", { name: "重跑核对" }).click();
  await expect(card).toContainText("和原来的结果完全一样", { timeout: 60_000 });
  await page.getByRole("button", { name: "开发者模式" }).click();
  const info = page.getByRole("region", { name: "运行信息", exact: true });
  await expect(info.locator("tr").filter({ hasText: "stamp-2023" })).toBeVisible();
  await page.getByRole("button", { name: "查看报告" }).click();
  await expect(page.locator("pre.report")).toContainText("# Backtest ");
});

test("改名: over the result and in the list; the strategy then stands beside the name, and in its place again when the name is taken off", async ({ page, app }) => {
  const run = await app.add({ factors: [{ name: "三日涨幅", expr: { text: "C / REF(C, 3)" } }], top_n: 5 }, "2024-09-02");
  await page.goto(`${app.url}#/backtest?run=${run}`);
  const result = page.getByRole("region", { name: "回测结果" });
  const title = result.getByRole("heading", { level: 2 }).first();
  const row = rows(page).first().locator("td").nth(1);
  await expect(title).toHaveText("未保存的策略");
  await result.getByRole("button", { name: "改名" }).click();
  const box = result.getByLabel("回测的名字");
  await expect(box).toBeFocused();
  await expect(box).toHaveAttribute("placeholder", "未保存的策略");
  await box.fill("  三日涨幅，每周五只 ");
  await box.press("Enter");
  await expect(title).toHaveText("三日涨幅，每周五只");
  await expect(result.getByText("未保存的策略", { exact: true })).toBeVisible();
  await expect(row).toHaveText("三日涨幅，每周五只当前显示未保存的策略");
  // In the list: left as it was, then emptied.
  const inList = rows(page).first();
  await inList.getByRole("button", { name: "改名" }).click();
  await inList.getByLabel("回测的名字").fill("别的");
  await inList.getByLabel("回测的名字").press("Escape");
  await expect(row).toContainText("三日涨幅，每周五只");
  await inList.getByRole("button", { name: "改名" }).click();
  await inList.getByLabel("回测的名字").fill(" ");
  await inList.getByRole("button", { name: "改好" }).click();
  await expect(row).toHaveText("未保存的策略当前显示");
  await expect(title).toHaveText("未保存的策略");
});

test("a check that runs has its progress and can be cancelled; the user finds it again after going elsewhere", async ({ page, app }) => {
  const id = rowsById(await listOf(page, app))[0]!;
  const jobs: Job[] = [];
  const asked = await replay(page, jobs, ({ kind, request }) => ({ id: 9, kind, request, stage: "signals" }));
  await page.goto(`${app.url}#/backtest?run=${id}`);
  const card = page.getByRole("region", { name: "重跑核对" });
  const open = () => page.getByRole("tab", { name: "运行信息" }).click();
  await open();
  await card.getByRole("button", { name: "重跑核对" }).click();
  expect(asked.started).toEqual([{ kind: "runs_rerun", request: { id } }]);
  const bar = card.getByRole("status", { name: "正在重跑核对" });
  await expect(bar).toContainText("40%");
  await expect(bar).toContainText("正在计算选股信号");
  await expect(card.getByRole("button", { name: "重跑核对" })).toHaveCount(0);
  await page.getByRole("link", { name: "数据", exact: true }).click();
  await page.goBack();
  await open();
  await bar.getByRole("button", { name: "取消" }).click();
  await expect(card.getByRole("button", { name: "重跑核对" })).toBeEnabled();
  await expect(bar).toHaveCount(0);
  expect(asked.cancelled).toEqual([9]);
});

test("two records compared: what differs is their range alone", async ({ page, app }) => {
  await page.goto(`${app.url}#/backtest`);
  for (const i of [0, 1]) await rows(page).nth(i).getByRole("checkbox").click();
  const cmp = page.getByRole("region", { name: "比较" });
  await expect(cmp.getByRole("region", { name: "设置不同" }).locator("tbody tr")).toHaveText(["区间2024-03-01 至 2024-10-312024-02-01 至 2024-10-31"]);
  // What was set, then what came of it.
  await expect(cmp.locator("table").last().locator("tbody tr").filter({ hasText: "年化收益" }).first()).toBeVisible();
});

test("a record without the rates of its day says so where they would be, for developers, and is not marked as having something to be noticed", async ({ page, app }) => {
  await page.route("**/api/runs_show", async (route) => {
    const res = await route.fetch();
    const run = (await res.json()) as object;
    await route.fulfill({ response: res, json: { ...run, anomalies: null, fees: [], warnings: [{ code: "fees_unknown", text: "the rates of the run's day are not recorded", params: {} }] } });
  });
  await page.goto(`${app.url}#/backtest`);
  const risks = page.getByRole("tab", { name: "退市与异常" });
  await risks.click();
  await expect(page.getByRole("region", { name: "提示", exact: true })).toContainText("没有提示。");
  await expect(risks.getByRole("img", { name: "有提示" })).toHaveCount(0);
  await page.getByRole("tab", { name: "运行信息" }).click();
  await page.getByRole("button", { name: "开发者模式" }).click();
  await expect(page.getByRole("region", { name: "运行信息", exact: true })).toContainText("运行期间生效的费率规则这次回测当时用的费率没有记下来，结果不受影响");
});

test("订单: every order of a record, with the stock's name and why it was placed; the rejected ones alone; a stock's own are counted on its page", async ({ page, app }) => {
  const run = await app.add("demo-momentum", "2023-01-03", "2025-12-31");
  await page.goto(`${app.url}#/backtest?run=${run}`);
  await page.getByRole("tab", { name: "订单" }).click();
  const orders = page.getByRole("region", { name: "订单" });
  // Beside the orders placed, the list has the one delisted holding that was cleared, which the count leaves out.
  const total = Number(/共 ([\d,]+) 单/.exec(await orders.innerText())![1]!.replace(",", "")) + 1;
  expect(total).toBeGreaterThan(1000); // more than two pages
  const pager = orders.getByLabel("订单分页");
  await expect(pager).toHaveText(`第 1–500 条，共 ${total.toLocaleString("zh-CN")} 条`);
  const first = orders.locator("tbody tr").filter({ hasText: /\d{6}/ }).first();
  await expect(first).toContainText("2023-02-06");
  await expect(first).toContainText(/演示\d+/);
  await expect(first).toContainText("买");
  await expect(first).toContainText("新进入持有名单买入（排第 1 名）");
  await orders.getByRole("button", { name: "下一页" }).click();
  await expect(pager).toHaveText(`第 501–1,000 条，共 ${total.toLocaleString("zh-CN")} 条`);
  await expect(orders.getByRole("alert")).toHaveCount(0);
  await orders.getByRole("button", { name: "只看被拒" }).click();
  await expect(pager).toHaveText("第 1–2 条，共 2 条");
  const rejected = orders.locator("tbody tr").filter({ hasText: /\d{6}/ });
  await expect(rejected).toHaveCount(2);
  await expect(rejected.first()).toContainText("没成交：涨停买不进");
  await rejected.first().getByRole("link").click();
  await expect(page).toHaveURL(new RegExp(`#/stock.*run=${run}`));
  await expect(page.getByText(/^叠加了这次回测里这只股票的 [1-9]\d* 笔订单/)).toBeVisible();
  await expect(page.getByText("桌面版还不能做这一步")).toHaveCount(0);
});

test("交易: what each holding made or lost, all of them together and by what ended them; one kind alone, the worst first, those still held, and the file with all", async ({ page, app }) => {
  const saved = (await (await page.request.post(`${app.url}api/strategy_show`, { data: { id: "demo-momentum" } })).json()) as { strategy: object };
  const run = await app.add({ ...saved.strategy, sell: { mode: "rebalance", stop_loss: 0.05, max_hold_days: 15 } }, "2024-02-01");
  type Row = { code: string; bought: string; sold: string | null; days: number; profit: number; exit: string };
  type Trades = { total: number; rows: Row[]; closed: { trades: number; wins: number; losses: number; win_rate: number; profit: number }; by_exit: { exit: string; stats: { trades: number; profit: number } }[]; held: { count: number; profit: number } };
  const told = async (more: object = {}) => (await (await page.request.post(`${app.url}api/runs_trades`, { data: { id: run, ...more } })).json()) as Trades;
  const all = await told();
  const stops = all.by_exit.find((x) => x.exit === "stop_loss")!.stats;
  expect([all.closed.wins > 0, all.closed.losses > 0, stops.trades > 0, all.held.count > 0]).toEqual([true, true, true, true]);
  await page.goto(`${app.url}#/backtest?run=${run}`);
  await page.getByRole("tab", { name: "交易" }).click();
  const card = page.getByRole("region", { name: "交易" });
  const stat = card.locator(".stat").filter({ hasText: "交易胜率" });
  await expect(stat).toContainText(`${(all.closed.win_rate * 100).toFixed(1)}%`);
  await expect(stat).toContainText(`${all.closed.trades} 笔：赚 ${all.closed.wins} 笔，亏 ${all.closed.losses} 笔`);
  await expect(card).toContainText("已经包含分红");
  const list = card.getByRole("table", { name: "交易", exact: true });
  await expect(list).toHaveAttribute("aria-rowcount", String(Math.min(500, all.closed.trades)));
  // One kind of exit alone: a click on its line, and again takes it back.
  const kind = card.getByRole("table", { name: "按清仓原因" }).getByRole("button", { name: "止损", exact: true });
  await kind.click();
  await expect(list).toHaveAttribute("aria-rowcount", String(stops.trades));
  await expect(list.locator("tbody tr").first()).toContainText("止损：较成本下跌");
  await expect(stat).toContainText(`${all.closed.trades} 笔`); // the whole run's still
  await kind.click();
  await expect(list).toHaveAttribute("aria-rowcount", String(Math.min(500, all.closed.trades)));
  // The most first, then the worst first.
  await list.getByRole("button", { name: "盈亏（元）" }).click();
  await list.getByRole("button", { name: "盈亏（元） ↓" }).click();
  const worst = (await told({ sort: "profit", descending: false })).rows[0]!;
  await expect(list.locator("tbody tr").first()).toContainText(worst.code);
  await expect(list.locator("tbody tr").first()).toContainText(worst.bought);
  const [file] = await Promise.all([page.waitForEvent("download"), card.getByRole("button", { name: "导出表格" }).click()]);
  await expect(card.getByRole("status")).toContainText(`共 ${all.closed.trades + all.held.count} 行`);
  expect(readFileSync(await file.path(), "utf8").split("\r\n").length).toBe(all.closed.trades + all.held.count + 2);
  await card.getByRole("button", { name: `还持有 ${all.held.count}` }).click();
  await expect(list).toHaveAttribute("aria-rowcount", String(all.held.count));
  await expect(list).not.toContainText("清仓日");
  // Its stock page, and back at the same place.
  await list.locator("tbody tr").first().getByRole("link").click();
  await expect(page).toHaveURL(new RegExp(`#/stock.*run=${run}`));
  await page.goBack();
  await expect(list).toHaveAttribute("aria-rowcount", String(all.held.count));
  // 持仓 is much shorter: the page stays where it is under the mouse all the same.
  const tab = page.getByRole("tab", { name: "持仓" });
  await page.mouse.wheel(0, 1); // the page come back to is the user's from here on
  await tab.evaluate((e) => window.scrollTo(0, e.getBoundingClientRect().top + window.scrollY - 100));
  const at = (await tab.boundingBox())!.y;
  await tab.click();
  await expect(page.getByRole("tabpanel").getByRole("heading", { name: "持仓数与仓位" })).toBeVisible();
  expect(Math.abs((await tab.boundingBox())!.y - at)).toBeLessThan(2);
});

test("试几组参数: two numbers of the strategy, every combination in one table; the present one marked and as its own backtest has it, one that cannot be says why; one is backtested, one put in the draft, the strategy stays", async ({ page, app }) => {
  const ask = async <T>(op: string, data: object) => (await (await page.request.post(`${app.url}api/${op}`, { data })).json()) as T;
  const before = await ask<{ n: number; strategy: { top_n: number } }>("strategy_show", { id: "demo-momentum" });
  expect(before.strategy.top_n).toBe(10);
  await page.goto(`${app.url}#/backtest?use=demo-momentum`);
  await page.getByLabel("开始日").fill(STARTS[0]);
  await page.getByLabel("结束日").fill(END);
  const form = page.getByRole("group", { name: "试几组参数", exact: true });
  await page.getByRole("button", { name: "试几组参数" }).click();
  await expect(form.getByLabel("第一个数字", { exact: true }).locator("option:checked")).toHaveText("持有（只）");
  await expect(form.getByLabel("第一个数字的值")).toHaveValue("10");
  await expect(form).toContainText("现在是 10。");
  const go = form.getByRole("button", { name: "开始试" });
  await expect(go).toBeDisabled(); // one value alone
  // A range, too long at first.
  for (const [name, value] of [["从", "1"], ["到", "31"], ["每隔", "1"]] as const) await form.getByLabel(`第一个数字${name}`, { exact: true }).fill(value);
  await form.getByRole("button", { name: "填上" }).click();
  await expect(form.getByRole("status")).toHaveText("一共 31 组，一次最多 30 组，请少填几个值");
  await expect(go).toBeDisabled();
  await form.getByLabel("第一个数字的值").fill("5, 10");
  await form.getByRole("button", { name: "＋ 再加一个数字" }).click();
  await form.getByLabel("第二个数字", { exact: true }).selectOption({ label: "已持有的在前几名就继续持有" });
  await form.getByLabel("第二个数字的值").fill("不设，8");
  await expect(form.getByRole("status")).toHaveText("一共 4 组");
  await go.click();
  const result = page.getByRole("region", { name: "试几组参数的结果" });
  const table = result.getByRole("table", { name: "每组的结果" });
  await expect(table.locator("tbody tr")).toHaveCount(4, { timeout: 60_000 });
  await expect(result.getByRole("note", { name: "怎么看" })).toContainText("碰巧");
  await expect(result).not.toContainText("最优");
  // The strategy as it is: its own backtest of these days was made at the start.
  const own = (await ask<{ rows: { start: string; id: string }[] }>("runs_list", {})).rows.find((r) => r.start === STARTS[0])!;
  const shown = await ask<{ metrics: Record<string, { value: number }> }>("runs_show", { id: own.id });
  const present = table.locator("tbody tr").filter({ hasText: "现在的参数" });
  await expect(present).toHaveCount(1);
  await expect(present).toContainText("10");
  await expect(present).toContainText(`${(shown.metrics.annual_return!.value * 100).toFixed(2)}%`);
  await expect(present).toContainText(shown.metrics.sharpe!.value.toFixed(2));
  // 10 held and kept within the first 8 is no strategy: said in its own row.
  await expect(table.locator("tbody tr").nth(3)).toContainText("持有缓冲要大于持有只数");
  await expect(table.locator("tbody tr").nth(3).getByRole("button")).toHaveCount(0);
  await expect(result.getByRole("table", { name: "两个数字的搭配" }).locator("tbody tr")).toHaveCount(2);
  // Sorted by a figure, the one without it stays last.
  await table.getByRole("button", { name: "夏普比率" }).click();
  await expect(table.locator("tbody tr").nth(3)).toContainText("持有缓冲要大于持有只数");
  await table.getByRole("button", { name: "夏普比率 ↓" }).click();
  await expect(table.locator("tbody tr").nth(3)).toContainText("持有缓冲要大于持有只数");
  await result.getByRole("button", { name: "每年的收益" }).click();
  await expect(table.getByRole("button", { name: "2024" })).toBeVisible();
  await result.getByRole("button", { name: "整段的指标" }).click();
  const [file] = await Promise.all([page.waitForEvent("download"), result.getByRole("button", { name: "导出表格" }).click()]);
  expect(readFileSync(await file.path(), "utf8")).toMatch(/^\uFEFF持有（只）,已持有的在前几名就继续持有,总收益（%）,年化收益（%）,最大回撤（%）,夏普比率,年化换手率（%）,2024（%）,说明\r\n/);
  // One of them backtested by itself: a record, with the same numbers; the strategy stays the chosen one.
  const five = table.locator("tbody tr").filter({ hasText: /^5不设/ });
  const sharpe = (await five.locator("td").nth(5).innerText()).trim();
  await five.getByRole("button", { name: "用这组参数回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?use=demo-momentum&run=[0-9a-f]+/, { timeout: 60_000 });
  await expect(page.getByRole("region", { name: "回测结果" }).locator(".stat").filter({ hasText: "夏普比率" }).first().locator(".stat-v")).toHaveText(sharpe);
  await expect(page.getByRole("region", { name: "回测结果" }).getByRole("heading", { level: 2 }).first()).toBeInViewport(); // it is far below the table
  const called = `${NAME}：持有 5 只，已持有的在前几名就继续持有 不设`;
  await expect(page.getByRole("region", { name: "回测结果" }).getByRole("heading", { level: 2 }).first()).toHaveText(called);
  await expect(rows(page).first().locator("td").nth(1)).toContainText(called);
  expect(files(app.data)).toHaveLength(3);
  // Left and come back to, the table is still there; one goes into the draft, and nothing is saved over the strategy.
  await page.getByRole("link", { name: "选股", exact: true }).click();
  await expect(result).toHaveCount(0);
  await page.goBack();
  await five.getByRole("button", { name: "放进草稿" }).click();
  await expect(page).toHaveURL(/#\/strategy\?id=demo-momentum/);
  await expect(page.getByLabel("持有", { exact: true })).toHaveValue("5");
  await expect(page.getByText("草稿：有未保存的修改")).toBeVisible();
  const after = await ask<{ n: number; strategy: { top_n: number } }>("strategy_show", { id: "demo-momentum" });
  expect([after.n, after.strategy.top_n]).toEqual([before.n, 10]);
  // Another group would replace it: asked first, as it is not saved.
  await page.goBack();
  await present.getByRole("button", { name: "放进草稿" }).click();
  await result.getByRole("group", { name: "换掉草稿" }).getByRole("button", { name: "不换" }).click();
  await expect(page).toHaveURL(/#\/backtest/);
  await result.getByRole("button", { name: "关掉" }).click();
  await expect(result).toHaveCount(0);
});

test("试几组参数, the numbers within formulas: each with the formula around it, the days of what the form built by name; a group has the formula with its values in it", async ({ page, app }) => {
  const ask = async <T>(op: string, data: object) => (await (await page.request.post(`${app.url}api/${op}`, { data })).json()) as T;
  const { strategy } = await ask<{ strategy: Record<string, unknown> }>("strategy_show", { id: "demo-momentum" });
  const ofForm = ["LT", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 5]], 1], 0.5];
  const spec = {
    ...strategy,
    filters: [
      { name: "5 日涨跌幅小于 50%", expr: ofForm },
      { name: "价格", expr: { text: "C > 1 AND C > MA(C, 5) * 0.5" } },
      { name: "停用的", enabled: false, expr: { text: "C > 77" } },
    ],
    market: { index: "000300.SH", expr: { text: "C > MA(C, 20)" }, otherwise: "no_buys" },
  };
  await page.goto(`${app.url}#/data`);
  await page.evaluate((d) => localStorage.setItem("wequant.strategy.draft", JSON.stringify(d)), { id: null, name: "公式里的数", spec });
  await page.goto(`${app.url}#/backtest?use=draft`);
  await page.reload();
  await page.getByLabel("开始日").fill(STARTS[0]);
  await page.getByLabel("结束日").fill(END);
  await page.getByRole("button", { name: "试几组参数" }).click();
  const form = page.getByRole("group", { name: "试几组参数", exact: true });
  const first = form.getByLabel("第一个数字", { exact: true });
  await expect(first.locator("option", { hasText: "条件“价格”" })).toHaveText(["条件“价格”里的 1：C > 1 AND C > MA(C, 5) * 0.5", "条件“价格”里的 5：C > 1 AND C > MA(C, 5) * 0.5", "条件“价格”里的 0.5：C > 1 AND C > MA(C, 5) * 0.5"]);
  await expect(first.locator("option", { hasText: "5 日涨跌幅小于" })).toHaveText(["5 日涨跌幅小于（%）", "条件“5 日涨跌幅小于 50%”的天数"]);
  await expect(first.locator("option", { hasText: "77" })).toHaveCount(0);
  // A count of days is a whole number, said at once; none can be left out.
  await first.selectOption({ label: "条件“价格”里的 5：C > 1 AND C > MA(C, 5) * 0.5" });
  await expect(form).toContainText("C > 1 AND C > MA(C, 5) * 0.5现在是 5。");
  await form.getByLabel("第一个数字的值").fill("5, 7.5");
  await expect(form.getByLabel("第一个数字的值")).toHaveAttribute("aria-invalid", "true");
  await form.getByLabel("第一个数字的值").fill("5, 不设");
  await expect(form.getByLabel("第一个数字的值")).toHaveAttribute("aria-invalid", "true");
  await form.getByLabel("第一个数字的值").fill("5, 8");
  await form.getByRole("button", { name: "＋ 再加一个数字" }).click();
  await form.getByLabel("第二个数字", { exact: true }).selectOption({ label: "大盘均线的天数" });
  await form.getByLabel("第二个数字的值").fill("20，10");
  await form.getByRole("button", { name: "开始试" }).click();
  const result = page.getByRole("region", { name: "试几组参数的结果" });
  const table = result.getByRole("table", { name: "每组的结果" });
  await expect(table.locator("tbody tr")).toHaveCount(4, { timeout: 60_000 });
  await expect(table.locator("thead")).toContainText("C > 1 AND C > MA(C, 5) * 0.5");
  await expect(table.locator("tbody tr").filter({ hasText: "现在的参数" })).toHaveCount(1);
  const other = table.locator("tbody tr").filter({ hasText: /^810/ });
  await other.getByRole("button", { name: "用这组参数回测" }).click();
  await expect(page).toHaveURL(/run=[0-9a-f]+/, { timeout: 60_000 });
  const id = /run=([0-9a-f]+)/.exec(page.url())![1]!;
  const run = await ask<{ name: string; strategy: { filters: { expr: unknown }[]; market: { expr: unknown } } }>("runs_show", { id });
  expect(run.name).toBe("公式里的数：条件“价格”里的 5 改为 8，大盘均线的天数 10");
  expect(JSON.stringify(run.strategy.filters[1]!.expr)).toContain('["MA","adj_close",8]');
  expect(JSON.stringify(run.strategy.market.expr)).toMatch(/\["MA","\w+",10\]/);

  // The days of a condition of the form: its name goes with them. A formula goes into the draft as it was written.
  await first.selectOption({ label: "条件“5 日涨跌幅小于 50%”的天数" });
  await form.getByLabel("第一个数字的值").fill("5, 9, 11");
  await form.getByLabel("第二个数字", { exact: true }).selectOption({ label: "条件“价格”里的 5：C > 1 AND C > MA(C, 5) * 0.5" });
  await form.getByLabel("第二个数字的值").fill("5, 8");
  await form.getByRole("button", { name: "开始试" }).click();
  await expect(table.locator("tbody tr")).toHaveCount(6, { timeout: 60_000 });
  await table.locator("tbody tr").filter({ hasText: /^98/ }).getByRole("button", { name: "放进草稿" }).click();
  await expect(page).toHaveURL(/#\/strategy/);
  const draft = await page.evaluate(() => JSON.parse(localStorage.getItem("wequant.strategy.draft")!) as { spec: { filters: { name: string; expr: unknown }[] } });
  expect(draft.spec.filters[0]).toMatchObject({ name: "9 日涨跌幅小于 50%", expr: ["LT", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 9]], 1], 0.5] });
  expect(draft.spec.filters[1]).toMatchObject({ name: "价格", expr: { text: "C > 1 AND C > MA(C, 8) * 0.5" } });
});

test("试几组参数 is not offered by the Python version, which does not have it", async ({ page, app }) => {
  await asPython(page);
  await page.goto(`${app.url}#/backtest?use=demo-momentum`);
  await expect(page.getByRole("button", { name: "开始回测" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "试几组参数" })).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "订单" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "交易" })).toHaveCount(0);
});

test("大盘条件: switched on and written, the preview, the picks and 今日 say when it is not met; a backtest counts those days as the index has them, shades them and sells on them; switched off nothing of it is left", async ({ page, app }) => {
  const ask = async <T>(op: string, data: object) => (await (await page.request.post(`${app.url}api/${op}`, { data })).json()) as T;
  await page.goto(`${app.url}#/strategy?id=demo-momentum`);
  const card = page.getByRole("region", { name: "大盘条件" });
  const use = card.getByRole("checkbox");
  await expect(use).not.toBeChecked();
  await use.check();
  await expect(card.getByLabel("均线天数")).toHaveValue("60");
  await expect(card.getByRole("button", { name: "不买新的" })).toHaveAttribute("aria-pressed", "true");
  // One that no day meets.
  await card.getByRole("button", { name: "写公式" }).click();
  const formula = card.getByRole("textbox");
  await formula.fill("C > 100000");
  await formula.blur();
  const said = page.getByRole("note", { name: "大盘条件" });
  const never = "大盘条件不满足：沪深300不满足 C > 100000，下一个交易日不买新的，手里的照常。";
  await expect(said).toHaveText(never);
  await page.getByRole("link", { name: "选股页 ›" }).click();
  await expect(page).toHaveURL(/#\/picks/);
  await expect(said).toHaveText(never);
  await page.goBack();
  // What only stocks have is refused where it stands.
  await formula.fill("C > ST");
  await formula.blur();
  await expect(card).toContainText("第 1 行第 5 列：ST 是个股才有的，指数没有");
  await formula.fill("C > MA(C, 20)");
  await formula.blur();
  await card.getByRole("button", { name: "看均线" }).click();
  await expect(card.getByLabel("均线天数")).toHaveValue("20");
  await card.getByRole("button", { name: "全部卖出" }).click();

  await page.goto(`${app.url}#/backtest?use=draft`);
  await page.getByLabel("开始日").fill(STARTS[0]);
  await page.getByLabel("结束日").fill(END);
  await page.getByRole("button", { name: "开始回测" }).click();
  // The closes under the average of 20, worked out here from the index's own.
  const { rows: bars } = await ask<{ rows: { date: string; close: number }[] }>("data_index_bars", { codes: ["000300.SH"], end: END });
  const mean = (i: number) => bars.slice(i - 19, i + 1).reduce((sum, bar) => sum + bar.close, 0) / 20;
  const looked = bars.map(({ date, close }, i) => ({ date, met: close > mean(i) })).filter(({ date }) => date >= STARTS[0]);
  const under = looked.filter(({ met }) => !met).map(({ date }) => date);
  expect(under.length).toBeGreaterThan(5);
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result).toContainText(`大盘条件：沪深300收盘在 20 日均线之上，不满足时全部卖出。看了 ${looked.length} 个交易日，${under.length} 个不满足。`, { timeout: 60_000 });
  await expect(result.getByText("大盘条件不满足", { exact: true })).toBeVisible(); // the shade's name
  // A run of the draft has its name; that it is not saved is said beside it.
  await expect(result.getByRole("heading", { level: 2 }).first()).toHaveText(NAME);
  await expect(result.getByText("未保存的策略", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "交易" }).click();
  await expect(page.getByRole("tabpanel")).toContainText("大盘条件");
  // The first of those days with something held: all of it is to be sold.
  const { rows: runs } = await listOf(page, app);
  const first = under.find((day) => day > "2024-02-05")!;
  await page.goto(`${app.url}#/backtest?run=${runs[0]!.id}&day=${first}`);
  await expect(page.getByTestId("day").getByRole("note", { name: "大盘条件" })).toHaveText("大盘条件不满足：沪深300没有收在 20 日均线之上，下一个交易日全部卖出。");

  await page.goto(`${app.url}#/strategy?id=demo-momentum`);
  await use.uncheck();
  await expect(card.getByLabel("均线天数")).toHaveCount(0);
  await expect(page.getByText("草稿：有未保存的修改")).toHaveCount(0); // as it is saved
});

test("大盘条件 in 今日: a followed strategy says that it is not met", async ({ page, app }) => {
  const ask = async <T>(op: string, data: object) => (await (await page.request.post(`${app.url}api/${op}`, { data })).json()) as T;
  const { strategy } = await ask<{ strategy: object }>("strategy_show", { id: "demo-momentum" });
  const market = { index: "000300.SH", expr: { text: "C > 100000" }, otherwise: "sell_all" };
  const { id } = await ask<{ id: string }>("strategy_save", { name: "看大盘的", strategy: { ...strategy, market } });
  await page.addInitScript((v) => localStorage.setItem("wequant.follow", v), JSON.stringify([id]));
  await page.goto(`${app.url}#/`);
  const followed = page.getByRole("region", { name: "我关注的策略" });
  await expect(followed.getByRole("note", { name: "大盘条件" })).toContainText("大盘条件不满足：沪深300不满足 C > 100000", { timeout: 30_000 });
  await ask("strategy_archive", { id }); // out of the way of the others
});

test("大盘条件 is not offered by the Python version, which refuses it", async ({ page, app }) => {
  await asPython(page);
  await page.goto(`${app.url}#/strategy?id=demo-momentum`);
  await expect(page.getByRole("region", { name: "入选名单" })).toContainText("演示");
  await expect(page.getByRole("region", { name: "大盘条件" })).toHaveCount(0);
});

test("用到的异常数据: the whole list is read, each use with its day and what it was used for", async ({ page, app }) => {
  const run = await app.add("demo-momentum", "2023-01-03", "2025-12-31");
  await page.goto(`${app.url}#/backtest?run=${run}`);
  const risks = page.getByRole("tab", { name: "退市与异常" });
  await expect(risks.getByRole("img", { name: "有提示" })).toBeVisible();
  await risks.click();
  const card = page.getByRole("region", { name: "用到的异常数据" });
  await expect(card).toContainText("2 只股票、2 个数据点");
  await expect(card).toContainText("显示 5 条，共 5 条");
  await expect(card.locator("tbody tr")).toHaveCount(5);
  await expect(card.locator("tbody tr").filter({ hasText: "估值" })).toContainText("2024-07-15");
  await expect(card).not.toContainText("没有读出来");
});

test("某一天: what was held, decided and traded; a target kept by a sell rule without a score or a weight is a target all the same", async ({ page, app }) => {
  // No value for a stock that did not rise, and no selling within ten days.
  const kept = (more: object) => ({ factors: [{ name: "三日涨幅", expr: { text: "LN(C - REF(C, 3))" } }], top_n: 5, period: "day", sell: { min_hold_days: 10 }, ...more });
  const card = page.getByTestId("day");
  const decided = card.locator("tr.clickable");
  const cell = (row: ReturnType<Page["locator"]>, n: number) => row.locator("td").nth(n);
  for (const [strategy, weight] of [[kept({}), "20.00%"], [kept({ weighting: "score" }), "—"]] as const) {
    const run = await app.add(strategy, "2024-09-02");
    await page.goto(`${app.url}#/backtest?run=${run}&day=2024-09-03`);
    await expect(card.getByRole("heading", { level: 2 })).toHaveText("某一天 · 2024-09-03");
    await expect(card).toContainText(/权益 [\d,.]+ 元，现金 [\d,.]+ 元/);
    const held = card.locator("table").first().locator("tbody tr");
    await expect(held.first()).toContainText(/演示\d+/);
    const unscored = decided.filter({ hasText: "300122" });
    await expect(cell(unscored, 1)).toHaveText("入选");
    for (const [n, text] of [[2, "—"], [3, "—"], [4, weight], [6, "继续持有"]] as const) await expect(cell(unscored, n)).toHaveText(text);
    await expect(card).toContainText("点决策表里的代码查看判断链。“—”表示没有分数：不在入选名单里的持仓，回测记录只保留名次；按卖出规则留着的股票，当天可能算不出分数。");
    await expect(card.getByRole("alert")).toHaveCount(0);
  }
  // Its ten days over, it is sold for want of a score; another for its rank.
  await page.getByTestId("day").getByLabel("某一天").fill("2024-09-16");
  await expect(cell(decided.filter({ hasText: "300122" }), 1)).toHaveText("没有分数");
  await expect(cell(decided.filter({ hasText: "300122" }), 6)).toHaveText("卖出");
  await expect(cell(decided.filter({ hasText: "600050" }), 1)).toHaveText("有分未入选");
  await expect(card.getByRole("heading", { name: "当天的成交" })).toBeVisible();
});

test("保留, 导出, 删除 and 导入: a kept record is not deleted, a deleted one is shown and compared no more, and its file brings it back as it was", async ({ page, app }) => {
  const kept = () => (existsSync(join(app.data, "settings.json")) ? (JSON.parse(readFileSync(join(app.data, "settings.json"), "utf8")) as { pinned_runs?: string[] }).pinned_runs ?? [] : []);
  const said = records(page).getByRole("status");
  const choose = records(page).locator('input[type=file][accept=".wqrun"]');
  const [newest, older] = rowsById(await listOf(page, app));
  await page.goto(`${app.url}#/backtest?run=${newest}&cmp=${newest},${older}`);
  await expect(page.getByRole("region", { name: "比较" })).toBeVisible();
  const row = rows(page).nth(0);
  await row.getByRole("button", { name: "保留" }).click();
  await expect(said).toContainText("已保留：不会被自动清理。");
  expect(kept()).toEqual([newest]);
  await expect(row.getByRole("button", { name: "删除" })).toBeDisabled();
  await expect(row.getByRole("button", { name: "删除" })).toHaveAttribute("title", "先取消保留，才能删除");
  await row.getByRole("button", { name: "已保留" }).click();
  await expect(said).toHaveText("已取消保留");
  expect(kept()).toEqual([]);

  const download = page.waitForEvent("download");
  await row.getByRole("button", { name: "导出" }).click();
  const file = (await download).suggestedFilename();
  expect(file).toBe(`${newest}.wqrun`);
  const whole = readFileSync(await (await download).path());
  expect(whole.equals(readFileSync(join(app.data, "runs", file)))).toBe(true);

  const asked: string[] = [];
  page.on("request", (r) => r.url().includes("/api/runs_") && asked.push(`${r.url().split("/api/")[1]} ${r.postData()}`));
  page.once("dialog", (d) => void d.accept());
  await row.getByRole("button", { name: "删除" }).click();
  await expect(said).toHaveText("已删除");
  await expect(rows(page)).toHaveCount(1);
  await expect(page).toHaveURL(new RegExp(`#/backtest\\?cmp=${older}$`));
  await expect(rows(page).nth(0)).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("region", { name: "比较" })).toHaveCount(0);
  expect(files(app.data)).toEqual([`${older}.wqrun`]);
  expect(asked.filter((a) => a.includes(newest!) && !a.startsWith("runs_delete"))).toEqual([]);

  await choose.setInputFiles({ name: file, mimeType: "application/octet-stream", buffer: whole });
  await expect(said).toHaveText("已导入回测记录");
  await expect(rows(page)).toHaveCount(2);
  await expect(page).toHaveURL(new RegExp(`run=${newest}`));
  expect(whole.equals(readFileSync(join(app.data, "runs", file)))).toBe(true);
  await choose.setInputFiles({ name: file, mimeType: "application/octet-stream", buffer: whole });
  await expect(said).toHaveText("这里已经有这条记录了，没有改动");
});

test("a file the Python version exported is refused as such, not as damaged", async ({ page, app }) => {
  await page.goto(`${app.url}#/backtest`);
  const zip = Buffer.concat([Buffer.from("PK\x03\x04"), Buffer.alloc(200)]); // what that version writes
  await records(page).locator('input[type=file][accept=".wqrun"]').setInputFiles({ name: "0123456789abcdef.wqrun", mimeType: "application/octet-stream", buffer: zip });
  const alert = records(page).getByRole("alert");
  await expect(alert).toContainText("没有导入这看起来是 Python 版导出的回测记录，桌面版不能直接导入");
  await expect(alert).not.toContainText("请求不合法");
  await expect(rows(page)).toHaveCount(2);
});

test("存储: over the limit it is said by how much and what will go, at once when the limit is lowered; and when what is kept or does not read stays over it", async ({ page, app }) => {
  const [newest, older] = rowsById(await listOf(page, app));
  const bytes = (id: string) => statSync(join(app.data, "runs", `${id}.wqrun`)).size;
  const total = bytes(newest!) + bytes(older!);
  await page.goto(`${app.url}#/data`);
  const card = page.getByRole("region", { name: "存储", exact: true });
  const over = card.getByRole("note", { name: "回测记录的清理" });
  const limit = async (n: number) => {
    await card.getByLabel("回测记录上限").fill(String(n / 2 ** 30));
    await card.getByLabel("回测记录上限").press("Enter");
  };
  await expect(card).toContainText("回测记录上限");
  await expect(card.locator(".swatch").first()).toBeVisible();
  await expect(over).toHaveCount(0);
  await limit(total - 10 * 1024);
  await expect(over).toHaveText("回测记录超过上限 10 KB，下次保存回测时会从最旧的删起，保留的不删。");
  expect(files(app.data)).toHaveLength(2);
  // The older one goes, and the newer one, kept, is over the limit by itself.
  await page.request.post(`${app.url}api/runs_pin`, { data: { id: newest, pinned: true } });
  await limit(bytes(newest!) - 20 * 1024);
  await expect(over).toHaveText(/^回测记录超过上限 \d+ KB，下次保存回测时会从最旧的删起。保留的和读不出来的不会自动删，删完其他的还会超过；可以提高上限、取消几条保留，或者删掉坏了的记录。$/);
  await card.getByRole("button", { name: /^清理可清理的部分/ }).click();
  await expect(card.getByRole("status")).toContainText("1 条回测记录");
  await expect(over).toHaveText("回测记录超过上限 20 KB。剩下的都是保留的和读不出来的，不会自动删；可以提高上限、取消几条保留，或者删掉坏了的记录。");
  expect(files(app.data)).toEqual([`${newest}.wqrun`]);
});

test("settings that do not read: no record is cleaned up, said beside 保留 and in 存储, until the user sets the limit, the one it reads as too", async ({ page, app }) => {
  const settings = join(app.data, "settings.json");
  const [newest, older] = rowsById(await listOf(page, app));
  const usage = async () => (await (await page.request.post(`${app.url}api/storage_usage`, { data: {} })).json()) as { runs_kept?: string; free_runs: number };
  await page.goto(`${app.url}#/backtest`);
  await expect(rows(page)).toHaveCount(2);
  const note = page.getByRole("note", { name: "回测记录的清理" });
  await expect(note).toHaveCount(0);
  writeFileSync(settings, '{"runs_limit_gb": 0.0001, "pinned_runs": ["');
  await page.reload();
  await expect(note).toHaveText((await usage()).runs_kept!);
  await rows(page).nth(0).getByRole("button", { name: "保留" }).click();
  await expect(records(page).getByRole("status")).toContainText("已保留");
  const why = (await usage()).runs_kept!;
  expect(why).toMatch(/回测/);
  await expect(note).toHaveText(why);
  // The same on the data page, once; nothing goes.
  await page.goto(`${app.url}#/data`);
  const card = page.getByRole("region", { name: "存储", exact: true });
  await expect(card.getByText(why, { exact: true })).toHaveCount(1);
  await expect(card.getByRole("button", { name: /^清理可清理的部分/ })).toBeVisible();
  expect((await usage()).free_runs).toBe(0);
  const limit = card.getByLabel("回测记录上限");
  await expect(limit).toHaveValue("2");
  await limit.click();
  await limit.press("Tab");
  expect((await usage()).runs_kept).toBe(why);
  await limit.press("Enter");
  await expect(card.getByText(why, { exact: true })).toHaveCount(0);
  expect(JSON.parse(readFileSync(settings, "utf8"))).toMatchObject({ runs_limit_gb: 2, pinned_runs: [newest] });
  await page.goto(`${app.url}#/backtest`);
  await expect(rows(page)).toHaveCount(2);
  await expect(note).toHaveCount(0);
  expect(files(app.data)).toContain(`${older}.wqrun`);
});

test.describe("records that do not read", () => {
  // Listed by their names: these come before any record's own, whose id is another each time.
  const [cut, later] = ["0".repeat(16), `${"0".repeat(15)}1`];
  const damage = (data: string) => {
    const at = (name: string) => join(data, "runs", `${name}.wqrun`);
    const [first] = files(data);
    const whole = readFileSync(join(data, "runs", first!));
    const id = first!.replace(".wqrun", "");
    const newer = Buffer.from(whole);
    newer.writeUInt16LE(99, 8); // the format's number
    writeFileSync(at(cut), whole.subarray(0, 5000));
    writeFileSync(at(later), newer);
    writeFileSync(at(`${id} 副本`), whole);
    return { copy: `${id} 副本.wqrun`, size: `${Math.round(whole.length / 1024)} KB` };
  };
  test("they are named under the others with their size, file and reason, and where they are; one opened by its link says why it does not", async ({ page, app }) => {
    const { copy, size } = damage(app.data);
    await page.goto(`${app.url}#/backtest`);
    await expect(rows(page)).toHaveCount(2);
    const block = records(page).locator("details");
    await expect(block.locator("summary")).toHaveText("有 3 条记录读不出来");
    await expect(block.getByRole("list")).toBeHidden();
    await block.locator("summary").click();
    await expect(block).toContainText(`这些文件在 ${join(app.data, "runs")}`);
    const items = block.getByRole("listitem");
    await expect(items).toHaveCount(3);
    await expect(items.nth(0)).toHaveText(new RegExp(`^\\d{4}-\\d\\d-\\d\\d \\d\\d:\\d\\d(:\\d\\d)? 存的 · 5 KB · ${cut}\\.wqrun回测记录文件 .* 坏了，读不出来`));
    await expect(items.nth(1)).toContainText(`${size} · ${later}.wqrun这条回测记录是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看`);
    await expect(items.nth(2)).toContainText(`${size} · ${copy}文件名 “${copy}” 和里面的回测记录对不上`);
    // Only the damaged one can be deleted here; asked first, with why.
    await expect(block.getByRole("button")).toHaveText(["删除"]);
    let asked = "";
    page.once("dialog", (d) => ((asked = d.message()), void d.accept()));
    await items.nth(0).getByRole("button", { name: "删除" }).click();
    await expect(records(page).getByRole("status")).toHaveText("已删除");
    expect(asked).toMatch(/^删除 \d{4}-\d\d-\d\d \d\d:\d\d(:\d\d)? 存的这条回测记录？回测记录文件 .* 坏了，读不出来.*。删除后不能恢复。$/);
    await expect(block.locator("summary")).toHaveText("有 2 条记录读不出来");
    expect(files(app.data)).not.toContain(`${cut}.wqrun`);
    await page.goto(`${app.url}#/backtest?run=${later}`);
    const alert = page.getByRole("alert").filter({ hasText: "这条回测记录打不开" });
    await expect(alert).toContainText("把 WeQuant 更新到最新版就能看");
    await expect(page.locator("main")).not.toContainText("请求不合法");
  });

  test("one without permission too, on a system that has them", async ({ page, app }) => {
    test.skip(process.platform === "win32" || process.getuid?.() === 0, "every file can be read here");
    const file = join(app.data, "runs", files(app.data)[0]!);
    const { mode } = statSync(file);
    chmodSync(file, 0);
    try {
      await page.goto(`${app.url}#/backtest`);
      await expect(rows(page)).toHaveCount(1);
      await records(page).locator("summary").click();
      await expect(records(page).getByRole("listitem")).toContainText("没有权限打开");
    } finally {
      chmodSync(file, mode);
    }
  });

  test("with no other record, no page says that nothing was run yet", async ({ page, app }) => {
    damage(app.data);
    for (const f of files(app.data)) if (f !== `${cut}.wqrun` && f !== `${later}.wqrun`) rmSync(join(app.data, "runs", f));
    await page.goto(`${app.url}#/`);
    const recent = page.getByRole("region", { name: "最近的回测" });
    await expect(recent).toContainText("回测记录都读不出来，文件还在，没有被删除。");
    await recent.getByRole("link", { name: "去回测页看原因" }).click();
    await expect(records(page).locator("summary")).toHaveText("有 2 条记录读不出来");
    await expect(page.getByRole("region", { name: "回测结果" })).toContainText("能读出来的记录里没有这个策略，设好日期和资金后点开始回测。");
    await page.goto(`${app.url}#/strategy?view=list`);
    await expect(page.locator(".strategy-item").first()).toContainText("能读出来的记录里没有这个策略");
    for (const at of ["#/", "#/backtest", "#/strategy?view=list"]) {
      await page.goto(app.url + at);
      await expect(page.locator("main")).toContainText(/读不出来|能读出来/);
      await expect(page.getByText("还没有回测过")).toHaveCount(0);
    }
  });
});
