// Run records as the desktop app reads them (WQ_BACKEND=rust only): backtests the Python version made of the demo data,
// converted by tools.app_export.runs into an App's data folder of these tests' own, some of them damaged there.
// run-records.spec.ts poses what is not brought about here.
import { spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Page } from "@playwright/test";
import { expect, rust, test as base } from "./fixtures";
import { openApp, ownFolder } from "./ownApp";

const NAME = "演示：20 日动量前 10"; // demo-momentum's, saved in the demo home
/** Their first days: the records' order in the list is the other way round, newest first. */
const STARTS = ["2024-02-01", "2024-03-01"] as const;

interface App {
  url: string;
  data: string;
  /** Has the Python version run a strategy (saved, or its JSON) from each of these days, and converts the records: their
   * ids, by the days. */
  add: (strategy: string, ...starts: string[]) => string[];
  /** Runs a command of the Python version on its own data folder. */
  python: (...args: string[]) => void;
}
/** An App with the two records. One for all the tests, which put back what they change. */
const test = base.extend<object, { app: App }>({
  app: [
    async ({}, use, info) => {
      const own = ownFolder(`runs-${info.workerIndex}`);
      const [python, data] = [join(own, "python"), join(own, "data")];
      cpSync(process.env.WQ_DEMO_HOME ?? "", python, { recursive: true });
      cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
      const uv = (...args: string[]) => {
        const r = spawnSync(process.env.WQ_UV ?? "uv", ["run", "--frozen", ...args], { cwd: resolve(".."), encoding: "utf8", env: { ...process.env, WEQUANT_HOME: python } });
        if (r.status !== 0) throw new Error(`${args.join(" ")}: ${r.stderr || r.stdout}`);
      };
      const add: App["add"] = (strategy, ...starts) => {
        const json = join(own, "strategy.json");
        if (strategy.startsWith("{")) writeFileSync(json, strategy);
        const ids = starts.map((start) => {
          rmSync(join(python, "runs"), { recursive: true, force: true });
          uv("wequant", "backtest", "--strategy", strategy.startsWith("{") ? json : strategy, "--start", start, "--end", "2024-10-31");
          uv("python", "-m", "tools.app_export.runs", "--home", python, "--app", data);
          return readdirSync(join(python, "runs")).find((name) => /^[0-9a-f]{16}$/.test(name))!;
        });
        return ids;
      };
      add("demo-momentum", ...STARTS);
      const { url, close } = await openApp(own, { home: data, source: null });
      await use({ url, data, add, python: (...args) => uv("wequant", ...args) });
      await close();
      rmSync(own, { recursive: true, force: true });
    },
    { scope: "worker", timeout: 120_000 },
  ],
});
test.skip(!rust, "records as wq-service reads them: against the Rust version only (WQ_BACKEND=rust)");
// The refusals of a damaged record, and what the pages ask that is not ported yet: Chrome logs their 422.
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

const records = (page: Page) => page.getByRole("region", { name: "运行记录" });
const rows = (page: Page) => records(page).locator("tbody tr");
const listOf = async (page: Page, app: App) => (await (await page.request.post(`${app.url}api/runs_list`, { data: {} })).json()) as { rows: { id: string }[] };
const rowsById = (list: { rows: { id: string }[] }) => list.rows.map((r) => r.id);
const files = (data: string) => readdirSync(join(data, "runs")).filter((f) => f.endsWith(".wqrun"));

test("the records of the Python version are listed as such, open with their numbers, and are not offered to be run again but anew", async ({ page, app }) => {
  await page.goto(`${app.url}#/backtest`);
  await expect(rows(page)).toHaveCount(2);
  for (const [i, start] of [...STARTS].reverse().entries()) {
    const cells = rows(page).nth(i).locator("td");
    await expect(cells.nth(1)).toContainText(`${NAME}Python 版`);
    await expect(cells.nth(1).getByText("Python 版")).toHaveAttribute("title", "从 Python 版转来的记录");
    await expect(cells.nth(2)).toHaveText(`${start} 至 2024-10-31`);
    await expect(cells.nth(3)).toHaveText(/^[+-]\d+\.\d%$/);
    await expect(cells.nth(6)).toHaveText(/^\d{8}\.\d+$/);
  }
  await expect(records(page)).not.toContainText("读不出来");
  await rows(page).nth(1).click();
  const result = page.getByRole("region", { name: "回测结果" });
  await expect(result.getByRole("heading").first()).toHaveText(`${NAME}Python 版`);
  await expect(result).toContainText(/2024-02-01 至 2024-10-31 · 基准 沪深300 · 数据版本 \d{8}\.\d+ · /);
  await expect(result.locator(".stat").filter({ hasText: "年化收益" }).first().locator(".stat-v")).toHaveText(/^-?\d+\.\d+%$/);
  await page.getByRole("tab", { name: "运行信息" }).click();
  const card = page.getByRole("region", { name: "重跑核对" });
  await expect(card).toContainText("这条记录是从 Python 版转来的，桌面版没有它当时用的数据，所以不能重跑核对；这条记录仍然能看。");
  await expect(card.getByRole("button")).toHaveText(["用这些设置新跑一次"]);
  await page.getByRole("button", { name: "开发者模式" }).click();
  const info = page.getByRole("region", { name: "运行信息", exact: true });
  await expect(info).toContainText("可重跑否（从 Python 版转来的）");
  await expect(info.locator("tr").filter({ hasText: "stamp-2023" })).toBeVisible();
  await page.getByRole("button", { name: "查看报告" }).click();
  await expect(page.locator("pre.report")).toContainText("# Backtest ");
});

test("two records compared: what differs is their range, not the data, which is one version of the Python version's", async ({ page, app }) => {
  await page.goto(`${app.url}#/backtest`);
  for (const i of [0, 1]) await rows(page).nth(i).getByRole("checkbox").click();
  const cmp = page.getByRole("region", { name: "比较" });
  await expect(cmp.getByRole("region", { name: "设置不同" }).locator("tbody tr")).toHaveText(["区间2024-03-01 至 2024-10-312024-02-01 至 2024-10-31"]);
  await expect(cmp.locator("table").first().locator("tbody tr").filter({ hasText: "年化收益" }).first()).toBeVisible();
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
  const [run] = app.add("demo-momentum", "2023-01-03");
  await page.goto(`${app.url}#/backtest?run=${run}`);
  await page.getByRole("tab", { name: "订单" }).click();
  const orders = page.getByRole("region", { name: "订单" });
  const total = Number(/共 (\d+) 单/.exec(await orders.innerText())![1]);
  expect(total).toBeGreaterThan(500); // more than one page
  const pager = orders.getByLabel("订单分页");
  await expect(pager).toHaveText(`第 1–500 条，共 ${total} 条`);
  const first = orders.locator("tbody tr").filter({ hasText: /\d{6}/ }).first();
  await expect(first).toContainText("2023-02-06");
  await expect(first).toContainText(/演示\d+/);
  await expect(first).toContainText("买");
  await expect(first).toContainText("新进入持有名单买入（排第 1 名）");
  await orders.getByRole("button", { name: "下一页" }).click();
  await expect(pager).toHaveText(`第 501–${total} 条，共 ${total} 条`);
  await expect(orders.getByRole("alert")).toHaveCount(0);
  await orders.getByRole("button", { name: "只看被拒" }).click();
  await expect(pager).toHaveText("第 1–1 条，共 1 条");
  const rejected = orders.locator("tbody tr").filter({ hasText: /\d{6}/ });
  await expect(rejected).toHaveCount(1);
  await expect(rejected).toContainText("没成交：涨停买不进");
  await rejected.getByRole("link").click();
  await expect(page).toHaveURL(new RegExp(`#/stock.*run=${run}`));
  await expect(page.getByText(/^叠加了这次回测里这只股票的 [1-9]\d* 笔订单/)).toBeVisible();
  await expect(page.getByText("桌面版还不能做这一步")).toHaveCount(0);
});

test("用到的异常数据: the whole list is read, each use with its day and what it was used for", async ({ page, app }) => {
  const [run] = app.add("demo-momentum", "2023-01-03");
  await page.goto(`${app.url}#/backtest?run=${run}`);
  const risks = page.getByRole("tab", { name: "退市与异常" });
  await expect(risks.getByRole("img", { name: "有提示" })).toBeVisible();
  await risks.click();
  const card = page.getByRole("region", { name: "用到的异常数据" });
  await expect(card).toContainText("1 只股票、1 个数据点");
  await expect(card).toContainText("显示 3 条，共 3 条");
  await expect(card.locator("tbody tr")).toHaveCount(3);
  await expect(card.locator("tbody tr").filter({ hasText: "估值" })).toContainText("2023-07-17");
  await expect(card).not.toContainText("没有读出来");
});

test("某一天: what was held, decided and traded; a target kept by a sell rule without a score or a weight is a target all the same", async ({ page, app }) => {
  // No value for a stock that did not rise, and no selling within ten days: Python itself cannot answer for such a day.
  const kept = (more: object) => JSON.stringify({ factors: [{ name: "三日涨幅", expr: { text: "LN(C - REF(C, 3))" } }], top_n: 5, period: "day", sell: { min_hold_days: 10 }, ...more });
  const card = page.getByTestId("day");
  const decided = card.locator("tr.clickable");
  const cell = (row: ReturnType<Page["locator"]>, n: number) => row.locator("td").nth(n);
  for (const [strategy, weight] of [[kept({}), "20.00%"], [kept({ weighting: "score" }), "—"]] as const) {
    const [run] = app.add(strategy, "2024-09-02");
    await page.goto(`${app.url}#/backtest?run=${run}&day=2024-09-03`);
    await expect(card.getByRole("heading", { level: 2 })).toHaveText("某一天 · 2024-09-03");
    await expect(card).toContainText(/权益 [\d,.]+ 元，现金 [\d,.]+ 元/);
    const held = card.locator("table").first().locator("tbody tr");
    await expect(held.first()).toContainText(/演示\d+/);
    const unscored = decided.filter({ hasText: "001031" });
    await expect(cell(unscored, 1)).toHaveText("入选");
    for (const [n, text] of [[2, "—"], [3, "—"], [4, weight], [6, "继续持有"]] as const) await expect(cell(unscored, n)).toHaveText(text);
    await expect(card).toContainText("点决策表里的代码查看判断链。“—”表示没有分数：不在入选名单里的持仓，存档只保留名次；按卖出规则留着的股票，当天可能算不出分数。");
    await expect(card.getByRole("alert")).toHaveCount(0);
  }
  // Its ten days over, it is sold for want of a score; another for its rank.
  await page.getByTestId("day").getByLabel("某一天").fill("2024-09-16");
  await expect(cell(decided.filter({ hasText: "001031" }), 1)).toHaveText("没有分数");
  await expect(cell(decided.filter({ hasText: "001031" }), 6)).toHaveText("卖出");
  await expect(cell(decided.filter({ hasText: "600020" }), 1)).toHaveText("有分未入选");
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
  await expect(said).toHaveText("已保留：不会被自动清理。"); // it could not be run again before either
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
  await expect(said).toHaveText("已导入回测存档");
  await expect(rows(page)).toHaveCount(2);
  await expect(page).toHaveURL(new RegExp(`run=${newest}`));
  expect(whole.equals(readFileSync(join(app.data, "runs", file)))).toBe(true);
  await choose.setInputFiles({ name: file, mimeType: "application/octet-stream", buffer: whole });
  await expect(said).toHaveText("这里已经有这条记录了，没有改动");
});

test("a file the Python version exported is refused as such, not as damaged", async ({ page, app }) => {
  const [id] = app.add("demo-momentum", "2024-04-01");
  const file = join(app.data, "..", "python.wqrun");
  app.python("runs", "export", id!, "--path", file);
  await page.goto(`${app.url}#/backtest`);
  await records(page).locator('input[type=file][accept=".wqrun"]').setInputFiles(file);
  const alert = records(page).getByRole("alert");
  await expect(alert).toContainText("没有导入这看起来是 Python 版导出的回测记录，桌面版不能直接导入");
  await expect(alert).not.toContainText("请求不合法");
  await expect(rows(page)).toHaveCount(3);
});

test("存储: over the limit it is said by how much and what will go, at once when the limit is lowered; and when what is kept or does not read stays over it", async ({ page, app }) => {
  const [newest, older] = rowsById(await listOf(page, app));
  const bytes = (id: string) => statSync(join(app.data, "runs", `${id}.wqrun`)).size;
  const total = bytes(newest!) + bytes(older!);
  await page.goto(`${app.url}#/data`);
  const card = page.getByRole("region", { name: "存储", exact: true });
  const over = card.getByRole("note", { name: "回测存档的清理" });
  const limit = async (n: number) => {
    await card.getByLabel("回测存档上限").fill(String(n / 2 ** 30));
    await card.getByLabel("回测存档上限").press("Enter");
  };
  await expect(card).toContainText("回测存档上限");
  await expect(card.locator(".swatch").first()).toBeVisible();
  await expect(over).toHaveCount(0);
  await limit(total - 10 * 1024);
  await expect(over).toHaveText("回测存档超过上限 10 KB，下次保存回测时会从最旧的删起，保留的不删。");
  expect(files(app.data)).toHaveLength(2);
  // The older one goes, and the newer one, kept, is over the limit by itself.
  await page.request.post(`${app.url}api/runs_pin`, { data: { id: newest, pinned: true } });
  await limit(bytes(newest!) - 20 * 1024);
  await expect(over).toHaveText(/^回测存档超过上限 \d+ KB，下次保存回测时会从最旧的删起。保留的和读不出来的不会自动删，删完其他的还会超过；可以提高上限、取消几条保留，或者删掉坏了的记录。$/);
  await card.getByRole("button", { name: /^清理可清理的部分/ }).click();
  await expect(card.getByRole("status")).toContainText("1 个回测存档");
  await expect(over).toHaveText("回测存档超过上限 20 KB。剩下的都是保留的和读不出来的，不会自动删；可以提高上限、取消几条保留，或者删掉坏了的记录。");
  expect(files(app.data)).toEqual([`${newest}.wqrun`]);
});

test("settings that do not read: no record is cleaned up, said beside 保留 and in 存储, until the user sets the limit, the one it reads as too", async ({ page, app }) => {
  const settings = join(app.data, "settings.json");
  const [newest, older] = rowsById(await listOf(page, app));
  const usage = async () => (await (await page.request.post(`${app.url}api/storage_usage`, { data: {} })).json()) as { runs_kept?: string; free_runs: number };
  await page.goto(`${app.url}#/backtest`);
  await expect(rows(page)).toHaveCount(2);
  const note = page.getByRole("note", { name: "回测存档的清理" });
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
  const limit = card.getByLabel("回测存档上限");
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
  const damage = (data: string) => {
    const at = (name: string) => join(data, "runs", `${name}.wqrun`);
    const [first] = files(data);
    const whole = readFileSync(join(data, "runs", first!));
    const id = first!.replace(".wqrun", "");
    const newer = Buffer.from(whole);
    newer.writeUInt16LE(2, 8); // the format's number
    writeFileSync(at("1".repeat(16)), whole.subarray(0, 5000));
    writeFileSync(at("2".repeat(16)), newer);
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
    await expect(items.nth(0)).toHaveText(new RegExp(`^\\d{4}-\\d\\d-\\d\\d \\d\\d:\\d\\d(:\\d\\d)? 存的 · 5 KB · 1{16}\\.wqrun回测记录文件 .* 坏了，读不出来`));
    await expect(items.nth(1)).toContainText(`${size} · ${"2".repeat(16)}.wqrun这条回测记录是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看`);
    await expect(items.nth(2)).toContainText(`${size} · ${copy}文件名 “${copy}” 和里面的回测记录对不上`);
    // Only the damaged one can be deleted here; asked first, with why.
    await expect(block.getByRole("button")).toHaveText(["删除"]);
    let asked = "";
    page.once("dialog", (d) => ((asked = d.message()), void d.accept()));
    await items.nth(0).getByRole("button", { name: "删除" }).click();
    await expect(records(page).getByRole("status")).toHaveText("已删除");
    expect(asked).toMatch(/^删除 \d{4}-\d\d-\d\d \d\d:\d\d(:\d\d)? 存的这条回测记录？回测记录文件 .* 坏了，读不出来.*。删除后不能恢复。$/);
    await expect(block.locator("summary")).toHaveText("有 2 条记录读不出来");
    expect(files(app.data)).not.toContain(`${"1".repeat(16)}.wqrun`);
    await page.goto(`${app.url}#/backtest?run=${"2".repeat(16)}`);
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

  test("one with a number the app cannot hold is listed, and opened says that it is not damaged and where it can be seen", async ({ page, app }) => {
    // 2**63, the first integer beyond 64 bits: JSON.stringify would round it.
    const [id] = app.add('{"factors": [{"expr": ["DIV", "adj_close", ["REF", "adj_close", 20]], "name": "动量"}], "top_n": 9223372036854775808}', "2024-09-02");
    await page.goto(`${app.url}#/backtest`);
    await expect(rows(page)).toHaveCount(3);
    await expect(records(page)).not.toContainText("读不出来");
    await page.goto(`${app.url}#/backtest?run=${id}`);
    const alert = page.getByRole("alert").filter({ hasText: "这条回测记录打不开" });
    await expect(alert).toContainText("这次回测的设置里有一个数太大，桌面版打不开；记录没有坏，可以用 Python 版（wequant）看");
  });

  test("with no other record, no page says that nothing was run yet", async ({ page, app }) => {
    damage(app.data);
    for (const f of files(app.data)) if (!/^([12])\1{15}\.wqrun$/.test(f)) rmSync(join(app.data, "runs", f));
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
