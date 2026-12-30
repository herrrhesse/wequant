// 今日, 个股, 关于 and the header's settings: every button and state, beyond the flows in flows.spec.ts. Each page's
// reads are held (正在读取…, never shown as empty), fail (said where their result would be, never 正在读取… for
// good) and come back empty (what to do next). Synthetic values only where a route stands in for the backend (D20).
import type { APIRequestContext, Page, Route } from "@playwright/test";
import { asPython } from "./backend";
import { expect, test } from "./fixtures";


const STAMP = Date.now();
const spec = {
  pool: { index: "000300.SH", exclude_st: true },
  filters: [{ name: "20 日平均成交额大于 0.3亿元", expr: ["GT", ["MA", "amount", 20], 30000000] }],
  factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }],
  top_n: 5,
  backups: 2,
};

async function save(request: APIRequestContext, name: string, changes: Record<string, unknown> = {}): Promise<string> {
  return ((await (await request.post("api/strategy_save", { data: { strategy: { ...spec, ...changes }, name } })).json()) as { id: string }).id;
}

async function backtest(request: APIRequestContext, id: string, extra: Record<string, unknown> = {}): Promise<string> {
  const job = (await (await request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id }, save: true, ...extra } } })).json()) as { id: number };
  await expect.poll(async () => ((await (await request.post("api/jobs_show", { data: { id: job.id } })).json()) as { state: string }).state, { timeout: 90_000 }).toBe("succeeded");
  return ((await (await request.post("api/jobs_result", { data: { id: job.id } })).json()) as { run_id: string }).run_id;
}

/** The backend failing an operation, as an ErrorBody of status 500. */
const fail = (route: Route) => route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } });

/** Hold an operation's answers until the returned function is called. */
async function hold(page: Page, op: string): Promise<() => void> {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route(`**/api/${op}`, async (route) => {
    await gate;
    await route.fallback();
  });
  return release;
}

/** Follow these strategies on 今日 (kept in this browser, as the switch on the strategy page keeps them). */
const follow = (page: Page, ids: string[]) => page.addInitScript((v) => localStorage.setItem("wequant.follow", v), JSON.stringify(ids));

const region = (page: Page, name: string) => page.getByRole("region", { name, exact: true });

test.describe("今日", () => {
  test.use({ allowConsole: [/status of 500/] });
  // 最近的回测 has one, whichever tests ran before.
  test.beforeAll(async ({ request }) => {
    const runs = (await (await request.post("api/runs_list", { data: { limit: 1 } })).json()) as { total: number };
    if (runs.total === 0) await backtest(request, await save(request, `今日-运行-${STAMP}`), { start: "2024-03-01", end: "2024-05-31" });
  });

  test("今日 while its reads are pending: each block says 正在读取…, none says it is empty or failed; once read, each shows", async ({ page, request }) => {
    const id = await save(request, `今日-读取-${STAMP}`);
    await follow(page, [id]);
    const releases = [await hold(page, "runs_list"), await hold(page, "strategy_list"), await hold(page, "data_index_bars"), await hold(page, "screen")];
    await page.goto("#/");
    await expect(region(page, "最近的回测")).toBeVisible();
    await expect(region(page, "我关注的策略")).toBeVisible();
    await page.waitForTimeout(500);
    for (const name of ["最近的回测", "我关注的策略", "指数行情"]) await expect(region(page, name).getByText("正在读取…"), name).toBeVisible();
    await expect(page.getByText(/还没有回测过|还没有关注的策略/)).toHaveCount(0);
    await expect(page.getByRole("alert")).toHaveCount(0);
    for (const release of releases) release();
    await expect(region(page, "最近的回测").locator("a.line").first()).toBeVisible();
    await expect(region(page, `今日-读取-${STAMP}`).locator("a.line").first()).toBeVisible();
    await expect(region(page, "指数行情").locator(".index-row").first()).toBeVisible();
    // With a list to show, its day and how to add one.
    await expect(region(page, "我关注的策略").locator(".card-head")).toContainText("收盘算");
    await expect(page.getByText("正在读取…")).toHaveCount(0);
  });

  test("今日: each block's failed read is said in that block, the others still show (最近的回测 also needs the strategies' names; a failed read of the data problems waiting is said, not taken for none)", async ({ page, request }) => {
    await asPython(page); // the App asks for no data problems
    const id = await save(request, `今日-失败-${STAMP}`);
    await follow(page, [id]);
    const card = region(page, `今日-失败-${STAMP}`);
    const cases: [string, string[], string[]][] = [
      // operation failing, the blocks that say so, blocks that still show their content
      ["runs_list", ["最近的回测"], ["我关注的策略", "指数行情"]],
      ["strategy_list", ["我关注的策略", "最近的回测"], ["指数行情"]],
      ["data_index_bars", ["指数行情"], ["最近的回测", "我关注的策略"]],
      ["data_resolve_list", ["待处理的数据问题"], ["最近的回测", "我关注的策略", "指数行情"]],
    ];
    for (const [op, said, shown] of cases) {
      await page.route(`**/api/${op}`, fail);
      await page.goto("#/");
      await page.reload();
      for (const name of said) await expect(region(page, name).getByRole("alert"), `${op}: ${name}`).toBeVisible();
      for (const name of shown) {
        await expect(region(page, name).getByRole("alert"), `${op}: ${name}`).toHaveCount(0);
        await expect(region(page, name).locator("a.line, .index-row").first(), `${op}: ${name}`).toBeVisible();
      }
      await expect(page.getByText("正在读取…")).toHaveCount(0);
      await page.unroute(`**/api/${op}`);
    }
    // A followed strategy whose picks fail: said in its own card, under its name.
    await page.route("**/api/screen", fail);
    await page.goto("#/");
    await page.reload();
    await expect(card.getByRole("alert")).toBeVisible();
    await expect(card.getByRole("link", { name: `今日-失败-${STAMP}` })).toBeVisible();
    await expect(card.getByText("正在读取…")).toHaveCount(0);
  });

  test("今日 empty: no followed strategy says how to follow one (no list day above it) and 去策略页 goes there; no quotes for either index names both; with nothing waiting no data-problem block; every block hidden says how to bring them back, and 完成 closes the choice", async ({ page }) => {
    await asPython(page);
    await page.route("**/api/data_index_bars", async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, json: { ...(await res.json()), rows: [] } });
    });
    await page.goto("#/");
    const followed = region(page, "我关注的策略");
    await expect(followed.locator(".empty")).toContainText("还没有关注的策略");
    await expect(followed.locator(".card-head")).not.toContainText("收盘算");
    await expect(region(page, "最近的回测").locator("a.line").first()).toBeVisible();
    await expect(region(page, "指数行情")).toContainText("本地数据里没有 沪深 300、中证 500 的行情");
    await expect(region(page, "指数行情").locator(".index-row")).toHaveCount(0);
    await expect(region(page, "待处理的数据问题")).toHaveCount(0);
    // Hiding the three blocks: the data problems' block only shows with some waiting, so the page is all hidden.
    await page.getByRole("button", { name: "自定义" }).click();
    const choose = page.getByRole("dialog", { name: "自定义今日页" });
    for (const name of ["我关注的策略", "最近的回测", "指数行情"]) await choose.getByLabel(name).uncheck();
    await expect(choose.getByLabel("待处理的数据问题")).toBeChecked();
    await expect(page.getByText("今日页的几块都已隐藏")).toBeVisible();
    await choose.getByRole("button", { name: "完成" }).click();
    await expect(choose).toHaveCount(0);
    await expect(page.getByRole("button", { name: "自定义" })).toHaveAttribute("aria-expanded", "false");
    await page.getByRole("button", { name: "自定义" }).click();
    await choose.getByLabel("我关注的策略").check();
    await expect(page.getByText("今日页的几块都已隐藏")).toHaveCount(0);
    await choose.getByRole("button", { name: "完成" }).click();
    await followed.getByRole("link", { name: "去策略页" }).click();
    await expect(page).toHaveURL(/#\/strategy$/);
  });

  type Told = { date: string; rows: { code: string; role: string }[]; holdings: { rebalance_day: boolean; rows: { code: string; action: string; cause: string | null }[] } };
  const told = async (request: APIRequestContext, id: string) => (await (await request.post("api/screen", { data: { saved: { id }, simulate: { start: null } } })).json()) as Told;
  const TITLE = /要做什么$/;
  const codes = (page: Page, name: string, kind: string) => region(page, name).getByRole("group", { name: TITLE }).getByRole("group", { name: kind, exact: true }).locator("a.line");

  test("今日 下一个交易日要做什么: on a rebalance day what is sold and why, what is bought and the rest kept; on another day only what the rules sell; said to be simulated", async ({ page, request }) => {
    const [daily, ruled, idle] = [`今日-每天-${STAMP}`, `今日-规则-${STAMP}`, `今日-不动-${STAMP}`];
    const week = { period: "week" }; // its last day is in the middle of one
    const ids = [await save(request, daily, { period: "day", top_n: 15 }), await save(request, ruled, { ...week, sell: { max_hold_days: 3 } }), await save(request, idle, week)];
    await follow(page, ids);
    const [a, b, c] = [await told(request, ids[0]!), await told(request, ids[1]!), await told(request, ids[2]!)];
    // What the made-up market has to give for the test to say something.
    expect([a.holdings.rebalance_day, b.holdings.rebalance_day, c.holdings.rebalance_day]).toEqual([true, false, false]);
    const n = (t: Told, action: string) => t.holdings.rows.filter((x) => x.action === action).length;
    expect([n(a, "sell") > 0, n(a, "keep") > 0, n(b, "sell") > 0, n(c, "sell")]).toEqual([true, true, true, 0]);
    await page.goto("#/");
    const held = a.holdings.rows.map((x) => x.code);
    const sells = a.holdings.rows.filter((x) => x.action === "sell").map((x) => x.code);
    const buys = a.rows.filter((x) => x.role === "target" && !held.includes(x.code)).map((x) => x.code);
    const plan = (name: string) => region(page, name).getByRole("group", { name: TITLE });
    await expect(plan(daily).getByText("调仓日", { exact: true })).toBeVisible();
    await expect(plan(daily)).toContainText("按模拟持仓");
    await expect(plan(daily)).toContainText("不是你的实际持仓");
    const shown = async (name: string, kind: string) => (await codes(page, name, kind).locator(".stock-ref").allInnerTexts()).map((t) => /\d{6}\.\w\w/.exec(t)![0]);
    expect(await shown(daily, "卖出")).toEqual(sells);
    expect(await shown(daily, "买入")).toEqual(buys);
    await expect(codes(page, daily, "卖出").first()).toContainText("调仓时不再入选");
    await plan(daily).getByRole("button", { name: `继续持有 ${held.length - sells.length} 只` }).click();
    await expect(codes(page, daily, "继续持有")).toHaveCount(Math.min(10, held.length - sells.length));
    // Not a rebalance day: nothing is bought, whatever the picks are, and only the rule sells.
    await expect(plan(ruled).getByRole("status")).toHaveText(`卖出 ${n(b, "sell")} 只`);
    await expect(codes(page, ruled, "卖出").first()).toContainText("已持有");
    await expect(codes(page, ruled, "买入")).toHaveCount(0);
    await expect(plan(idle).getByText("不是调仓日", { exact: true })).toBeVisible();
    await expect(plan(idle).getByRole("status")).toHaveText(/^不用买卖/);
    await expect(plan(idle)).toContainText("下一个调仓日是");
    const reference = "不是调仓日，这份名单只供参考";
    await expect(region(page, idle).getByText(reference)).toBeVisible();
    await expect(region(page, daily).getByText(reference)).toHaveCount(0);
  });

  test("今日 下一个交易日要做什么: the picks stand before it is worked out; one that fails is said in its own card, over its picks; a day that is not the latest is named", async ({ page, request }) => {
    const [good, bad] = [`今日-算得出-${STAMP}`, `今日-算不出-${STAMP}`];
    const ids = [await save(request, good), await save(request, bad)];
    await follow(page, ids);
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    await page.route("**/api/screen", async (route) => {
      const asked = route.request().postDataJSON() as { saved: { id: string }; simulate?: object };
      if (!asked.simulate) return route.fallback();
      await gate;
      return asked.saved.id === ids[1] ? fail(route) : route.fallback();
    });
    await page.route("**/api/data_status", async (route) => route.fulfill({ json: { ...(await (await route.fetch()).json()), update_due: true } }));
    await page.goto("#/");
    for (const name of [good, bad]) {
      await expect(region(page, name).locator("a.line").first()).toBeVisible();
      await expect(region(page, name).getByText("正在算要买卖哪些…")).toBeVisible();
    }
    await expect(page.getByRole("note", { name: "我关注的策略" })).toContainText("不是最新的");
    release();
    await expect(region(page, good).getByRole("group", { name: TITLE })).toBeVisible();
    await expect(region(page, good).getByRole("alert")).toHaveCount(0);
    await expect(region(page, bad).getByRole("alert")).toBeVisible();
    await expect(region(page, bad).locator("a.line").first()).toBeVisible();
    await expect(page.getByText("正在算要买卖哪些…")).toHaveCount(0);
  });

  test("今日 on the Python version, which does not say whether a day is a rebalance day: the picks alone, and no simulation is asked for", async ({ page, request }) => {
    await asPython(page);
    const name = `今日-网页版-${STAMP}`;
    await follow(page, [await save(request, name)]);
    const simulated: boolean[] = [];
    page.on("request", (r) => void (r.url().endsWith("/api/screen") && simulated.push("simulate" in (r.postDataJSON() as object))));
    await page.goto("#/");
    await expect(region(page, name).locator("a.line").first()).toBeVisible();
    await page.waitForLoadState("networkidle");
    await expect(region(page, name)).not.toContainText("要做什么");
    expect(simulated).toEqual([false]);
  });

  test("今日 data problems waiting: the block counts them, names each by its kind, and each row and 去数据页处理 open the data page there; 自定义 hides it", async ({ page }) => {
    await asPython(page);
    // Whole Resolution rows: the data page the links open shows them too.
    const row = { fields: ["close"], take: "seed", values: {}, category: "rule", level: "suspicious", verifications: [], evidence: "", status: "proposed", approval: "" };
    const rows = [
      { ...row, code: "600030.SH", date: "2024-03-01", kind: "price_mismatch" },
      { ...row, code: "000001.SZ", date: "2024-03-04", kind: "price_mismatch" },
    ];
    await page.route("**/api/data_resolve_list", async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, json: { ...(await res.json()), total: 5, rows } });
    });
    await page.goto("#/");
    const block = region(page, "待处理的数据问题");
    await expect(block.locator(".tag")).toHaveText("5 条");
    await expect(block.locator("a.line")).toHaveCount(2);
    await expect(block.locator("a.line").first()).toContainText("600030.SH");
    await expect(block.locator("a.line").first()).toContainText("价格不一致（已改正）");
    await block.locator("a.line").nth(1).click();
    await expect(page).toHaveURL(/#\/data\?code=000001\.SZ&date=2024-03-04$/);
    await expect(page.getByRole("region", { name: "数据问题" }).locator(".tag.acc")).toContainText("只看 000001.SZ 2024-03-04");
    await expect(page.getByRole("region", { name: "数据问题" }).locator(".issue").first()).toBeVisible();
    await page.goBack();
    await block.getByRole("link", { name: "去数据页处理 ›" }).click();
    await expect(page).toHaveURL(/#\/data$/);
    await page.goBack();
    await page.getByRole("button", { name: "自定义" }).click();
    await page.getByRole("dialog", { name: "自定义今日页" }).getByLabel("待处理的数据问题").uncheck();
    await expect(block).toHaveCount(0);
  });

  test("今日 最近的回测: the backend's five latest in its order, each named as the backtest page names it (every saved strategy with its content); a row opens its run, 全部运行记录 the list", async ({ page, request }) => {
    const shared = { filters: [{ ...spec.filters[0]!, name: `今日同内容-${STAMP}` }] };
    const names = [`今日甲-${STAMP}`, `今日乙-${STAMP}`];
    const ids = [await save(request, names[0]!, shared), await save(request, names[1]!, shared)];
    const run = await backtest(request, ids[0]!, { start: "2024-03-01", end: "2024-05-31" });
    await page.goto("#/");
    // The backend's five latest, in its order.
    const latest = (await (await request.post("api/runs_list", { data: { limit: 5 } })).json()) as { rows: { id: string }[] };
    const lines = region(page, "最近的回测").locator("a.line");
    await expect(lines).toHaveCount(latest.rows.length);
    expect(await lines.evaluateAll((as) => as.map((a) => a.getAttribute("href")))).toEqual(latest.rows.map((r) => `#/backtest?run=${r.id}`));
    const line = lines.and(page.locator(`[href="#/backtest?run=${run}"]`));
    const named = new RegExp(`^(${names[0]}、${names[1]}|${names[1]}、${names[0]})（内容相同）$`);
    await expect(line.locator("span").first()).toHaveText(named);
    await expect(line).toContainText("2024-03-01 至 2024-05-31");
    await line.click();
    await expect(page).toHaveURL(new RegExp(`#/backtest\\?run=${run}$`));
    await expect(page.getByRole("region", { name: "回测结果" }).getByRole("heading", { level: 2 }).first()).toHaveText(named);
    await page.goBack();
    await region(page, "最近的回测").getByRole("link", { name: "全部运行记录 ›" }).click();
    await expect(page).toHaveURL(/#\/backtest$/);
  });

  test("今日 指数行情: an index the data has no quotes for is named, the other still shown", async ({ page }) => {
    await page.route("**/api/data_index_bars", async (route) => {
      const res = await route.fetch();
      const body = (await res.json()) as { rows: { code: string }[] };
      await route.fulfill({ response: res, json: { ...body, rows: body.rows.filter((r) => r.code !== "000905.SH") } });
    });
    await page.goto("#/");
    const block = region(page, "指数行情");
    await expect(block).toContainText("本地数据里没有 中证 500 的行情");
    await expect(block.locator(".index-row")).toHaveCount(1);
    await expect(block.locator(".index-row")).toContainText("沪深 300");
  });

  test("今日 指数行情: each index with quotes shows its name, its latest close and change as the backend gives them", async ({ page }) => {
    const answer = page.waitForResponse((r) => r.url().endsWith("/api/data_index_bars"));
    await page.goto("#/");
    const body = (await (await answer).json()) as { rows: { code: string; close: number; change: number | null }[] };
    const names: Record<string, string> = { "000300.SH": "沪深 300", "000905.SH": "中证 500" };
    const shown = Object.keys(names).filter((code) => body.rows.some((r) => r.code === code));
    expect(shown.length).toBeGreaterThan(0);
    const rows = region(page, "指数行情").locator(".index-row");
    await expect(rows).toHaveCount(shown.length);
    for (const [i, code] of shown.entries()) {
      const last = body.rows.filter((r) => r.code === code).at(-1)!;
      const change = last.change === null ? "—" : `${last.change >= 0 ? "+" : ""}${(last.change * 100).toFixed(2)}%`;
      await expect(rows.nth(i).locator("span")).toHaveText([names[code]!, last.close.toFixed(2), change]);
    }
  });
});

test.describe("个股", () => {
  test.use({ allowConsole: [/status of (500|404)/] });

  test("个股 while read: 正在读取… until the bars, never 这段时间没有行情; then the K-line, its moving averages and issues each saying they are being read, joining it after", async ({ page }) => {
    const bars = await hold(page, "data_bars");
    const mas = await hold(page, "expr_eval");
    const issues = await hold(page, "data_issues");
    await page.goto("#/stock/600030.SH");
    // By role: while the page's code loads, React keeps the App's own 正在读取… beside it, hidden.
    await expect(page.getByRole("main").getByText("正在读取…")).toBeVisible();
    await page.waitForTimeout(300);
    await expect(page.getByText("这段时间没有行情")).toHaveCount(0);
    await expect(page.locator(".stock-title")).toHaveCount(0);
    bars();
    const chart = region(page, "日 K 线");
    const card = region(page, "该股票的数据问题");
    await expect(page.locator(".stock-title")).toContainText("600030.SH");
    await expect(chart.getByText("正在读取均线…")).toBeVisible();
    await expect(chart.locator(".legend")).not.toContainText("MA5");
    await expect(card.getByText("正在读取…")).toBeVisible();
    await expect(card.getByText("没有记录")).toHaveCount(0);
    mas();
    await expect(chart.getByText("正在读取均线…")).toHaveCount(0);
    await expect(chart.locator(".legend")).toContainText("MA60");
    await expect(card.getByText("正在读取…")).toBeVisible();
    issues();
    await expect(card.getByText("正在读取…")).toHaveCount(0);
    await expect(page.getByText(/正在读取/)).toHaveCount(0);
  });

  test("个股: a failed read of the bars is said instead of the page; of a moving average, in the chart's card with the K-line still shown; of the issues, in their card; a code not in the local data says so with the way to widen it; a run's orders that fail are said instead of their count", async ({ page, request }) => {
    const chart = region(page, "日 K 线");
    const card = region(page, "该股票的数据问题");
    const ranges = page.getByRole("group", { name: "区间" });
    await page.route("**/api/data_bars", fail);
    await page.goto("#/stock/600030.SH");
    await page.reload();
    await expect(page.getByRole("main").getByRole("alert")).toBeVisible();
    await expect(ranges).toHaveCount(0);
    await page.unroute("**/api/data_bars");
    await page.route("**/api/expr_eval", fail);
    await page.reload();
    await expect(page.locator(".stock-title")).toContainText("600030.SH");
    await expect(chart.getByRole("alert")).toBeVisible();
    await expect(chart.locator("canvas").first()).toBeVisible();
    await expect(card.getByRole("alert")).toHaveCount(0);
    await expect(card.getByText(/没有记录|在数据页查看/).first()).toBeVisible();
    await page.unroute("**/api/expr_eval");
    await page.route("**/api/data_issues", fail);
    await page.reload();
    await expect(card.getByRole("alert")).toBeVisible();
    await expect(card.getByText("没有记录")).toHaveCount(0);
    await expect(chart.getByRole("alert")).toHaveCount(0);
    await expect(chart.locator(".legend")).toContainText("MA60");
    await expect(page.getByText(/正在读取/)).toHaveCount(0);
    await page.unroute("**/api/data_issues");
    await page.goto("#/stock/999999.SH");
    await expect(page.getByRole("main")).toContainText("本地数据里没有 999999.SH");
    await expect(ranges).toHaveCount(0);
    await expect(page.getByText("滚轮缩放 · 拖动平移")).toHaveCount(0);
    await page.getByRole("link", { name: "去扩大数据范围 ›" }).click();
    await expect(page).toHaveURL(/#\/data\?extend=1$/);
    const runs = (await (await request.post("api/runs_list", { data: { limit: 1 } })).json()) as { rows: { id: string }[] };
    const run = runs.rows[0]?.id ?? (await backtest(request, await save(request, `个股-订单-${STAMP}`)));
    await page.route("**/api/runs_orders", fail);
    await page.goto(`#/stock/600030.SH?run=${run}`);
    await expect(page.locator(".stock-title")).toBeVisible();
    await expect(page.getByRole("main").getByRole("alert")).toBeVisible();
    await expect(page.getByText(/叠加了这次回测里这只股票的/)).toHaveCount(0);
  });

  test("个股: the range chosen is kept for the next stock while the page stays open, and not after a reload", async ({ page }) => {
    const ranges = page.getByRole("group", { name: "区间" });
    await page.goto("#/stock/600030.SH");
    await expect(ranges.getByRole("button", { name: "1 年" })).toHaveAttribute("aria-pressed", "true");
    await ranges.getByRole("button", { name: "3 年" }).click();
    await page.goto("#/stock/600010.SH");
    await expect(page.locator(".stock-title")).toContainText("600010.SH");
    await expect(ranges.getByRole("button", { name: "3 年" })).toHaveAttribute("aria-pressed", "true");
    await page.reload();
    await expect(ranges.getByRole("button", { name: "1 年" })).toHaveAttribute("aria-pressed", "true");
  });

  test("个股 empty: a range with no bars says so", async ({ page }) => {
    await page.route("**/api/data_bars", async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, json: { ...(await res.json()), rows: [] } });
    });
    await page.goto("#/stock/600030.SH");
    await expect(page.getByRole("main")).toContainText("这段时间没有行情");
    await expect(page.getByText("正在读取…")).toHaveCount(0);
  });

  test("个股: each range asks for its months of bars up to the last trading day, 全部 from the data's first day; 后复权 draws the moving averages of adjusted closes and says so, 不复权 goes back", async ({ page, request }) => {
    const cal = (await (await request.post("api/data_calendar", { data: {} })).json()) as { first: string; last: string };
    const before = (months: number) => {
      const d = new Date(`${cal.last}T00:00:00Z`);
      d.setUTCMonth(d.getUTCMonth() - months);
      return d.toISOString().slice(0, 10);
    };
    const asked: { start: string | null; end: string }[] = [];
    const forms: string[] = [];
    page.on("request", (r) => {
      if (r.url().endsWith("/api/data_bars")) asked.push(r.postDataJSON());
      if (r.url().endsWith("/api/expr_eval")) forms.push(r.postDataJSON().form);
    });
    await page.goto("#/stock/600030.SH");
    const ranges = page.getByRole("group", { name: "区间" });
    await expect(ranges.getByRole("button", { name: "1 年" })).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => asked.at(-1)).toMatchObject({ start: before(12), end: cal.last });
    for (const [name, months] of [["3 个月", 3], ["半年", 6], ["3 年", 36]] as const) {
      await ranges.getByRole("button", { name }).click();
      await expect(ranges.getByRole("button", { name })).toHaveAttribute("aria-pressed", "true");
      await expect.poll(() => asked.at(-1), name).toMatchObject({ start: before(months), end: cal.last });
    }
    await ranges.getByRole("button", { name: "全部" }).click();
    await expect.poll(() => asked.at(-1)).toMatchObject({ start: cal.first, end: cal.last });
    await expect(page.locator(".stock-title")).toBeVisible();
    const prices = page.getByRole("group", { name: "日 K 线" });
    const notes = page.locator(".stock-view ul.notes");
    await expect(prices.getByRole("button", { name: "不复权" })).toHaveAttribute("aria-pressed", "true");
    await expect(notes).toContainText("不复权均线在除权日不连续");
    expect(forms.every((f) => f.includes('"close"'))).toBe(true);
    forms.length = 0;
    await prices.getByRole("button", { name: "后复权" }).click();
    await expect(prices.getByRole("button", { name: "后复权" })).toHaveAttribute("aria-pressed", "true");
    await expect(notes).toContainText("均线来自后端计算，各价格模式用各自的均线");
    await expect.poll(() => forms.length).toBe(4);
    expect(forms.every((f) => f.includes('"adj_close"'))).toBe(true);
    await prices.getByRole("button", { name: "不复权" }).click();
    await expect(notes).toContainText("不复权均线在除权日不连续");
  });

  test("个股: each recorded issue of the stock in the range is listed and opens the data page on its day; with a run, its orders of the stock are counted", async ({ page, request }) => {
    await page.goto("#/stock/600030.SH");
    await page.getByRole("group", { name: "区间" }).getByRole("button", { name: "全部" }).click();
    const cal = (await (await request.post("api/data_calendar", { data: {} })).json()) as { first: string; last: string };
    const issues = (await (await request.post("api/data_issues", { data: { codes: ["600030.SH"], start: cal.first, end: cal.last, limit: 500 } })).json()) as { rows: { date: string }[] };
    const card = region(page, "该股票的数据问题");
    if (issues.rows.length === 0) {
      await expect(card).toContainText("没有记录");
    } else {
      await expect(card.locator(".issue-item")).toHaveCount(issues.rows.length);
      const first = issues.rows[0]!;
      await card.locator(".issue-item").first().getByRole("link", { name: "在数据页查看" }).click();
      await expect(page).toHaveURL(new RegExp(`#/data\\?code=600030\\.SH&date=${first.date}$`));
    }
    const runs = (await (await request.post("api/runs_list", { data: { limit: 1 } })).json()) as { rows: { id: string }[] };
    const run = runs.rows[0]?.id ?? (await backtest(request, await save(request, `个股-订单-${STAMP}`)));
    const orders = (await (await request.post("api/runs_orders", { data: { id: run, code: "600030.SH", limit: 500 } })).json()) as { rows: unknown[] };
    await page.goto(`#/stock/600030.SH?run=${run}`);
    await expect(page.getByText(`叠加了这次回测里这只股票的 ${orders.rows.length} 笔订单`, { exact: false })).toBeVisible();
  });

  test("个股: 数据来源, each card's 复制命令 and data version, and the note on what the backend does not give yet show in developer mode only", async ({ page }) => {
    await page.goto("#/stock/600030.SH");
    await expect(page.locator(".stock-title")).toBeVisible();
    await page.evaluate(() => document.querySelectorAll("details").forEach((d) => (d.open = true)));
    await expect(page.getByText("数据来源")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "复制命令" })).toHaveCount(0);
    await expect(page.getByText(/^数据版本 \d+$/)).toHaveCount(0);
    await expect(page.getByText("除权标记待后端提供")).toHaveCount(0);
    await page.getByRole("button", { name: "开发者模式" }).click();
    await expect(page.getByText("除权标记待后端提供")).toBeVisible();
    const sources = page.locator("details.sources");
    await sources.locator("summary", { hasText: "数据来源" }).click();
    await expect(sources.getByRole("button", { name: "复制命令" })).toHaveCount(4);
    await expect(page.getByText(/^数据版本 \d+$/).first()).toBeVisible();
    await page.getByRole("button", { name: "开发者模式：开" }).click();
    await expect(page.getByText("数据来源")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "复制命令" })).toHaveCount(0);
  });
});

test.describe("关于", () => {
  test.use({ allowConsole: [/status of 404/] });

  test("关于 while the license file is read says 正在读取…; a missing file, or a page instead of it, says where the installed copy is", async ({ page }) => {
    const link = page.getByRole("button", { name: /^关于 WeQuant · 版本 / });
    const dialog = page.getByRole("dialog", { name: "关于 WeQuant 微框" });
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    await page.route("**/THIRD-PARTY-LICENSES.md", async (route) => {
      await gate;
      await route.fulfill({ contentType: "text/markdown", body: "# WeQuant: third-party licenses\n\n| react | MIT |\n" });
    });
    await page.goto("#/");
    await link.click();
    await expect(dialog.getByText("正在读取…")).toBeVisible();
    release();
    await expect(dialog.getByLabel("第三方组件的许可证")).toContainText("| react | MIT |");
    await expect(dialog.getByText("正在读取…")).toHaveCount(0);
    await dialog.getByRole("button", { name: "关闭" }).last().click();
    const answers: [string, (r: Route) => Promise<void>][] = [
      ["missing", (r) => r.fulfill({ status: 404, body: "" })],
      ["the page instead", (r) => r.fulfill({ contentType: "text/html", body: "<!doctype html><html><body>WeQuant</body></html>" })],
    ];
    for (const [what, answer] of answers) {
      await page.unroute("**/THIRD-PARTY-LICENSES.md");
      await page.route("**/THIRD-PARTY-LICENSES.md", answer);
      await link.click();
      await expect(dialog.getByText("没有读到许可证文件。安装目录里有一份：THIRD-PARTY-LICENSES.md。"), what).toBeVisible();
      await expect(dialog.getByLabel("第三方组件的许可证"), what).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
    }
  });
});

test("设置: 涨跌颜色 flips which colour is up; 外观 is light, dark or the system's; 开发者模式 turns on and off; each is kept after a reload", async ({ page }) => {
  await page.goto("#/");
  const html = page.locator("html");
  const css = (name: string) => page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);
  const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  // 涨跌颜色: up is red by default, green after the switch.
  const conv = page.getByRole("button", { name: "涨跌颜色" });
  await expect(conv).toHaveText("红涨绿跌");
  await expect(html).toHaveAttribute("data-conv", "cn");
  expect(await css("--up")).toBe(await css("--red"));
  await conv.click();
  await expect(conv).toHaveText("绿涨红跌");
  await expect(html).toHaveAttribute("data-conv", "intl");
  expect(await css("--up")).toBe(await css("--green"));
  // 外观: the system's by default, which follows the system's light or dark.
  const looks = page.getByRole("group", { name: "外观" });
  await expect(looks.getByRole("button", { name: "跟随系统" })).toHaveAttribute("aria-pressed", "true");
  await looks.getByRole("button", { name: "浅色" }).click();
  await expect(html).toHaveAttribute("data-theme", "light");
  const light = await background();
  await looks.getByRole("button", { name: "深色" }).click();
  await expect(html).toHaveAttribute("data-theme", "dark");
  await expect(looks.getByRole("button", { name: "深色" })).toHaveAttribute("aria-pressed", "true");
  const dark = await background();
  expect(dark).not.toBe(light);
  await looks.getByRole("button", { name: "跟随系统" }).click();
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(background).toBe(dark);
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(background).toBe(light);
  await looks.getByRole("button", { name: "深色" }).click();
  // 开发者模式: off by default; what it does in sight beside it (wide enough a window), and on hover.
  const dev = page.locator("header").getByRole("button", { name: /^开发者模式/ });
  await expect(page.locator("header #dev-note")).toHaveText("显示复制命令、内容哈希、版本号和 JSON 视图");
  await expect(page.locator("header #dev-note")).toBeVisible();
  await expect(dev).toHaveAccessibleDescription("显示复制命令、内容哈希、版本号和 JSON 视图");
  await expect(dev).toHaveText("开发者模式");
  await expect(dev).toHaveAttribute("aria-pressed", "false");
  await dev.click();
  await expect(dev).toHaveText("开发者模式：开");
  await expect(dev).toHaveAttribute("aria-pressed", "true");
  // Kept after a reload.
  await page.reload();
  await expect(conv).toHaveText("绿涨红跌");
  await expect(html).toHaveAttribute("data-theme", "dark");
  await expect(looks.getByRole("button", { name: "深色" })).toHaveAttribute("aria-pressed", "true");
  await expect(dev).toHaveText("开发者模式：开");
  await dev.click();
  await page.reload();
  await expect(dev).toHaveText("开发者模式");
});

test("search: Enter opens the first stock found for what is typed, also when it is pressed before the results for the last keys came", async ({ page }) => {
  await page.goto("#/");
  const box = page.getByRole("searchbox", { name: "搜索股票" });
  const found = page.getByRole("listbox", { name: "搜索股票" });
  await box.fill("6000");
  await expect(found.getByRole("option").first()).toContainText("600010.SH");
  // Typed on and Enter at once: the results shown are still those of 6000.
  await box.fill("600030");
  await box.press("Enter");
  await expect(page).toHaveURL(/#\/stock\/600030\.SH\?from=today$/);
  await expect(box).toHaveValue("");
  // Nothing found: Enter opens nothing.
  await page.goto("#/data");
  await box.fill("没有这个名字");
  await expect(found).toContainText("没有匹配的股票");
  await box.press("Enter");
  await page.waitForTimeout(400);
  await expect(page).toHaveURL(/#\/data$/);
});
