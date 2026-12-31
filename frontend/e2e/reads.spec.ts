// Every read of every page, failed one at a time: the page says so where its result would be, and does not say that
// there is none (a sentence with 没有 or 还没 that the page does not have when all reads answer). A page's reads are
// taken from the page itself, so a read added later has to be named here too, with where its failure is said or why it
// need not be.
import type { APIRequestContext, Page, Route } from "@playwright/test";
import { asApp, asPython } from "./backend";
import { expect, test } from "./fixtures";

// The failures below are on purpose; Chrome logs each.
test.use({ allowConsole: [/status of 500/] });

const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }], top_n: 6, backups: 5 };
const fail = (route: Route) => route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } });

/** Reads of the frame every page has: which backend answers (settings_show; where that fails, it is taken for the Python
 * version), and the status bar's own, checked on one page. The app's, the labels and the
 * setup's progress, are checked on every page: the status bar says them. */
const BAR = ["settings_show", "data_status", "data_resolve_list", "jobs_list"];
const APP = { labels: '[aria-label="数据状态"]', setup_status: '[aria-label="数据状态"]' };

interface Ids {
  /** A saved strategy, and one with other content. */
  own: string;
  other: string;
  /** A run of each. */
  run: string;
  otherRun: string;
}
interface Read {
  name: string;
  /** The page needs a run of each of the first n strategies. */
  runs?: 1 | 2;
  /** As the desktop app has the page; else as the Python version has it, which reads one more: the data problems. */
  app?: true;
  at: (ids: Ids) => string;
  /** What is opened on the page. */
  act?: (page: Page) => Promise<void>;
  /** Each read, with the part of the page (a CSS selector) that says it failed. */
  says: Record<string, string>;
  /** Reads whose failure is not said, with why. */
  silent?: Record<string, string>;
}

const part = (label: string) => `[aria-label="${label}"]`;
const first = (page: Page) => page.locator('[aria-label="入选名单"] tbody tr, .picks-main tbody tr').first();
const tab = (page: Page) => page.getByRole("tab", { name: "退市与异常" }).click();

const PAGES: Read[] = [
  {
    name: "今日",
    runs: 1,
    at: () => "#/",
    says: { data_status: part("数据状态"), data_resolve_list: part("数据状态"), jobs_list: part("数据状态"), strategy_list: part("我关注的策略"), runs_list: part("最近的回测"), data_index_bars: part("指数行情"), screen: part("我关注的策略") },
  },
  { name: "我的策略", runs: 1, at: () => "#/strategy?view=list", says: { strategy_list: part("我的策略"), runs_list: part("我的策略") } },
  {
    name: "策略",
    at: (x) => `#/strategy?id=${x.own}`,
    act: (page) => first(page).click(),
    says: { strategy_show: "main", strategy_validate: part("漏斗"), screen: part("漏斗"), strategy_schedule: "main", explain: ".chain" },
    silent: {
      strategy_list: "only chooses a strategy when none is named",
      expr_indicators: "the menus then offer the common indicators the page has of its own",
      formula_vocab: "the formula editor's help, read when it opens",
    },
  },
  { name: "新建策略", at: () => "#/strategy?new=pick", says: { strategy_templates: part("新建策略"), strategy_code_reference: part("代码模式") }, silent: { strategy_list: "not used here: only chooses a strategy when none is named" } },
  {
    name: "回测 with two runs compared",
    runs: 2,
    at: (x) => `#/backtest?run=${x.run}&cmp=${x.run},${x.otherRun}`,
    act: tab,
    says: { strategy_list: part("新建回测"), data_calendar: part("新建回测"), runs_list: "main", runs_show: part("比较"), runs_diff: part("比较"), strategy_summary: part("比较"), strategy_show: part("回测结果"), runs_anomalies: part("更多结果") },
    silent: { strategy_validate: "only tells which runs are the draft's", data_index_bars: "every benchmark is then offered, and a backtest says when its own has no quotes" },
  },
  {
    name: "选股 with a stock opened",
    at: (x) => `#/picks?id=${x.own}`,
    act: (page) => first(page).click(),
    says: { strategy_list: part("选股设置"), data_calendar: part("选股设置"), screen: "main", data_bars: ".picks-side", explain: ".picks-side" },
    silent: { strategy_show: "the picks of the same file say why it does not read" },
  },
  {
    name: "数据",
    at: () => "#/data",
    act: (page) => page.locator("summary", { hasText: "退市处理" }).click(),
    says: { settings_show: part("版本历史"), storage_usage: part("存储位置"), storage_cleanup: part("存储"), data_issues: part("导入时的改动"), data_calendar: part("存储位置"), data_delistings: "details" },
    silent: { formula_vocab: "a column is then shown by its code", fs_list: "the disk's free space is left out", folder_check: "the disk's free space is left out" },
  },
  {
    name: "数据 in the App",
    app: true,
    at: () => "#/data",
    says: { data_versions: part("版本历史"), data_fill_estimate: part("下载和修补") },
    act: (page) => page.getByRole("button", { name: "查一查缺哪些" }).click(),
    silent: Object.fromEntries(["storage_usage", "storage_cleanup", "data_issues", "data_calendar", "data_delistings", "formula_vocab", "fs_list", "folder_check"].map((op) => [op, "said as in the Python version, above"])),
  },
  {
    name: "个股",
    runs: 1,
    at: (x) => `#/stock/600030.SH?run=${x.run}`,
    says: { data_bars: "main", expr_eval: "main", data_issues: "main", runs_orders: "main" },
    silent: { data_calendar: "only bounds the days the chart asks for" },
  },
];

const ids = {} as Ids;

async function backtest(request: APIRequestContext, id: string): Promise<string> {
  const job = (await (await request.post("api/jobs_start", { data: { kind: "backtest", request: { saved: { id }, save: true } } })).json()) as { id: number };
  await expect.poll(async () => ((await (await request.post("api/jobs_show", { data: { id: job.id } })).json()) as { state: string }).state, { timeout: 90_000 }).toBe("succeeded");
  return ((await (await request.post("api/jobs_result", { data: { id: job.id } })).json()) as { run_id: string }).run_id;
}

test.beforeAll(async ({ request }, testInfo) => {
  const base = testInfo.project.use.baseURL!;
  const save = async (name: string, top_n: number) => ((await (await request.post(new URL("api/strategy_save", base).href, { data: { strategy: { ...spec, top_n }, name: `${name}-${STAMP}` } })).json()) as { id: string }).id;
  ids.own = await save("e2e-reads", 6);
  ids.other = await save("e2e-reads-other", 7);
});

/** The page's sentences that say there is none of something. */
const none = async (page: Page) => (await page.locator("main").innerText()).split(/[。；\n]/).map((x) => x.trim()).filter((x) => /没有|还没/.test(x));

for (const p of PAGES) {
  test(`${p.name}: each read that fails is said where its result would be, and nothing is said to be missing because of it`, async ({ page, request }) => {
    if (p.runs) ids.run = await backtest(request, ids.own);
    if (p.runs === 2) ids.otherRun = await backtest(request, ids.other);
    await (p.app ? asApp(page) : asPython(page));
    await page.addInitScript((id) => localStorage.setItem("wequant.follow", JSON.stringify([id])), ids.own);
    const asked = new Set<string>();
    page.on("request", (r) => {
      const op = /\/api\/([a-z][a-z0-9_]*)$/.exec(r.url())?.[1];
      if (op && op !== "token") asked.add(op);
    });
    await page.goto(p.at(ids));
    if (p.act) await p.act(page);
    await page.waitForLoadState("networkidle");
    await expect(page.getByRole("alert")).toHaveCount(0);
    const known = [...Object.keys(p.says), ...Object.keys(p.silent ?? {}), ...BAR, ...Object.keys(APP)];
    expect([...asked].filter((op) => !known.includes(op)), "reads not named above").toEqual([]);
    expect(Object.keys(p.says).filter((op) => !asked.has(op)), "named above, not read").toEqual([]);
    const usual = new Set(await none(page));
    for (const [op, where] of Object.entries({ ...p.says, ...APP })) {
      await page.route(`**/api/${op}`, fail);
      await page.reload();
      // What is opened may be what failed: then there is nothing to open.
      if (p.act) await Promise.race([p.act(page), page.locator(where).getByRole("alert").first().waitFor()]).catch(() => undefined);
      await expect(page.locator(where).getByRole("alert").first(), op).toBeVisible();
      await page.waitForLoadState("networkidle");
      expect((await none(page)).filter((x) => !usual.has(x) && !/没有(读|算)出来/.test(x)), op).toEqual([]);
      // Nor empty brackets where a name would be.
      await expect(page.locator("main"), op).not.toContainText("（）");
      await page.unroute(`**/api/${op}`, fail); // not what makes it the one version or the other
    }
  });
}
