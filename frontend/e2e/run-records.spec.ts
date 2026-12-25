// The result of a run (回测), where flows.spec.ts does not go: its orders do not read, or the data it was made with is
// gone, which the desktop app keeps for a few days only. The runs are real ones; what is wrong with them is posed.
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { replay } from "./replayJobs";

test.skip(!withApi, "needs the API");
test.use({ allowConsole: [/status of 500/] });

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
