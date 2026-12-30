// 更新到今天 while history fills in behind: in the desktop app the update goes first, and the history stops for it and
// goes on by itself. The jobs are replayed in the browser (replayJobs.ts), so the tests hold against both versions; that
// the App really does so is backfill-rust.spec.ts's.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { givingWay, type Job, refusal, replay } from "./replayJobs";


const OLD = "D:\\旧数据";
const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const update = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
const going = (page: Page) => bar(page).getByRole("status", { name: "正在更新" });
const card = (page: Page) => page.getByRole("region", { name: "数据范围" });
const last = (page: Page) => bar(page).getByRole("status", { name: "上次更新" });

/** The jobs, an update being due and more stocks to be had; an update started from the page is the first of them and
 * waits for what runs. */
async function open(page: Page, jobs: Job[], hash = "#/") {
  await page.route("**/api/data_status", async (r) => {
    const status = await (await r.fetch()).json();
    const layer = { ...status.scope.layers[0], label: "沪深300", all: false, indexes: ["000300.SH"], stocks: [] };
    await r.fulfill({ json: { ...status, update_due: true, scope: { ...status.scope, layers: [layer] } } });
  });
  const home = await homeOf(page);
  const asked = await replay(page, jobs, ({ kind }) => {
    if (kind === "backtest") Object.assign(jobs[0]!, givingWay("补", "回测"), { state: "queued", position: 1 });
    if (kind !== "data_update") return { id: 90 + jobs.length, kind, home };
    for (const j of jobs) if (j.state !== "failed") Object.assign(j, givingWay(j.kind === "data_extend" ? "扩大" : "补"));
    return { id: 80 + jobs.length, kind, home, state: "queued", position: 1, fraction: 0 };
  });
  await page.goto(hash);
  return asked;
}
/** The first job has stopped and waits; the update runs. */
const waits = (jobs: Job[]) => {
  Object.assign(jobs[1]!, { state: "queued", position: 1 });
  Object.assign(jobs[0]!, { state: "running", stage: "start", position: null, fraction: 0.1 });
};
const TAKEN = "BaoStock 的登录被别的程序挤掉了，请关掉那个程序再继续。〔后端〕";
const error = { exit: 4, name: "UNREACHABLE", message: "x", detail: [{ code: "source_unreachable", message: "x", loc: [], path: [], position: null, hint: TAKEN }], complete: true };
const failed = (ended_at: string) => ({ state: "failed" as const, stage: "failed", params: { reason: TAKEN }, position: null, ended_at, error });

for (const [kind, name, what, title, stopping] of [
  ["data_backfill", "后台补齐历史", "补", "后台补齐会先停下，更新完自动接着补", "正在停下后台补齐，马上开始更新"],
  ["data_extend", "扩大数据范围", "扩大", "扩大范围会先停下，更新完自动接着做", "正在停下扩大范围，马上开始更新"],
] as const)
  test(`${name} stops for the update, says that it waits for it, and goes on after it`, async ({ page }) => {
    const jobs: Job[] = [{ id: 71, kind, home: await homeOf(page), fraction: 0.38, params: { first_year: 2017, last_year: 2019 } }];
    const { started } = await open(page, jobs, "#/data");
    const fill = bar(page).getByRole("status", { name, exact: true });
    const inCard = card(page).locator(".job-bar");
    await expect(fill).toContainText("2017–2019 年 · ");
    await expect(inCard).toContainText("正在补 2017–2019 年");
    await expect(update(page)).toHaveAttribute("title", title);
    await update(page).click();
    // It saves what it has first: with all stocks that takes a while, which is said only then.
    await expect(going(page)).toHaveText(stopping);
    await expect(update(page)).toHaveCount(0);
    await expect(going(page)).toHaveText(`${stopping}（正在保存已补上的部分）`, { timeout: 8000 });
    waits(jobs);
    await expect(going(page)).toContainText("正在更新 · ");
    await expect(bar(page)).toContainText("10%");
    // Its place in the queue says nothing here, nor the years it is not at.
    await expect(fill).toContainText(`${name} · 先更新到今天，做完接着${what}38%`);
    await expect(fill.getByRole("button", { name: "暂停" })).toBeEnabled();
    await expect(inCard).toContainText(`先更新到今天，做完接着${what}`);
    await expect(inCard).not.toContainText("正在补");
    await expect(inCard.getByRole("button", { name: "暂停" })).toBeEnabled();
    // The update is done: the history goes on, which is all there is to say.
    Object.assign(jobs[0]!, { state: "cancelled", ended_at: "2026-12-24T10:00:00Z" });
    Object.assign(jobs[1]!, { state: "running", stage: "start", position: null, params: { first_year: 2017, last_year: 2019 } });
    await expect(going(page)).toHaveCount(0);
    await expect(fill).toContainText("2017–2019 年 · ");
    await expect(bar(page)).not.toContainText("停下了");
    expect(started).toEqual([{ kind: "data_update", request: {} }]);
  });

test("the history stops for a backtest too, says that it waits for it, and goes on after it", async ({ page }) => {
  const strategy = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
  const { id } = await (await page.request.post("api/strategy_save", { data: { name: "e2e-first-backtest", strategy } })).json();
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: await homeOf(page), fraction: 0.38, params: { first_year: 2017, last_year: 2019 } }];
  await open(page, jobs, `#/backtest?use=${id}`);
  const fill = bar(page).getByRole("status", { name: "后台补齐历史", exact: true });
  await expect(fill).toContainText("2017–2019 年 · ");
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(fill).toContainText("先回测，做完接着补");
  Object.assign(jobs[0]!, { state: "cancelled", ended_at: "2026-12-24T10:00:00Z" });
  Object.assign(jobs[1]!, { state: "running", stage: "start", position: null, params: { first_year: 2017, last_year: 2019 } });
  await expect(fill).toContainText("2017–2019 年 · ");
});

test("in Python the update cannot start while the history fills in, and the button says why", async ({ page }) => {
  await open(page, [{ id: 71, kind: "data_backfill" }]);
  await expect(update(page)).toBeDisabled();
  await expect(update(page)).toHaveAttribute("title", "后台正在下载数据，BaoStock 一次只允许一个连接；暂停后再更新");
});

test("from the click on, the update cannot be started a second time, also before its first news", async ({ page }) => {
  const jobs: Job[] = [];
  const { started } = await open(page, jobs);
  // The job is started and listed, and no news of it comes: neither its events, nor what the page asks for instead.
  for (const url of [/\/api\/jobs\/\d+\/events\?/, "**/api/jobs_show"]) await page.route(url, () => undefined);
  await update(page).evaluate((button) => {
    // Timers come late, as on a busy machine: whatever takes the button away only then leaves it for several frames.
    const timer = window.setTimeout.bind(window);
    Object.assign(window, { setTimeout: (run: () => void, ms = 0) => timer(run, ms + 100) });
    // Each frame drawn since the click that still had the button to click, and whether jobs_start had answered by then.
    const usable: string[] = [];
    Object.assign(window, { __usable: usable });
    let [frame, answered] = [0, false];
    const real = window.fetch;
    window.fetch = (...asked) =>
      real(...asked).finally(() => {
        answered ||= String(asked[0]).endsWith("/jobs_start");
      });
    const look = () => {
      frame++;
      const buttons = [...document.querySelectorAll<HTMLButtonElement>(".statusbar button")];
      if (buttons.some((b) => b.textContent === "更新到今天" && !b.disabled)) usable.push(`frame ${frame}, ${answered ? "answered" : "not answered yet"}`);
      requestAnimationFrame(look);
    };
    button.addEventListener("click", () => requestAnimationFrame(look));
  });
  await update(page).click();
  await expect(going(page)).toBeVisible();
  await expect(update(page)).toHaveCount(0);
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => (window as unknown as { __usable: string[] }).__usable)).toEqual([]);
  await expect(bar(page).getByRole("button", { name: "取消" })).toBeEnabled();
  expect(started).toEqual([{ kind: "data_update", request: {} }]);
});

for (const [kind, said, on] of [
  ["data_backfill", "后台补齐也停下了，去数据页继续 ›", "继续补齐"],
  ["data_extend", "扩大范围也停下了，去数据页继续 ›", "继续扩大"],
] as const)
  test(`another program took the login: the update fails, ${kind} does not go on, and every page says both until it is carried on`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 420 }); // the card is below what the data page shows at first
    const HERE = await homeOf(page);
    const jobs: Job[] = [{ id: 71, kind, home: HERE, request: kind === "data_extend" ? { scope: { all: false, indexes: [], stocks: ["600000.SH"] }, pool_name: "名单" } : {} }];
    await open(page, jobs);
    await update(page).click();
    await expect(going(page)).toBeVisible();
    waits(jobs);
    await expect(going(page)).toContainText("正在更新");
    Object.assign(jobs[1]!, failed("2026-12-24T10:00:00Z"));
    Object.assign(jobs[0]!, failed("2026-12-24T10:00:00Z"));
    const link = bar(page).getByRole("link", { name: said });
    await expect(last(page)).toContainText("更新失败");
    await expect(link).toBeVisible();
    // On another page it is still said, together.
    await page.goto("#/backtest");
    await expect(last(page)).toContainText("更新失败");
    await expect(update(page)).toBeEnabled();
    await link.click();
    // The data page, at the card that says why and carries it on.
    await expect(page).toHaveURL(/#\/data\?scope=1$/);
    await expect(card(page)).toBeInViewport({ ratio: 0.5 });
    expect(await card(page).evaluate((element) => element.getBoundingClientRect().top + scrollY - innerHeight)).toBeGreaterThan(0);
    await expect(card(page).getByRole("alert")).toContainText(TAKEN);
    await card(page).getByRole("button", { name: on }).click();
    await expect(card(page).locator(".job-bar")).toContainText("40%");
    await expect(link).toHaveCount(0);
    // The update is still to be done.
    await expect(last(page)).toContainText("更新失败");
    await last(page).getByRole("button", { name: "知道了" }).click();
    await expect(last(page)).toHaveCount(0);
  });

test("that the history stopped with the update is not said once the user updates again, nor when WeQuant is opened again", async ({ page }) => {
  const HERE = await homeOf(page);
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: HERE }];
  await open(page, jobs);
  await update(page).click();
  await expect(going(page)).toBeVisible();
  Object.assign(jobs[1]!, failed("2026-12-24T10:00:00Z"));
  Object.assign(jobs[0]!, failed("2026-12-24T10:00:00Z"));
  const link = bar(page).getByRole("link", { name: /停下了/ });
  await expect(link).toBeVisible();
  await page.reload();
  await expect(update(page)).toBeEnabled();
  await expect(bar(page)).toContainText("本地最新交易日");
  await page.waitForTimeout(300);
  await expect(link).toHaveCount(0);
  await expect(last(page)).toHaveCount(0);
  // The next one stops nothing and fails too.
  await update(page).click();
  await expect(going(page)).toBeVisible();
  Object.assign(jobs[0]!, failed("2026-12-24T11:00:00Z"));
  await expect(last(page)).toContainText("更新失败");
  await expect(link).toHaveCount(0);
});

test("the update saved the days, and only then the login was taken: its sentence, and that the history stopped", async ({ page }) => {
  const text = "更新完成：新增 1 个交易日，数据到 2026-12-23。新的交易日已经存好，但新调入成分股的历史还没有补完。〔后端〕";
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: await homeOf(page) }];
  await page.route("**/api/jobs_result", (r) =>
    r.fulfill({ json: { ok: true, status: "updated", text, data_version: 2, data_version_name: "20261223.1", previous_version: 1, days: ["2026-12-23"], waiting: null, proposed: 0, unresolved: 0, issues: {}, indexes: {}, problems: [], requests: 9, joined: 0 } }),
  );
  await open(page, jobs);
  await update(page).click();
  await expect(going(page)).toBeVisible();
  Object.assign(jobs[1]!, failed("2026-12-24T10:00:00Z"));
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1, position: null, ended_at: "2026-12-24T10:00:00Z" });
  await expect(bar(page).getByText(text)).toBeVisible();
  await expect(bar(page).getByRole("link", { name: "后台补齐也停下了，去数据页继续 ›" })).toBeVisible();
});

test("the history of another folder stops for the update too: its line says that it waits, and where to carry it on when it did not go on", async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: OLD, fraction: 0.38 }];
  await open(page, jobs);
  const line = page.getByRole("status", { name: "另一个数据文件夹的任务" });
  await expect(line).toContainText("另一个数据文件夹正在补齐历史 · 38%");
  await update(page).click();
  await expect(going(page)).toHaveText("正在停下后台补齐，马上开始更新");
  waits(jobs);
  await expect(going(page)).toContainText("正在更新 · ");
  await expect(line).toContainText(`另一个数据文件夹的补齐历史 · 先更新到今天，做完接着补${OLD}`);
  await expect(line.getByRole("button", { name: "暂停" })).toBeEnabled();
  Object.assign(jobs[1]!, failed("2026-12-24T10:00:00Z"));
  Object.assign(jobs[0]!, failed("2026-12-24T10:00:00Z"));
  await expect(last(page)).toContainText("更新失败");
  await expect(page.getByRole("status", { name: "另一个数据文件夹停下的任务" })).toHaveText(`补齐历史也停下了。要继续，请先在数据页改用 ${OLD}`);
  await expect(line).toHaveCount(0);
  await expect(bar(page).getByRole("link", { name: /停下了/ })).toHaveCount(0); // there is nothing to carry on on the data page here
});

test("of two that wait here, the bar shows the one whose turn is next, wherever it is in the list", async ({ page }) => {
  const home = await homeOf(page);
  const wait = (what: "补" | "扩大", position: number) => ({ home, state: "queued" as const, position, ...givingWay(what) });
  await open(page, [{ id: 71, kind: "data_backfill", ...wait("补", 2) }, { id: 72, kind: "data_extend", ...wait("扩大", 1) }]);
  await expect(bar(page).getByRole("status", { name: "扩大数据范围", exact: true })).toBeVisible();
  await expect(bar(page).getByRole("status", { name: "后台补齐历史" })).toHaveCount(0);
});

test("another folder with a long path: its middle is left out, the whole one is on hover, and the button stays beside it", async ({ page }) => {
  const deep = `/home/someone/${"一个名字很长的文件夹/".repeat(16)}旧数据`;
  await page.setViewportSize({ width: 1024, height: 700 });
  const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: deep, state: "queued", position: 1, ...givingWay("补") }];
  await open(page, jobs);
  const line = page.getByRole("status", { name: "另一个数据文件夹的任务" });
  const path = line.locator(".path");
  await expect(path).toHaveText(/^\/home\/someone\/.+….+\/旧数据$/);
  await expect(path).toHaveAttribute("title", deep);
  const [text, button, whole] = await Promise.all([line.locator("span").first().boundingBox(), line.getByRole("button", { name: "暂停" }).boundingBox(), bar(page).boundingBox()]);
  expect(Math.abs(text!.y + text!.height / 2 - (button!.y + button!.height / 2))).toBeLessThan(4); // one line
  expect(button!.x + button!.width).toBeLessThan(whole!.x + whole!.width);
});

test("WeQuant closed while the history waited for the update: opened again neither goes on by itself, and only the data page offers the history", async ({ page }) => {
  const home = await homeOf(page);
  const stopped = { home, state: "cancelled" as const, stage: "interrupted", ended_at: "2026-12-24T10:00:00Z" };
  const { started } = await open(page, [{ id: 81, kind: "data_update", ...stopped }, { id: 71, kind: "data_backfill", ...stopped }], "#/data");
  await expect(card(page)).toContainText("补齐已暂停，已经补上的部分保留。");
  await expect(card(page).getByRole("button", { name: "继续补齐" })).toBeEnabled();
  await expect(update(page)).toBeEnabled();
  await expect(going(page)).toHaveCount(0);
  await expect(bar(page)).not.toContainText(/停下|暂停|补齐/);
  expect(started).toEqual([]);
});

test.describe("refused", () => {
  test.use({ allowConsole: [/status of 409/] });

  test("an update that cannot start says so, and the history goes on as it was", async ({ page }) => {
    const jobs: Job[] = [{ id: 71, kind: "data_backfill", home: await homeOf(page) }];
    await open(page, jobs);
    await page.route("**/api/jobs_start", (r) => r.fulfill({ status: 409, json: refusal(5, "LOCKED", "locked", "数据正在被别的程序使用。〔后端〕") }));
    await update(page).click();
    await expect(bar(page).getByRole("alert")).toContainText("数据正在被别的程序使用。〔后端〕");
    await expect(update(page)).toBeEnabled();
    await expect(bar(page).getByRole("status", { name: "后台补齐历史" })).toContainText("40%");
  });
});
