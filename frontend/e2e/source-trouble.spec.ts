// A download that BaoStock stops, or that waits for it: what the pages say, and what the user can do from there. The jobs
// are replayed (replayJobs.ts), as the desktop app has them; that it really waits and goes on is build-rust.spec.ts's.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { type Job, refusal, replay } from "./replayJobs";

const EMPTY = process.env.WQ_EMPTY_URL ?? "";
const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const card = (page: Page) => page.getByRole("region", { name: "数据范围" });
const again = (page: Page) => page.getByRole("button", { name: "继续", exact: true });
const KEPT = { stocks: null, of: null, first_day: "2021-01-04", last_day: "2026-12-11" };
const source = (kind: string, more: object = {}) => ({ kind, number: null, next_at: null, until: null, tries: 1, ...more });
/** A job that waits, an hour before it asks again. */
const waits = (kind: string, more: object = {}) => ({ stage: "source_wait", source: source(kind, { next_at: new Date(Date.now() + 3600_000).toISOString(), until: new Date(Date.now() + 8 * 3600_000).toISOString(), ...more }) });
const failed = (kind: string, more: object = {}): Partial<Job> => ({ state: "failed", stage: "failed", position: null, ended_at: "2026-12-14T11:30:00", source: source(kind, more), kept: KEPT, error: refusal(4, "UNREACHABLE", `source_${kind}`, "〔后端〕") });

/** The data status as it is, but for an update being due and what else is given. */
const status = (page: Page, more: () => object = () => ({})) => page.route("**/api/data_status", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), update_due: true, ...more() } }));

test("an update that waits says why and when it asks again, and can be asked for now or stopped; stopped by BaoStock it is a card on every page, with what happened, what is there and what to do", async ({ page }) => {
  const home = await homeOf(page);
  const jobs: Job[] = [];
  const { started, tried, cancelled } = await replay(page, jobs, ({ kind }) => ({ id: 80 + started.length, kind, home }));
  await status(page);
  await page.goto("#/");
  await bar(page).getByRole("button", { name: "更新到今天" }).click();
  const going = bar(page).getByRole("status", { name: "正在更新" });
  await expect(going).toContainText("正在更新 · ");
  Object.assign(jobs[0]!, waits("server_error", { number: "10005001", tries: 3 }));
  await expect(going).toHaveText(/^更新在等 · BaoStock 自己出了错（10005001）。(明天 )?\d\d:\d\d 再试（已经试了 3 次），最晚试到(明天)? \d\d:\d\d$/);
  await bar(page).getByRole("button", { name: "现在就试" }).click();
  await expect.poll(() => tried).toEqual([81]);
  // WeQuant's own pause cannot be cut short.
  Object.assign(jobs[0]!, waits("many_logins"));
  await expect(going).toContainText("免得被 BaoStock 拉黑");
  await expect(bar(page).getByRole("button", { name: "现在就试" })).toHaveCount(0);
  await expect(bar(page).getByRole("button", { name: "取消" })).toBeEnabled();
  Object.assign(jobs[0]!, failed("blocked", { number: "10001011" }));
  const alert = bar(page).getByRole("alert");
  await expect(alert.locator("strong")).toHaveText("12-14 11:30 更新没有做完");
  await expect(alert.locator("dt")).toHaveText(["发生了什么", "保住了什么", "现在怎么办"]);
  await expect(alert.locator("dd").nth(0)).toHaveText("BaoStock 把你的网络地址拉黑了（10001011）。WeQuant 已经停下，不会自己再去连。");
  await expect(alert.locator("dd").nth(1)).toHaveText("数据从 2021-01-04 到 2026-12-11 都在，照常能用。");
  await expect(alert.locator("dd").nth(2)).toContainText("不要反复点");
  await expect(alert.getByRole("link", { name: "打开网页" })).toHaveAttribute("href", "https://www.baostock.com/blacklist");
  await expect(bar(page).getByRole("button", { name: "更新到今天" })).toHaveCount(0); // 继续 is that
  await page.goto("#/data");
  await expect(alert.locator("strong")).toHaveText("12-14 11:30 更新没有做完");
  await again(page).click();
  await expect(alert).toHaveCount(0);
  expect(started.map((s) => s.kind)).toEqual(["data_update", "data_update"]);
  Object.assign(jobs[0]!, failed("outdated", { number: "10001004" }));
  await expect(alert).toContainText("（10001004）");
  await expect(alert.getByRole("link")).toHaveCount(0);
  await alert.getByRole("button", { name: "知道了" }).click();
  await expect(alert).toHaveCount(0);
  await expect(bar(page).getByRole("button", { name: "更新到今天" })).toBeEnabled();
  expect(cancelled).toEqual([]);
});

test("an update cut short after a part of it was saved has the same card, with what the backend says it did", async ({ page }) => {
  const home = await homeOf(page);
  const jobs: Job[] = [];
  await replay(page, jobs, ({ kind }) => ({ id: 81, kind, home }));
  await status(page);
  const text = "已经更新到 2026-12-14，后面还有 3 个交易日没有更新。〔后端〕";
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { ok: true, status: "updated", text, data_version: 1, data_version_name: "v", previous_version: 1, days: ["2026-12-14"], waiting: null, proposed: 0, unresolved: 0, issues: {}, indexes: {}, problems: [], requests: 9, joined: 0, filled: [], stopped: { source: source("taken_over"), kept: { ...KEPT, last_day: "2026-12-14" } } } }));
  await page.goto("#/");
  await bar(page).getByRole("button", { name: "更新到今天" }).click();
  await expect(bar(page).getByRole("status", { name: "正在更新" })).toBeVisible();
  Object.assign(jobs[0]!, { state: "succeeded", ended_at: "2026-12-14T11:30:00" });
  const alert = bar(page).getByRole("alert");
  await expect(alert.locator("strong")).toHaveText(`12-14 11:30 ${text}`);
  await expect(alert).toContainText("登录被它挤掉了");
  await expect(alert).toContainText("到 2026-12-14 都在");
  await expect(again(page)).toBeEnabled();
});

test("history that BaoStock stopped: the bar leads to the data page, whose card says why and goes on; the stocks without all their bars are named there", async ({ page }) => {
  const home = await homeOf(page);
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home, ...waits("no_network") }];
  const { started, tried } = await replay(page, jobs, ({ kind }) => ({ id: 90, kind, home }));
  let missing: object | undefined;
  await status(page, () => (missing ? { missing } : {}));
  await page.goto("#/data");
  await expect(card(page).locator(".job-bar")).toContainText("找不到 BaoStock 的服务器，这台电脑多半没有联网。");
  await expect(card(page).locator(".job-bar")).toContainText("连上网以后，可以点“现在就试”。已经下载的都在。");
  await card(page).getByRole("button", { name: "现在就试" }).click();
  await expect.poll(() => tried).toEqual([71]);
  await page.goto("#/picks");
  await expect(bar(page).getByRole("status", { name: "后台补齐历史" })).toContainText("这台电脑多半没有联网");
  Object.assign(jobs[0]!, failed("day_limit", { next_at: new Date(Date.now() + 24 * 3600_000).toISOString() }), { kept: { ...KEPT, stocks: 30, of: 800 } });
  missing = { stocks: [{ code: "600000.SH", name: "浦发银行", first: "2026-12-01", last: "2026-12-11" }], count: 1 };
  await bar(page).getByRole("link", { name: "后台补齐历史停下了，去数据页看原因 ›" }).click();
  const alert = card(page).getByRole("alert");
  await expect(alert).toContainText("次数快到上限了");
  await expect(alert).toContainText("已经下载好 30 只股票（一共 800 只）");
  await expect(alert).toContainText(/明天 \d\d:\d\d 以后再点“继续”/);
  await expect(card(page).getByRole("note", { name: "没有取全的股票" })).toHaveText("有 1 只股票的行情没有取全：浦发银行（600000.SH）。以后每次更新都会自动再取。");
  await alert.getByRole("button", { name: "继续", exact: true }).click();
  await expect(card(page).locator(".job-bar")).toContainText("40%");
  expect(started).toEqual([{ kind: "data_backfill", request: {} }]);
});

test.describe("the first build", () => {
  test.use({ baseURL: EMPTY, allowConsole: [/status of 4(04|22)/] });

  test("before it starts: what not to do meanwhile, and that it takes days; then it waits, and once stopped its card goes on with it", async ({ page }) => {
    const saved = { step: "source", source: "baostock", years: 1, backfill: false, job_id: null as number | null };
    await page.route("**/api/setup_status", (r) => r.fulfill({ json: { home: "/还没有的/WeQuant", home_source: "config", has_data: false, needs_setup: true, setup: saved } }));
    await page.route("**/api/setup_save", (r) => r.fulfill({ json: { home: "/还没有的/WeQuant", home_source: "config", has_data: false, needs_setup: true, setup: saved } }));
    await page.route("**/api/data_use_home", (r) => r.fulfill({ json: { home: "/还没有的/WeQuant", previous: "/还没有的/WeQuant" } }));
    let days = 1;
    await page.route("**/api/data_build_estimate", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), calendar_days: days } }));
    const jobs: Job[] = [];
    const { started } = await replay(page, jobs, ({ kind }) => ({ id: 70 + started.length, kind }));
    await page.goto("#/setup");
    await expect(page.getByRole("note", { name: "下载期间" })).toContainText("家里别的电脑也不要");
    await expect(page.getByRole("note", { name: "要分几天" })).toHaveCount(0);
    days = 3;
    await page.reload();
    await expect(page.getByRole("note", { name: "要分几天" })).toContainText("大约要分 3 天下载");
    await page.getByRole("button", { name: "下一步", exact: true }).click();
    const build = page.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" });
    await expect(build).toContainText("40%");
    Object.assign(jobs[0]!, waits("no_connection"));
    await expect(build).toContainText("连不上 BaoStock 的服务器。");
    await expect(build.getByRole("button")).toHaveText(["现在就试", "‹ 上一步", "暂停"]);
    Object.assign(jobs[0]!, failed("too_many_missing", { missing: { stocks: [], count: 37 } }), { kept: { stocks: 763, of: 800, first_day: null, last_day: null } });
    const alert = page.getByRole("alert");
    await expect(alert).toContainText("800 只股票里有 37 只没有取到行情，缺得太多，没有做成数据。");
    await expect(alert).toContainText("已经下载好 763 只股票（一共 800 只），接着下载时不用重下。");
    await again(page).click();
    await expect(build).toContainText("40%");
    expect(started.map((s) => s.kind)).toEqual(["data_build", "data_build"]);
  });
});
