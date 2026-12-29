// The runs (回测), where flows.spec.ts does not go: orders that do not read, a run whose data is gone, which the desktop
// app keeps for a few days only, and what the app alone says of a record. The runs are real ones; what is wrong with them
// is posed. runs-rust.spec.ts has the app's own answers.
import type { APIRequestContext, Page } from "@playwright/test";
import { asApp, asPython } from "./backend";
import { expect, rust, test, withApi } from "./fixtures";
import { replay } from "./replayJobs";

test.skip(!withApi, "needs the API");
test.use({ allowConsole: [/status of (404|500)/] });

const ask = async <T>(request: APIRequestContext, op: string, data: object) => (await (await request.post(`api/${op}`, { data })).json()) as T;

/** A strategy of the test's own, saved or not, and a run of it. */
async function runOf(request: APIRequestContext, top: number, save: boolean, settings: object = {}) {
  const { rows } = await ask<{ rows: { strategy: { top_n: number } }[] }>(request, "strategy_templates", {});
  const strategy = { ...rows.find((t) => "top_n" in t.strategy)!.strategy, top_n: top };
  const name = `回测记录 ${top}`;
  const saved = save ? await ask<{ id: string }>(request, "strategy_save", { strategy, name }) : null;
  const { id: job } = await ask<{ id: number }>(request, "jobs_start", { kind: "backtest", request: { ...(saved ? { saved: { id: saved.id } } : { strategy }), save: true, ...settings } });
  await expect.poll(async () => (await ask<{ state: string }>(request, "jobs_show", { id: job })).state, { timeout: 90_000 }).toBe("succeeded");
  return { run: (await ask<{ run_id: string }>(request, "jobs_result", { id: job })).run_id, saved: saved?.id ?? null, name };
}

/** runs_show's real answer with these fields changed. */
const shown = (page: Page, fields: object) =>
  page.route("**/api/runs_show", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...(await res.json()), ...fields } });
  });

test("订单 that do not read: said, with neither 正在读取… nor an empty table; when it is a later page, the one before can be gone back to", async ({ page, request }) => {
  const { run } = await runOf(request, 3, false);
  await shown(page, { orders: { total: 700, filled: 700, partial: 0, rejected: 0, rejected_by_reason: {}, forced: {} } });
  let failsFrom = 0;
  await page.route("**/api/runs_orders", async (route) => {
    const { offset } = route.request().postDataJSON() as { offset: number };
    if (offset >= failsFrom) return route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } });
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...(await res.json()), total: 700 } });
  });
  await page.goto(`#/backtest?run=${run}`);
  await page.getByRole("tab", { name: "订单" }).click();
  const orders = page.getByRole("region", { name: "订单" });
  await expect(orders.getByRole("alert")).toBeVisible();
  await expect(orders).toContainText("共 700 单");
  await expect(orders).not.toContainText("正在读取…");
  await expect(orders).not.toContainText("成交日");
  await expect(orders.getByRole("button", { name: /一页$/ })).toHaveCount(0);
  failsFrom = 500;
  await page.reload();
  await page.getByRole("tab", { name: "订单" }).click();
  const pager = orders.getByLabel("订单分页");
  await expect(pager).toHaveText("第 1–500 条，共 700 条");
  await expect(orders).toContainText("成交日");
  await orders.getByRole("button", { name: "下一页" }).click();
  await expect(orders.getByRole("alert")).toBeVisible();
  await expect(pager).toHaveText("");
  await expect(orders).not.toContainText("成交日");
  await orders.getByRole("button", { name: "上一页" }).click();
  await expect(pager).toHaveText("第 1–500 条，共 700 条");
  await expect(orders.getByRole("alert")).toHaveCount(0);
});

test("a run whose data is gone cannot be checked: 运行信息 says so and offers a new run, made with the very same settings", async ({ page, request }) => {
  const settings = { start: "2024-02-01", end: "2024-10-31", cash: 345_678, benchmark: "000300.SH", execution: { price: "close", commission_rate: 0.0004, min_commission: 1, slippage_bps: 7, delisting: "hold" }, data: { anomalies: "exclude_day" } };
  await shown(page, { rerunnable: false });
  for (const save of [true, false]) {
    const { run, saved } = await runOf(request, save ? 4 : 6, save, settings);
    await page.goto(`#/backtest?run=${run}&day=2024-03-01`);
    await page.getByRole("tab", { name: "运行信息" }).click();
    const card = page.getByRole("region", { name: "重跑核对" });
    await expect(card).toContainText("当时用的那份数据已经清掉了，不能再核对；这条记录仍然能看。");
    await expect(card.getByRole("button")).toHaveText(["用这些设置新跑一次"]);
    await card.getByRole("button").click();
    // Its data is there after all: a run made with the same of everything is the same run.
    await expect(page).toHaveURL(new RegExp(`#/backtest\\?${saved ? `use=${saved}&` : ""}run=${run}$`), { timeout: 90_000 });
  }
});

test("a new run with a run's settings is of the strategy as it was then, though a second version of it was saved since", async ({ page, request }) => {
  await shown(page, { rerunnable: false });
  // With its dates, as the page asks for a run: without them the same run has another id.
  const { run, saved } = await runOf(request, 9, true, { start: "2024-02-01", end: "2024-10-31" });
  const { strategy } = await ask<{ strategy: object }>(request, "strategy_show", { id: saved });
  expect(await ask(request, "strategy_save", { id: saved, strategy: { ...strategy, top_n: 10 } })).toMatchObject({ id: saved, n: 2 });
  await page.goto(`#/backtest?run=${run}`);
  await expect(page.getByText("这次回测之后策略改过，结果按回测时的策略。")).toBeVisible();
  await page.getByRole("tab", { name: "运行信息" }).click();
  await page.getByRole("button", { name: "用这些设置新跑一次" }).click();
  // The first version's run is the one there was; the second's would be another.
  await expect(page).toHaveURL(/use=/, { timeout: 90_000 });
  await expect(page).toHaveURL(new RegExp(`#/backtest\\?use=${saved}&run=${run}$`));
});

test("a new run with a run's settings is brought into view while it goes on, by the strategy's name; refused, the reason is said beside the button", async ({ page, request }) => {
  await shown(page, { rerunnable: false });
  const saved = await runOf(request, 7, true);
  const unsaved = await runOf(request, 8, false);
  const running = page.getByRole("region", { name: "正在回测" });
  const again = page.getByRole("button", { name: "用这些设置新跑一次" });
  const open = async (run: string) => {
    await page.goto("about:blank");
    await page.goto(`#/backtest?run=${run}`);
    await page.getByRole("tab", { name: "运行信息" }).click();
  };
  const asked = await replay(page, [], ({ kind, request: of }) => ({ id: 900 + asked.started.length, kind, request: of }));
  for (const { run, name } of [saved, { ...unsaved, name: "未保存的策略" }]) {
    await open(run);
    await again.click();
    await expect(running).toContainText(`正在回测：${name}`);
    await expect(running).toBeInViewport();
    await running.getByRole("button", { name: "取消" }).click();
    await expect(running).toContainText(`已取消：${name}`);
  }
  await page.route("**/api/jobs_start", (r) => r.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } }));
  await open(saved.run);
  await again.click();
  await expect(page.getByRole("region", { name: "重跑核对" }).getByRole("alert")).toBeVisible();
});

/** runs_list's real answer with this done to it. */
const listed = (page: Page, change: (list: { rows: { id: string }[] }) => object) =>
  page.route("**/api/runs_list", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: change(await res.json()) });
  });

test("a record by old rules is marked so, in the list and over its result, and 运行信息 says that this is no fault; one of the Python version's is that first", async ({ page, request }) => {
  await asApp(page);
  const { run } = await runOf(request, 11, false);
  const row = page.getByRole("region", { name: "运行记录" }).locator("tbody tr[aria-selected=true] td");
  const heading = page.getByRole("region", { name: "回测结果" }).getByRole("heading").first();
  const card = page.getByRole("region", { name: "重跑核对" });
  for (const { fields, marks, why, short } of [
    { fields: { outdated: true }, marks: "按旧规则算的", why: "这次回测之后，WeQuant 的算法改过了，重跑的结果会和原来的不同，这不是出错，所以不再核对；", short: "否（之后算法改过）" },
    { fields: { outdated: true, from_python: true }, marks: "Python 版按旧规则算的", why: "这条记录是从 Python 版转来的，", short: "否（从 Python 版转来的）" },
  ]) {
    await page.unrouteAll();
    await asApp(page);
    await shown(page, { rerunnable: false, ...fields });
    await listed(page, (list) => ({ ...list, rows: list.rows.map((r) => (r.id === run ? { ...r, rerunnable: false, ...fields } : r)) }));
    await page.goto("about:blank");
    await page.goto(`#/backtest?run=${run}`);
    await expect(heading).toHaveText(`未保存的策略${marks}`);
    await expect(row.nth(1)).toHaveText(`未保存的策略${marks}当前显示`);
    await expect(row.nth(1).getByText("按旧规则算的")).toHaveAttribute("title", "这次回测之后算法改过：和新的回测比较时，差别可能来自算法");
    await page.getByRole("tab", { name: "运行信息" }).click();
    await expect(card).toContainText(why);
    await expect(card.getByRole("button")).toHaveText(["用这些设置新跑一次"]);
    await page.getByRole("button", { name: "开发者模式" }).click();
    await expect(page.getByRole("region", { name: "运行信息", exact: true })).toContainText(`可重跑${short}`);
    await page.getByRole("button", { name: "开发者模式：开" }).click();
  }
});

test("a run without the name of its data version: deleted in the Python version, only not known in the app", async ({ page, request }) => {
  const { run } = await runOf(request, 12, false);
  const row = page.getByRole("region", { name: "运行记录" }).locator("tbody tr[aria-selected=true] td");
  const result = page.getByRole("region", { name: "回测结果" });
  const nameless = async () => {
    await shown(page, { data_version_name: null });
    await listed(page, (list) => ({ ...list, rows: list.rows.map((r) => ({ ...r, data_version_name: null })) }));
  };
  await asPython(page);
  await nameless();
  await page.goto(`#/backtest?run=${run}`);
  await expect(row.nth(6)).toHaveText("数据版本已清理");
  await expect(result).toContainText("· 数据版本 已清理 ·");
  await page.unrouteAll();
  await asApp(page);
  await nameless();
  await page.reload();
  await expect(row.nth(6)).toHaveText("不知道");
  await expect(result).toContainText("· 数据版本 不知道 ·");
});

test("compare: two runs alike in settings and strategy differ in the data they read and in the rules they are by, and are then not said to be alike", async ({ page, request }) => {
  await asApp(page);
  const settings = { start: "2024-02-01", end: "2024-10-31" };
  const [a, b] = [await runOf(request, 13, false, settings), await runOf(request, 13, false, { ...settings, cash: 2_000_000 })];
  let fields: object = {};
  await page.route("**/api/runs_show", async (route) => {
    const res = await route.fetch();
    const run = (await res.json()) as { id: string };
    await route.fulfill({ response: res, json: { ...run, cash: 1_000_000, ...(run.id === a.run ? fields : {}) } });
  });
  const cmp = page.getByRole("region", { name: "比较" });
  const alike = cmp.getByText("两次的设置和策略都一样");
  await page.goto(`#/backtest?run=${a.run}&cmp=${a.run},${b.run}`);
  await expect(alike).toBeVisible();
  fields = { from_python: true, outdated: true, rerunnable: false };
  await page.reload();
  await expect(cmp.getByRole("region", { name: "设置不同" }).locator("tbody tr")).toHaveText([/^数据版本Python 版的 (\S+)\1$/, "算法旧规则新规则"]);
  await expect(alike).toHaveCount(0);
});

test("records that do not read are listed by size and file, with the day only where it is known; no strategy is then said never to have been run", async ({ page }) => {
  const id = "0123456789abcdef";
  const unreadable = [
    { file: `${id}.wqrun`, id, code: "hash_mismatch", bytes: 3_400_000, modified_at: null, hint: "磁盘读不出这个文件" },
    { file: "一个很长很长的文件名-一个很长很长的文件名-一个很长很长的文件名-一个很长很长的文件名.wqrun", id: null, code: "bad_name", bytes: 900, modified_at: "2026-01-05T03:00:00+00:00", hint: "文件名和里面的回测记录对不上" },
  ];
  await listed(page, () => ({ total: 0, offset: 0, limit: 500, rows: [], unreadable }));
  await page.setViewportSize({ width: 420, height: 800 });
  await page.goto("#/backtest");
  const records = page.getByRole("region", { name: "运行记录" });
  await expect(records.locator("summary")).toHaveText("有 2 条记录读不出来");
  await records.locator("summary").click();
  const items = records.getByRole("listitem");
  await expect(items.nth(0)).toHaveText(`3.2 MB · ${id}.wqrun磁盘读不出这个文件`);
  await expect(items.nth(1)).toHaveText(/^2026-01-05 \d\d:00 存的 · 1 KB · 一个很长.*\.wqrun文件名和里面的回测记录对不上$/);
  await expect(records).not.toContainText("还没有回测过");
  // Nothing of a long name is cut off in a narrow window.
  expect(await records.locator("details").evaluate((x) => [x, ...x.querySelectorAll("*")].every((y) => y.scrollWidth <= y.clientWidth + 1 || getComputedStyle(y).display === "inline"))).toBe(true);
});

test("of the records that do not read only a damaged one known by its id can be deleted; asked with its file's name where the day is not known", async ({ page }) => {
  const id = "0123456789abcdef";
  const codes = ["saved_by_newer", "bad_name", "no_access", "file_in_use", "hash_mismatch", "a_later_code"];
  let unreadable: object[] = [
    ...codes.map((code) => ({ file: `${code}.wqrun`, id, code, bytes: 900, modified_at: null, hint: `〔${code}〕` })),
    { file: "no-id.wqrun", id: null, code: "bad_file", bytes: 900, modified_at: null, hint: "坏了" },
    { file: `${id}.wqrun`, id, code: "bad_file", bytes: 900, modified_at: null, hint: "这个文件坏了" },
  ];
  await listed(page, (list) => ({ ...list, unreadable }));
  const deleted: unknown[] = [];
  await page.route("**/api/runs_delete", async (route) => {
    deleted.push(route.request().postDataJSON());
    unreadable = unreadable.slice(0, -1);
    await route.fulfill({ json: { id, bytes: 900 } });
  });
  await page.goto("#/backtest");
  const block = page.getByRole("region", { name: "运行记录" }).locator("details");
  await block.locator("summary").click();
  await expect(block.getByRole("listitem")).toHaveCount(8);
  const button = block.getByRole("button", { name: "删除" });
  await expect(button).toHaveCount(1);
  await expect(block.getByRole("listitem").last().getByRole("button")).toHaveCount(1);
  const asked: string[] = [];
  page.once("dialog", (d) => (asked.push(d.message()), void d.dismiss()));
  await button.click();
  await expect.poll(() => asked).toEqual([`删除回测记录 ${id}.wqrun？这个文件坏了。删除后不能恢复。`]);
  expect(deleted).toEqual([]);
  page.once("dialog", (d) => void d.accept());
  await button.click();
  await expect(block.locator("summary")).toHaveText("有 7 条记录读不出来");
  expect(deleted).toEqual([{ id }]);
  await expect(button).toHaveCount(0);
});

test("保留 in the app keeps the record and not its data, which is said where it could be run again; a refusal is said as one, and the list is read again", async ({ page, request }) => {
  const { run } = await runOf(request, 14, false);
  const list = page.getByRole("region", { name: "运行记录" });
  const row = list.locator("tbody tr[aria-selected=true]");
  let pinned = false;
  const pose = async () => {
    await listed(page, (l) => ({ ...l, rows: l.rows.map((r) => ({ ...r, rerunnable: true, pinned: pinned && r.id === run })) }));
    await page.route("**/api/runs_pin", async (route) => {
      ({ pinned } = route.request().postDataJSON() as { pinned: boolean });
      await route.fulfill({ json: { runs_limit_gb: 2, keep_versions: null, version_in_use: null, pinned_versions: [], pinned_runs: [], problems: [] } });
    });
  };
  await pose();
  await page.goto(`#/backtest?run=${run}`);
  if (!rust) {
    await row.getByRole("button", { name: "保留" }).click();
    await expect(list.getByRole("status")).toHaveText("已保留");
  }
  await page.unrouteAll();
  pinned = false;
  await asApp(page);
  await pose();
  // The folder is counted, which can take a while, only when the settings have something wrong.
  const counted: string[] = [];
  page.on("request", (r) => r.url().endsWith("/api/storage_usage") && counted.push(r.url()));
  await page.reload();
  await row.getByRole("button", { name: "保留" }).click();
  await expect(list.getByRole("status")).toHaveText("已保留：不会被自动清理。它用的数据版本以后清掉了，仍然能看，不能重跑核对。");
  await row.getByRole("button", { name: "已保留" }).click();
  await expect(list.getByRole("status")).toHaveText("已取消保留");
  expect(counted).toEqual([]);
  // Deleted in another window meanwhile: said, without the words of what was done before, and it is not listed any more.
  await page.unroute("**/api/runs_list");
  await listed(page, (l) => ({ ...l, rows: l.rows.filter((r) => r.id !== run) }));
  await page.route("**/api/runs_export", (route) => route.fulfill({ status: 404, json: { name: "NOT_FOUND", exit: 3, message: "no archived run", detail: [{ code: "unknown_run", message: "no archived run", loc: ["id"], path: null, position: null, hint: null }], complete: true } }));
  await row.getByRole("button", { name: "导出" }).click();
  await expect(list.getByRole("alert")).toContainText("没有导出");
  await expect(list.getByRole("alert")).toContainText("运行记录里没有这个编号");
  await expect(list.getByRole("status")).toHaveCount(0);
  await expect(row).toHaveCount(0);
});
