// Which data folder a background job works on: a job stays with its folder when another one is chosen (the desktop app;
// the jobs of the Python version name none, and are of the folder in use). Every job here is replayed in the browser,
// so nothing is downloaded or computed, and the tests hold against both versions.
import type { Page } from "@playwright/test";
import { expect, rust, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { another, ANOTHER, type Job, refusal, replay, unreadable, UNREADABLE } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");
const EMPTY = process.env.WQ_EMPTY_URL ?? "";

const OLD = "D:\\旧数据";
const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;
/** The data status, an update being due. */
const updateDue = (page: Page) => page.route("**/api/data_status", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), update_due: true } }));
const elsewhere = (page: Page) => page.getByRole("status", { name: "另一个数据文件夹的任务" });
const stopped = (page: Page) => page.getByRole("status", { name: "另一个数据文件夹停下的任务" });
const scope = (page: Page) => page.getByRole("region", { name: "数据范围" });

/** Two folders of data to choose from, the page's own answers but for which one is in use; the last chosen one is. */
async function folders(page: Page, HERE: string, THERE: string) {
  const state = { home: HERE };
  for (const op of ["setup_status", "data_status"]) await page.route(`**/api/${op}`, async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), home: state.home } }));
  await page.route("**/api/data_use_home", (r) => {
    const previous = state.home;
    state.home = r.request().postDataJSON().path as string;
    return r.fulfill({ json: { home: state.home, previous } });
  });
  const row = (path: string) => ({ name: path.split("/").at(-1), path, is_wequant_home: true, size_bytes: 1024 });
  await page.route("**/api/fs_places", (r) => r.fulfill({ json: { rows: [] } }));
  await page.route("**/api/fs_list", (r) => {
    const path = r.request().postDataJSON().path as string;
    const parent = path === "/上一级";
    return r.fulfill({ json: { path, parent: parent ? null : "/上一级", dirs: parent ? [row(HERE), row(THERE)] : [], free_bytes: 1e12, hidden: 0 } });
  });
  const location = page.getByRole("region", { name: "存储位置" });
  const choose = async (path: string) => {
    await location.getByRole("button", { name: "更改位置…" }).click();
    const picker = page.getByRole("dialog", { name: "选择数据存放的文件夹" });
    await picker.getByLabel("文件夹路径").fill(path);
    await picker.getByLabel("文件夹路径").press("Enter");
    await expect(picker.getByLabel("文件夹路径")).toHaveValue(path);
    await picker.getByRole("button", { name: "选择这个文件夹" }).click();
  };
  return { state, location, choose };
}

const PICKER = ["fs_list", "fs_places"] as const;
test("a history filling in in another folder has its own line, with the folder and how far it is; no card of this folder takes it for its own; paused there, it says where to carry on", async ({ page }) => {
  const jobs: Job[] = [
    { id: 71, kind: "data_backfill", home: OLD, params: { first_year: 2017, last_year: 2019 } },
    { id: 72, kind: "backtest", home: OLD, state: "queued", position: 1 },
    { id: 73, kind: "data_extend", home: OLD, state: "queued", position: 2 },
  ];
  const { cancelled } = await replay(page, jobs);
  await updateDue(page);
  await page.goto("#/data");
  const line = elsewhere(page);
  await expect(line).toContainText("另一个数据文件夹正在补齐历史 · 40%");
  await expect(line.locator(".path")).toHaveText(OLD);
  await expect(line).toContainText("还有 2 个在等");
  await expect(page.getByRole("status", { name: "后台补齐历史" })).toHaveCount(0);
  await expect(page.getByRole("status", { name: "扩大数据范围", exact: true })).toHaveCount(0);
  await expect(scope(page)).toContainText("有日线的股票");
  await expect(scope(page).locator(".job-bar")).toHaveCount(0);
  // Paused: the next one's turn; the note says where the paused one is carried on, and nothing offers to do it here.
  await line.getByRole("button", { name: "暂停" }).click();
  await expect(stopped(page)).toHaveText(`已暂停。要继续，请先在数据页改用 ${OLD}`);
  expect(cancelled).toEqual([71]);
  await expect(line).toContainText("另一个数据文件夹的回测在排队");
  await expect(line).toContainText("还有 1 个在等");
  await expect(scope(page)).not.toContainText("已暂停");
  // What loses its work when stopped is cancelled, not paused, and is not carried on.
  await line.getByRole("button", { name: "取消" }).click();
  await expect(stopped(page)).toHaveText(`已取消回测：${OLD}`);
  await expect(line).toContainText("另一个数据文件夹的扩大数据范围在排队");
  await expect(line).not.toContainText("在等");
  await line.getByRole("button", { name: "暂停" }).click();
  await expect(line).toHaveCount(0);
});

test("no update starts here while another folder is built or updated, and the button says so; the history and the widening there stop for it, and what downloads nothing does not hold it", async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_build", home: OLD }];
  await replay(page, jobs);
  await updateDue(page);
  const update = page.getByRole("button", { name: "更新到今天" });
  // From page to page: each reads the jobs again.
  for (const [kind, said, hash, title] of [
    ["data_build", "首次建库", "#/", "另一个数据文件夹正在首次建库，等它做完或暂停后再更新"],
    ["data_backfill", "补齐历史", "#/data", "后台补齐会先停下，更新完自动接着补"],
    ["data_update", "每日更新", "#/", "另一个数据文件夹正在更新，等它做完再更新"],
    ["data_extend", "扩大数据范围", "#/data", "扩大范围会先停下，更新完自动接着做"],
    ["backtest", "回测", "#/", null],
  ] as const) {
    jobs[0]!.kind = kind;
    await page.goto(hash);
    await expect(elsewhere(page)).toContainText(`另一个数据文件夹正在${said} · 40%`);
    await expect(update).toBeEnabled({ enabled: !(kind === "data_build" || kind === "data_update") });
    if (title === null) await expect(update).not.toHaveAttribute("title");
    else await expect(update).toHaveAttribute("title", title);
  }
});

test("a build in another folder is said too, on every page, and paused it says where it is carried on; what this folder's own build still adds has its place in the bar, and no update starts beside it", doesNotNeed("screen", "runs_show"), async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "data_build", home: OLD, fraction: 0.07 }];
  await replay(page, jobs);
  await updateDue(page);
  await page.goto("#/backtest");
  await expect(elsewhere(page)).toContainText("另一个数据文件夹正在首次建库 · 7%");
  await elsewhere(page).getByRole("button", { name: "暂停" }).click();
  await expect(stopped(page)).toHaveText(`已暂停。要继续，请在数据页的“更改位置”里选 ${OLD}`);
  Object.assign(jobs[0]!, { state: "running", home: await homeOf(page), stage: "update_merge" });
  await page.goto("#/data");
  const own = page.getByRole("status", { name: "首次建库", exact: true });
  await expect(own).toContainText("首次建库 · 正在检查和合并新数据");
  await expect(own).toContainText("7%");
  await expect(elsewhere(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "更新到今天" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "更新到今天" })).toHaveAttribute("title", "正在首次建库，建好后再更新");
});

test("a job that ends while another page is open: the pages read the data again, once, whether anything there follows it or not; a backtest's end leaves the data as it is", async ({ page }) => {
  const home = await homeOf(page);
  const jobs: Job[] = [
    { id: 60, kind: "data_backfill", home, state: "succeeded", fraction: 1 }, // ended before
    { id: 71, kind: "data_backfill", home },
    { id: 72, kind: "data_relocate", home, state: "queued", position: 1 },
    { id: 73, kind: "backtest", home, state: "queued", position: 2 },
    { id: 74, kind: "data_build", home: OLD, state: "queued", position: 3 },
  ];
  await replay(page, jobs);
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { home, previous: OLD, mode: "move", files: 3, bytes: 9, renamed: true, seconds: 0, left_behind: [] } }));
  let reads = 0; // that came back: one a page left behind is asked for again on the next
  page.on("requestfinished", (r) => void (r.url().endsWith("/api/data_status") && reads++));
  // The jobs are listed once the data is read: asked for again before that, the two reads would be one.
  const read = page.waitForResponse("**/api/data_status").then((r) => r.finished());
  await page.route("**/api/jobs_list", (r) => read.then(() => r.fallback()));
  await page.goto("#/");
  await expect(page.getByRole("status", { name: "后台补齐历史" })).toContainText("40%");
  await page.waitForTimeout(400);
  expect(reads).toBe(1);
  // Followed by the status bar.
  Object.assign(jobs[1]!, { state: "succeeded", fraction: 1 });
  await expect(page.getByRole("status", { name: "后台补齐历史" })).toHaveCount(0);
  await expect.poll(() => reads).toBe(2);
  // Followed by nothing on this page: noticed on the next one.
  Object.assign(jobs[2]!, { state: "succeeded", fraction: 1, position: null });
  await page.goto("#/strategy?view=list");
  await expect.poll(() => reads).toBe(3);
  // Neither changes this folder's data.
  for (const [job, hash] of [[jobs[3]!, "#/"], [jobs[4]!, "#/strategy?view=list"]] as const) {
    Object.assign(job, { state: "succeeded", fraction: 1, position: null });
    const listed = page.waitForResponse("**/api/jobs_list");
    await page.goto(hash);
    await listed;
    await page.waitForTimeout(400);
    expect(reads).toBe(3);
  }
});

test("both folders have a job of one kind: the one of the folder in use is shown in its place, though the other one runs before it", doesNotNeed("screen", "runs_show"), async ({ page }) => {
  const home = await homeOf(page);
  const request = { path: "/空的", mode: "copy" };
  const jobs: Job[] = [
    { id: 71, kind: "data_update", home: OLD, request },
    { id: 72, kind: "data_update", home, request, state: "queued", stage: "queued", params: { position: 1 }, position: 1, fraction: 0.01 },
  ];
  await replay(page, jobs);
  const bar = page.getByRole("region", { name: "数据状态" });
  await page.goto("#/");
  await expect(elsewhere(page)).toContainText("另一个数据文件夹正在每日更新 · 40%");
  await expect(elsewhere(page)).not.toContainText("在等");
  await expect(bar.getByRole("status", { name: "正在更新" })).toContainText("排在第 1 位");
  // Each kind on the page that shows it.
  for (const [kind, said, hash, own] of [
    ["data_backfill", "补齐历史", "#/data", bar.getByRole("status", { name: "后台补齐历史" })],
    ["backtest", "回测", "#/backtest", page.getByRole("region", { name: "正在回测" })],
    ["data_relocate", "", "#/data", page.getByRole("region", { name: "存储位置" }).getByRole("status", { name: "正在复制数据" })],
  ] as const) {
    for (const job of jobs) job.kind = kind;
    await page.goto(hash);
    await expect(elsewhere(page)).toContainText(new RegExp(`另一个数据文件夹正在.*${said} · 40%`));
    await expect(own).toContainText(rust && kind === "data_relocate" ? "前面还有任务，做完就开始。" : "排在第 1 位");
  }
});

test("a history started here goes on in its folder when another one is chosen: the choice says so, the card is the new folder's, and paused it can be carried on once its folder is chosen again", doesNotNeed(...PICKER), async ({ page }) => {
  const HERE = await homeOf(page);
  const THERE = "/别处/数据";
  const first = (await (await page.request.post("api/data_calendar", { data: {} })).json()).first as string;
  test.skip(first.slice(0, 4) <= "2000", "the demo data already starts in 2000");
  const jobs: Job[] = [{ id: 60, kind: "data_backfill", state: "cancelled", stage: "interrupted", home: THERE }];
  await replay(page, jobs, ({ kind }) => ({ id: 81, kind, home: state.home }));
  const { state, location, choose } = await folders(page, HERE, THERE);
  const use = async (path: string) => {
    await choose(path);
    await expect(change).toBeVisible();
  };
  const staying = location.getByRole("note", { name: "没做完的任务" });
  const change = location.getByRole("button", { name: /^(切换过去|直接改用)$/ }); // Python's word, and the App's

  await page.goto("#/data");
  await scope(page).getByRole("button", { name: /^补齐更早的历史/ }).click();
  await expect(scope(page).locator(".job-bar")).toContainText("40%");
  await use(THERE);
  await expect(staying).toHaveText("没做完的任务会在原来的文件夹里继续。");
  await change.click();
  await expect(location.locator(".loc-path")).toHaveText(THERE);
  // The page is the same one, and it was its own card that started the job; it now shows the new folder's, paused there.
  await expect(elsewhere(page).locator(".path")).toHaveAttribute("title", HERE); // too long, maybe, to be shown whole
  await expect(scope(page)).toContainText("补齐已暂停，已经补上的部分保留。");
  await expect(scope(page).getByRole("button", { name: "继续补齐" })).toBeEnabled();
  await expect(scope(page).locator(".job-bar")).toHaveCount(0);
  await expect(page.getByRole("status", { name: "后台补齐历史" })).toHaveCount(0);
  await elsewhere(page).getByRole("button", { name: "暂停" }).click();
  await expect(stopped(page).locator(".path")).toHaveAttribute("title", HERE);
  // Back in its folder, with nothing left to do anywhere else.
  await use(HERE);
  await expect(staying).toHaveCount(0);
  await change.click();
  await expect(scope(page)).toContainText("补齐已暂停，已经补上的部分保留。");
  await expect(scope(page).getByRole("button", { name: "继续补齐" })).toBeEnabled();
  await expect(stopped(page)).toHaveCount(0);
});

for (const [name, home] of [["names its folder", true], ["names no folder", false]] as const)
  test(`a history paused before the page opened (its job ${name}) can be carried on from the data page, and only there; the data is read once`, async ({ page }) => {
    const jobs: Job[] = [
      { id: 71, kind: "data_backfill", state: "succeeded" },
      { id: 75, kind: "data_backfill", state: "cancelled", stage: "interrupted", params: { more: "" } },
    ].map((j) => ({ ...j, state: j.state as Job["state"], ...(home ? { home: "" } : {}) }));
    if (home) for (const j of jobs) j.home = await homeOf(page);
    const { started } = await replay(page, jobs, ({ kind }) => ({ id: 90, kind, home: jobs[0]!.home }));
    // The job is known after the rest of the page: one that had ended before is no reason to read that again.
    await page.route(/\/api\/jobs\/\d+\/events\?/, async (r) => {
      await new Promise((done) => setTimeout(done, 600));
      await r.fallback();
    });
    let reads = 0;
    page.on("request", (r) => void (r.url().endsWith("/api/data_status") && reads++));
    await page.goto("#/data");
    await expect(scope(page)).toContainText("补齐已暂停，已经补上的部分保留。");
    await expect(page.getByRole("region", { name: "数据状态" })).not.toContainText("暂停");
    await page.waitForTimeout(500);
    expect(reads).toBe(1);
    await scope(page).getByRole("button", { name: "继续补齐" }).click();
    await expect(scope(page).locator(".job-bar")).toContainText("40%");
    expect(started).toEqual([{ kind: "data_backfill", request: {} }]);
    // It fails: what it had committed is read all the same. Why is said here, also when the user comes back later, and
    // it can be carried on.
    const before = reads;
    const hint = "BaoStock 的登录被别的程序挤掉了，请关掉那个程序再继续。〔后端〕";
    Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-14T11:30:00", error: { exit: 4, name: "UNREACHABLE", message: "x", detail: [{ code: "logged_out", message: "x", loc: [], path: [], position: null, hint }], complete: true } });
    await expect.poll(() => reads).toBe(before + 1);
    for (const again of [false, true]) {
      if (again) await page.reload();
      const why = scope(page).getByRole("alert");
      await expect(why.locator("strong")).toHaveText("12-14 11:30 没有完成，已经补上的部分保留");
      await expect(why).toContainText(hint);
      await expect(scope(page)).not.toContainText("已暂停");
      await expect(scope(page).getByRole("button", { name: "继续补齐" })).toBeEnabled();
    }
  });

test("an extension that failed says why on the data page, also when the user comes back later, and goes on as it was asked for; once the data holds every stock it says nothing", async ({ page }) => {
  const request = { scope: { all: false, indexes: ["000905.SH"], stocks: [] }, pool_name: null };
  const hint = "连不上 BaoStock，请检查网络。〔后端〕";
  const jobs: Job[] = [{ id: 71, kind: "data_extend", state: "failed", stage: "failed", request, ended_at: "2026-12-14T11:30:00", error: refusal(4, "UNREACHABLE", "x", hint) }];
  const { started } = await replay(page, jobs, (body) => ({ id: 90, ...body }));
  let every = false;
  await page.route("**/api/data_status", async (r) => {
    const status = await (await r.fetch()).json();
    const [layer] = status.scope.layers;
    const part = { ...layer, label: "沪深300", all: false, indexes: ["000300.SH"], stocks: [] };
    await r.fulfill({ json: every ? status : { ...status, scope: { ...status.scope, layers: [part] } } });
  });
  await page.goto("#/data");
  const why = scope(page).getByRole("alert");
  await expect(why.locator("strong")).toHaveText("12-14 11:30 没有完成，已经补上的部分保留");
  await expect(why).toContainText(hint);
  await expect(scope(page)).not.toContainText("已暂停");
  await scope(page).getByRole("button", { name: /^继续扩大/ }).click();
  await expect(scope(page).locator(".job-bar")).toContainText("40%");
  await expect(why).toHaveCount(0);
  expect(started).toEqual([{ kind: "data_extend", request }]);
  Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-14T12:00:00", error: refusal(4, "UNREACHABLE", "x", hint) });
  await expect(why).toContainText("12-14 12:00");
  every = true;
  await page.reload();
  await expect(scope(page)).toContainText("已包含沪深全部股票");
  await expect(why).toHaveCount(0);
});

test("a backtest ending in another folder opens nothing here", doesNotNeed("screen", "runs_show"), async ({ page }) => {
  const jobs: Job[] = [{ id: 71, kind: "backtest", home: OLD }];
  await replay(page, jobs);
  let results = 0;
  await page.route("**/api/jobs_result", (r) => {
    results++;
    return r.fulfill({ json: { run_id: "0".repeat(16) } });
  });
  await page.goto("#/backtest");
  await expect(elsewhere(page)).toContainText("另一个数据文件夹正在回测 · 40%");
  await expect(page.getByRole("region", { name: "正在回测" })).toHaveCount(0);
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  await expect(elsewhere(page)).toHaveCount(0);
  await expect(page).toHaveURL(/#\/backtest$/);
  expect(results).toBe(0);
});

test.describe("what a job did does not read", () => {
  test.use({ allowConsole: [/status of 404/] });

  test("an update: the data is read again all the same, and the status bar says so", async ({ page }) => {
    const jobs: Job[] = [];
    await replay(page, jobs, ({ kind }) => ({ id: 71, kind }));
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    await updateDue(page);
    await page.goto("#/data");
    await page.getByRole("button", { name: "更新到今天" }).click();
    await expect(page.getByRole("status", { name: "正在更新" })).toBeVisible();
    const again = page.waitForRequest("**/api/data_calendar");
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await again;
    const said = page.getByRole("region", { name: "数据状态" }).getByRole("alert");
    await expect(said.locator("strong")).toHaveText("任务做完了，结果读不出来");
    await expect(said).toContainText(UNREADABLE);
  });

  test("a backtest: the records are read again, and its strategy's latest run is shown in place of it", doesNotNeed("screen", "runs_show"), async ({ page }) => {
    const jobs: Job[] = [{ id: 71, kind: "backtest", request: { strategy: {} } }];
    await replay(page, jobs);
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    const first = page.waitForResponse("**/api/runs_list");
    await page.goto("#/backtest");
    await expect(page.getByRole("region", { name: "正在回测" })).toBeVisible();
    await (await first).finished(); // asked for again before that, the two would be one
    const again = page.waitForRequest("**/api/runs_list");
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await again;
    const said = page.getByRole("region", { name: "回测做完了" });
    await expect(said.getByRole("alert").locator("strong")).toHaveText("任务做完了，结果读不出来");
    await expect(said).toContainText("策略页的草稿：下面是它最近一次的回测");
    await expect(page).toHaveURL(/#\/backtest\?use=draft$/);
  });

  test("a copy of the data to another folder: every page is the new folder's, which is said", doesNotNeed(...PICKER), async ({ page }) => {
    const HERE = await homeOf(page);
    const jobs: Job[] = [];
    const { state, location, choose } = await folders(page, HERE, "/别处/数据");
    await replay(page, jobs, ({ kind, request }) => ({ id: 71, kind, request, home: HERE }));
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    await page.goto("#/data");
    await choose("/空的");
    await location.getByRole("button", { name: "开始复制" }).click();
    await expect(location.getByRole("status", { name: "正在复制数据" })).toContainText("40%");
    // Done: the folder in use is the new one, and the job, of the old one, is still this card's.
    state.home = "/空的";
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await expect(location.locator(".loc-path")).toHaveText("/空的");
    await expect(location.getByRole("status")).toHaveText("所有页面已经换成 /空的 的数据。");
    await expect(location.getByRole("alert").locator("strong")).toHaveText("任务做完了，结果读不出来");
    await expect(elsewhere(page)).toHaveCount(0);
  });
});

/** An update started from the page has ended with this result: the status bar. */
async function updated(page: Page, result: object) {
  const jobs: Job[] = [];
  await replay(page, jobs, ({ kind }) => ({ id: 71, kind }));
  const none = { data_version: 1, data_version_name: "20251231.1", previous_version: 1, days: [], waiting: null, proposed: 0, unresolved: 0, issues: {}, indexes: {}, problems: [], requests: 9, joined: 0 };
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { ...none, ...result } }));
  await updateDue(page);
  await page.goto("#/");
  await page.getByRole("button", { name: "更新到今天" }).click();
  await expect(page.getByRole("status", { name: "正在更新" })).toBeVisible();
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  return page.getByRole("region", { name: "数据状态" });
}

test("an update that saved the days but not the new members' history says its whole sentence", async ({ page }) => {
  const text = "更新完成：新增 1 个交易日，数据到 2026-12-22。新的交易日已经存好，但新调入成分股的历史还没有补完：BaoStock 连不上。下次更新会接着补";
  const bar = await updated(page, { ok: true, status: "updated", text, data_version: 2, data_version_name: "20261222.1", days: ["2026-12-22"] });
  await expect(bar.getByText(text)).toBeVisible();
  await expect(bar.getByRole("alert")).toHaveCount(0);
});

test("an update whose rows did not pass the checks is said as a failure, with everything that is wrong", async ({ page }) => {
  const text = "BaoStock 的数据没有通过检查，这次没有更新";
  const problems = ["600000.SH 2026-12-22: high 9.1 is below low 9.4", "000001.SZ 2026-12-22: volume is negative"];
  const bar = await updated(page, { ok: false, status: "rejected", text, problems });
  await expect(bar.getByRole("alert").locator("strong")).toHaveText(text);
  await expect(bar.getByRole("alert").getByRole("listitem")).toHaveText(problems);
});

test.describe("another WeQuant has the jobs", () => {
  test.use({ allowConsole: [/status of 422/] });

  test("a job that cannot be started or stopped for it says so where it was asked, and goes on", async ({ page }) => {
    const jobs: Job[] = [{ id: 71, kind: "data_backfill" }];
    await replay(page, jobs);
    for (const op of ["jobs_start", "jobs_cancel"]) await page.route(`**/api/${op}`, (r) => r.fulfill(another));
    await page.goto("#/data");
    const bar = page.getByRole("status", { name: "后台补齐历史" });
    await bar.getByRole("button", { name: "暂停" }).click();
    await expect(bar.getByRole("alert").locator("strong")).toHaveText("没有停下");
    await expect(bar.getByRole("alert")).toContainText(ANOTHER);
    await expect(bar).toContainText("40%");
    await expect(scope(page).getByRole("alert")).toHaveCount(0);
    // Not running any more: the same of a start.
    Object.assign(jobs[0]!, { state: "cancelled" });
    await scope(page).getByRole("button", { name: "继续补齐" }).click();
    await expect(scope(page).getByRole("alert").locator("strong")).toHaveText("没有开始");
    await expect(scope(page).getByRole("alert")).toContainText(ANOTHER);
  });
});

test.describe("the first-run setup", () => {
  test.skip(!EMPTY, "needs npm run e2e's empty serve (release shape)");
  test.use({ baseURL: EMPTY, allowConsole: [/status of 4(04|22)/] });

  const BUILD = "用 BaoStock 建最近 1 年的数据";
  const progress = (page: Page) => page.getByRole("status", { name: BUILD });
  /** The setup as it was left: at the build, its job 71; with has_data as the test says. Nothing is saved and no folder is
   * made. Its folder does not exist yet: the empty serve's own is another one after some tests, and may hold data. */
  async function atBuild(page: Page) {
    const status = { home: "/还没有的/WeQuant", home_source: "settings", has_data: false, needs_setup: true, setup: { step: "build", source: "baostock", years: 1, backfill: true, job_id: 71 } };
    for (const op of ["setup_status", "setup_save"]) await page.route(`**/api/${op}`, (r) => r.fulfill({ json: status }));
    await page.route("**/api/data_use_home", (r) => {
      const previous = status.home;
      status.home = r.request().postDataJSON().path as string;
      return r.fulfill({ json: { home: status.home, previous } });
    });
    return status;
  }

  test("a build left in another folder is not this folder's: it can be started here, and going back does not stop the other", async ({ page }) => {
    const status = await atBuild(page);
    const jobs: Job[] = [{ id: 71, kind: "data_build", home: OLD }];
    const { cancelled, started } = await replay(page, jobs, ({ kind }) => ({ id: 72, kind, home: status.home }));
    await page.goto("#/setup");
    await expect(page.getByRole("button", { name: "开始", exact: true })).toBeVisible();
    await expect(progress(page)).toHaveCount(0);
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await expect(page.getByRole("group", { name: "建最近几年" })).toBeVisible();
    expect(cancelled).toEqual([]);
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(progress(page)).toContainText("40%");
    expect(started.map((x) => x.kind)).toEqual(["data_build"]);
    // This folder's own: going back pauses it.
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await expect.poll(() => cancelled).toEqual([72]);
  });

  test("the build's folder is read as the one in use before the build starts in it", doesNotNeed(...PICKER), async ({ page }) => {
    const status = await atBuild(page);
    status.setup = { ...status.setup, step: "source", job_id: 0 };
    const order: string[] = [];
    await replay(page, [], ({ kind }) => {
      order.push("jobs_start");
      return { id: 72, kind, home: status.home };
    });
    await page.route("**/api/fs_places", (r) => r.fulfill({ json: { rows: [] } }));
    await page.route("**/api/fs_list", (r) => r.fulfill({ json: { path: r.request().postDataJSON().path, parent: null, dirs: [], free_bytes: 1e12, hidden: 0 } }));
    await page.goto("#/setup");
    await page.getByRole("button", { name: "浏览…" }).click();
    const picker = page.getByRole("dialog");
    await picker.getByLabel("文件夹路径").fill("/新的");
    await picker.getByLabel("文件夹路径").press("Enter");
    await expect(picker.getByLabel("文件夹路径")).toHaveValue("/新的");
    await picker.getByRole("button", { name: "选择这个文件夹" }).click();
    // Slow to answer: the build waits for it.
    await page.route("**/api/setup_status", async (r) => {
      await new Promise((done) => setTimeout(done, 400));
      await r.fulfill({ json: status });
      order.push(`in use: ${status.home}`);
    });
    await page.getByRole("button", { name: "下一步" }).click();
    await expect(progress(page)).toContainText("40%");
    expect(order.slice(0, 2)).toEqual(["in use: /新的", "jobs_start"]);
  });

  test("a build whose result does not read: with its data there the setup goes on to the history and says so until the next step", async ({ page }) => {
    const status = await atBuild(page);
    const jobs: Job[] = [{ id: 71, kind: "data_build" }];
    const { started } = await replay(page, jobs, ({ kind }) => ({ id: 72, kind }));
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    await page.goto("#/setup");
    await expect(progress(page)).toContainText("40%");
    Object.assign(status, { has_data: true, needs_setup: false });
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await expect(page.getByRole("status", { name: /^后台补全更早的历史/ })).toContainText("40%");
    expect(started.map((x) => x.kind)).toEqual(["data_backfill"]);
    const said = page.getByRole("alert");
    await expect(said.locator("strong")).toHaveText("任务做完了，结果读不出来");
    await expect(said).toContainText(UNREADABLE);
    await page.getByRole("button", { name: "先去用，让它在后台跑" }).click();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    await expect(said).toHaveCount(0);
  });

  test("a build whose result does not read, with no data there: the setup stays, says so and offers to try again", async ({ page }) => {
    await atBuild(page);
    const jobs: Job[] = [{ id: 71, kind: "data_build" }];
    const { started } = await replay(page, jobs, ({ kind }) => ({ id: 72, kind }));
    await page.route("**/api/jobs_result", (r) => r.fulfill(unreadable));
    await page.goto("#/setup");
    await expect(progress(page)).toContainText("40%");
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    await expect(page.getByRole("alert").locator("strong")).toHaveText("任务做完了，结果读不出来");
    expect(started).toEqual([]);
    await page.getByRole("button", { name: "再试一次" }).click();
    await expect(progress(page)).toContainText("40%");
    await expect(page.getByRole("alert")).toHaveCount(0);
    expect(started.map((x) => x.kind)).toEqual(["data_build"]);
  });
});
