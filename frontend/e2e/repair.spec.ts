// 下载和修补 on the data page, the App's: 检查连接, 补齐缺的行情 and 重新下载一只股票. What BaoStock says is made up here, and the jobs are
// replayed; update-rust.spec.ts and build-rust.spec.ts do each once for real, against the stand-in.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { type Job, refusal, replay } from "./replayJobs";

const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;
const card = (page: Page) => page.getByRole("region", { name: "下载和修补" });
const checked = (page: Page) => card(page).getByRole("status", { name: "检查连接的结果" });
const passed = (step: string, seconds = 0.2) => ({ step, ok: true, seconds, kind: null, number: null, hint: null });
const stock = (code: string, name: string) => ({ code, name, first: "2026-12-01", last: "2026-12-02" });
const KEPT = { stocks: 2, of: 3, first_day: "2021-01-04", last_day: "2026-12-11" };

test("检查连接 says what each step came to and what to do; while WeQuant downloads, it says that instead", async ({ page }) => {
  let answer: object = { steps: [passed("name"), passed("port"), passed("login"), passed("request", 0.42)], busy: null };
  let asked = 0;
  await page.route("**/api/source_check", (r) => {
    asked++;
    return r.fulfill({ json: answer });
  });
  await page.goto("#/data");
  const check = card(page).getByRole("button", { name: "检查连接" });
  await expect(check).toBeEnabled();
  expect(asked).toBe(0);
  await check.click();
  await expect(checked(page).getByRole("listitem")).toHaveText(["✓ 找 BaoStock 的服务器：通过", "✓ 连上服务器（端口 10030）：通过", "✓ 登录：通过", "✓ 问一个小问题：0.4 秒答完"]);
  await expect(checked(page)).toContainText("BaoStock 现在能用，可以下载。");
  answer = { steps: [passed("name"), passed("port"), { step: "login", ok: false, seconds: 0.1, kind: "blocked", number: "10001011", hint: "〔后端〕" }], busy: null };
  await check.click();
  await expect(checked(page).getByRole("listitem").nth(2)).toHaveText("✗ 登录：没有通过");
  await expect(checked(page).getByRole("listitem").nth(3)).toHaveText("– 问一个小问题：前一步没有通过，没有查");
  await expect(checked(page)).toContainText("BaoStock 把你的网络地址拉黑了（10001011），现在下载不了。");
  await expect(checked(page).getByRole("link", { name: "打开网页" })).toHaveAttribute("href", "https://www.baostock.com/blacklist");
  const job = { id: 9, kind: "data_backfill", state: "running", stage: "source_wait", params: {}, text: "", fraction: 0.4, source: { kind: "no_network", number: null, next_at: new Date(Date.now() + 3600_000).toISOString(), until: null, tries: 1 } };
  answer = { steps: [], busy: job };
  await check.click();
  await expect(checked(page)).toContainText("所以没有另外去查。找不到 BaoStock 的服务器");
  answer = { steps: [], busy: { ...job, kind: "backtest", source: undefined } };
  await check.click();
  await expect(checked(page)).toHaveText(/^后台正在做“.*回测.*”，做完以后再检查。$/);
});

test("补齐缺的行情 says what is missing and what BaoStock does not have, fills the first in, and says what came of it", async ({ page }) => {
  const home = await homeOf(page);
  const absent = { stocks: [stock("000001.SZ", "平安银行")], count: 1 };
  let ahead: object = { missing: { stocks: [stock("600000.SH", "浦发银行"), stock("600001.SH", "甲")], count: 2 }, days: 7, absent, requests: 8, seconds: 90, calendar_days: 1 };
  let looked = 0;
  await page.route("**/api/data_fill_estimate", (r) => {
    looked++;
    return r.fulfill({ json: ahead });
  });
  await page.route("**/api/data_status", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), missing: { stocks: [stock("600000.SH", "浦发银行")], count: 1 } } }));
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { status: "filled", text: "〔后端〕", data_version: 2, data_version_name: "20261211.2", filled: { stocks: [stock("600000.SH", "浦发银行")], count: 1 }, days: 5, missing: { stocks: [stock("600001.SH", "甲")], count: 1 }, absent, requests: 8 } }));
  const jobs: Job[] = [];
  const { started } = await replay(page, jobs, ({ kind }) => ({ id: 60 + started.length, kind, home }));
  await page.goto("#/data?repair=1");
  const fill = card(page).getByRole("group", { name: "补齐缺的行情" });
  // Not looked for by itself: only what earlier downloads noted down is said, and never that nothing is missing.
  await expect(fill.getByRole("note", { name: "没有取全的股票" })).toHaveText("有 1 只股票的行情没有取全：浦发银行（600000.SH）。以后每次更新都会自动再取。");
  await expect(fill).not.toContainText("没有缺的");
  expect(looked).toBe(0);
  await fill.getByRole("button", { name: "查一查缺哪些" }).click();
  await expect(fill).toContainText("有 2 只股票一共缺 7 天的行情：浦发银行（600000.SH）、甲（600001.SH）。");
  await expect(fill.getByText(/^另外有 1 只股票缺了几天，那几天 BaoStock 自己也没有：平安银行（000001.SZ）。/)).not.toHaveClass(/warn-text/);
  await expect(fill).toContainText("预计约 2 分钟");
  await fill.getByRole("button", { name: "补齐", exact: true }).click();
  await expect(fill.locator(".job-bar")).toContainText("40%");
  await expect(page.getByRole("region", { name: "数据状态" }).getByRole("status", { name: "补齐缺的行情" })).toContainText("40%");
  // Stopped by BaoStock: the card, with the button to go on; the other one is not there twice.
  Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-14T11:30:00", source: { kind: "no_answer", number: null, next_at: null, until: null, tries: 51 }, kept: KEPT, error: refusal(4, "UNREACHABLE", "source_no_answer", "〔后端〕") });
  await expect(fill.getByRole("alert")).toContainText("已经下载好 2 只股票（一共 3 只）");
  await expect(fill.getByRole("alert").getByRole("button", { name: "检查连接" })).toBeEnabled();
  await expect(fill.getByRole("button", { name: "补齐", exact: true })).toHaveCount(0);
  await fill.getByRole("button", { name: "继续", exact: true }).click();
  await expect(fill.locator(".job-bar")).toContainText("40%");
  expect(started).toEqual([{ kind: "data_fill", request: {} }, { kind: "data_fill", request: {} }]);
  ahead = { days: 0, absent, requests: 4, seconds: 16, calendar_days: 1 };
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-14T11:40:00" });
  await expect(fill.getByRole("status", { name: "这次补了什么" })).toHaveText("补上了 1 只股票一共 5 天的行情，存成了新版本 20261211.2。还有 1 只这次没有取到，过一会儿可以再补一次。");
  await expect(fill).toContainText("BaoStock 有的行情都在。");
  await expect(fill.getByRole("button", { name: "再问一次 BaoStock" })).toBeEnabled();
});

test("a stock whose data look wrong: its page leads to 重新下载 with it filled in, which says what was different, or that it was not downloaded", async ({ page }) => {
  const home = await homeOf(page);
  const jobs: Job[] = [];
  const { started } = await replay(page, jobs, ({ kind, request }) => ({ id: 50 + started.length, kind, request, home, stage: "refetch_stock", params: { code: "600000.SH" } }));
  const text = "600000.SH 已经重新下载，存成了新版本：3 天的价格、复权因子变了（2025-01-02 到 2025-06-03）";
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { status: "changed", text, code: "600000.SH", name: null, data_version: 2, data_version_name: "20261211.2", days: { price: 3, volume: 0, status: 0 }, factors: true, first: "2025-01-02", last: "2025-06-03", factors_kept: false, requests: 5 } }));
  const { rows } = (await (await page.request.post("api/data_securities", { data: { query: "", limit: 1 } })).json()) as { rows: { code: string }[] };
  await page.goto(`#/stock/${rows[0]!.code}`);
  await page.getByRole("link", { name: "数据不对？" }).click();
  const again = card(page).getByRole("group", { name: "重新下载一只股票" });
  await expect(again.getByLabel("要重新下载的股票")).toHaveAttribute("placeholder", new RegExp(rows[0]!.code));
  await expect(again).toContainText("只换这一只，别的股票都不动");
  expect(started).toEqual([]);
  await again.getByRole("button", { name: "重新下载" }).click();
  await expect(again.locator(".job-bar")).toContainText("正在重新下载 600000.SH 的行情");
  expect(started).toEqual([{ kind: "data_refetch", request: { code: rows[0]!.code } }]);
  await expect(page.getByRole("region", { name: "数据状态" }).getByRole("status", { name: "重新下载一只股票" }).getByRole("button", { name: "取消" })).toBeEnabled();
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-14T11:40:00" });
  await expect(again.getByRole("status", { name: "重新下载的结果" })).toHaveText(`${text}。去版本历史 ›`);
  await again.getByRole("button", { name: "重新下载" }).click();
  Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-14T11:50:00", source: { kind: "taken_over", number: "10001001", next_at: null, until: null, tries: 5 }, kept: KEPT, error: refusal(4, "UNREACHABLE", "source_taken_over", "〔后端〕") });
  await expect(again.getByRole("alert")).toContainText("把那个程序停掉，再点“再下载一次”");
  await expect(again.getByRole("alert").locator("dd").nth(1)).toHaveText("数据从 2021-01-04 到 2026-12-11 都在，照常能用。");
  await again.getByRole("button", { name: "再下载一次" }).click();
  Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-14T11:55:00", error: refusal(2, "USAGE", "own_stock", "这只是你自己导入的，请改好你的文件，再重新导入。〔后端〕") });
  await expect(again.getByRole("alert")).toContainText("请改好你的文件，再重新导入");
  await expect(again.getByRole("button", { name: "再下载一次" })).toHaveCount(0);
});

test("nothing is missing: there is nothing to press; the user's own data are said to be theirs to fill", async ({ page }) => {
  await page.route("**/api/data_fill_estimate", (r) => r.fulfill({ json: { days: 0, requests: 2, seconds: 8, calendar_days: 1 } }));
  await page.goto("#/data");
  const fill = card(page).getByRole("group", { name: "补齐缺的行情" });
  await fill.getByRole("button", { name: "查一查缺哪些" }).click();
  await expect(fill).toContainText("从头到尾没有缺的行情。");
  await expect(fill.getByRole("button")).toHaveCount(0);
  await page.route("**/api/data_status", async (r) => {
    const status = await (await r.fetch()).json();
    return r.fulfill({ json: { ...status, meta: { ...status.meta, source: { own_until: "2026-12-11" } } } });
  });
  await page.reload();
  await expect(fill).toContainText("请把缺的行加进你的文件");
  await expect(fill.getByRole("button")).toHaveCount(0);
});
