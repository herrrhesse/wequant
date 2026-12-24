// The first-run setup around a build: once the first version is saved the data can be used, whatever becomes of the job
// after that; the history behind it may not start; and a build may be started from a folder with data, which stays as it
// is. The jobs and the folder in use are replayed (replayJobs.ts), the folders looked at are real ones.
import type { Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { expect, test, withApi } from "./fixtures";
import { another, ANOTHER, givingWay, type Job, replay } from "./replayJobs";

const EMPTY = process.env.WQ_EMPTY_URL ?? "";
test.skip(!withApi || !EMPTY, "needs npm run e2e's empty serve (release shape)");
test.use({ baseURL: EMPTY, allowConsole: [/status of 4(04|22)/] });

const SCRATCH = process.env.WQ_E2E_SCRATCH ?? "";
const BUILD = "用 BaoStock 建最近 1 年的数据";
const building = (page: Page) => page.getByRole("status", { name: BUILD });
const filling = (page: Page) => page.getByRole("status", { name: /^后台补全更早的历史/ });
const before = (page: Page) => page.getByRole("note", { name: "原来的数据" });
const next = (page: Page) => page.getByRole("button", { name: "下一步", exact: true });

/** The setup as it was left, and the folder in use; asked: what was written, in order. Nothing is really. */
async function setup(page: Page, given: { home?: string; has_data?: boolean; setup?: object }) {
  const status = { home: "/还没有的/WeQuant", home_source: "config", has_data: false, setup: { step: "build", source: "baostock", years: 1, backfill: true, job_id: 71 }, ...given };
  const asked: string[] = [];
  const answer = () => ({ ...status, needs_setup: !status.has_data });
  await page.route("**/api/setup_status", (r) => r.fulfill({ json: answer() }));
  await page.route("**/api/setup_save", (r) => {
    asked.push(`save ${(r.request().postDataJSON() as { step?: string }).step}`);
    return r.fulfill({ json: answer() });
  });
  await page.route("**/api/data_use_home", (r) => {
    const { path } = r.request().postDataJSON() as { path: string };
    asked.push(`use ${path}`);
    const previous = status.home;
    Object.assign(status, { home: path, has_data: path === given.home && !!given.has_data });
    return r.fulfill({ json: { home: path, previous } });
  });
  return { status, asked };
}

for (const [ended, state] of [["was stopped", "cancelled"], ["failed", "failed"]] as const)
  test(`a build that ${ended} once its first version was saved: the data is there, and the setup goes on to the history`, async ({ page }) => {
    const { status } = await setup(page, {});
    const jobs: Job[] = [{ id: 71, kind: "data_build", stage: "update_snapshot", params: { day_n: 1, days: 1, day: "2026-12-22", rows: 1, rows_total: 2 } }];
    const { started } = await replay(page, jobs, ({ kind }) => ({ id: 72, kind }));
    await page.goto("#/setup");
    await expect(building(page)).toContainText("正在下载行情：第 1/1 天");
    status.has_data = true;
    Object.assign(jobs[0]!, { state, stage: state, params: { reason: "断开了" } });
    await expect(page.getByText("数据已经建好。")).toBeVisible();
    await expect(page.getByText("已暂停")).toHaveCount(0);
    await expect(page.getByRole("alert")).toHaveCount(state === "failed" ? 1 : 0);
    await expect(page.getByRole("button", { name: /^(继续|再试一次|开始)$/ })).toHaveCount(0);
    await next(page).click();
    await expect(filling(page)).toContainText("40%");
    expect(started.map((x) => x.kind)).toEqual(["data_backfill"]);
  });

test("the history cannot start after the build: the setup goes on all the same and says why, and it can be started there or left", async ({ page }) => {
  const { status } = await setup(page, {});
  const jobs: Job[] = [{ id: 71, kind: "data_build" }];
  await replay(page, jobs, ({ kind }) => ({ id: 72, kind }));
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { status: "built", version: 1, version_name: "20261222.1", first: "2025-12-23", last: "2026-12-22", days: 243, requests: 9, seconds: 9, stocks: 5 } }));
  let refused = true;
  await page.route("**/api/jobs_start", (r) => (refused ? r.fulfill(another) : r.fallback()));
  await page.goto("#/setup");
  await expect(building(page)).toBeVisible();
  status.has_data = true;
  Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
  await expect(page.getByRole("alert").locator("strong")).toHaveText("没有开始");
  await expect(page.getByRole("alert")).toContainText(ANOTHER);
  await expect(page.getByText("更早的历史现在没有在补")).toBeVisible();
  // What was said goes when the user goes back, and comes again when it is refused again.
  await page.getByRole("button", { name: "‹ 上一步" }).click();
  await expect(page.getByText("2025-12-23 至 2026-12-22，243 个交易日")).toBeVisible();
  await expect(page.getByText("数据已经建好。")).toHaveCount(0); // said once
  await expect(page.getByRole("alert")).toHaveCount(0);
  await next(page).click();
  await expect(page.getByRole("alert")).toContainText(ANOTHER);
  await next(page).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await page.getByRole("button", { name: "‹ 上一步" }).click();
  refused = false;
  await page.getByRole("button", { name: "继续补全" }).click();
  await expect(filling(page)).toContainText("40%");
});

test("the history stops for an update while the setup shows it: it says that it waits, not the years it was at, and stays to be paused", async ({ page }) => {
  await setup(page, { has_data: true, setup: { step: "history", source: "baostock", years: 1, backfill: true, job_id: 72 } });
  const jobs: Job[] = [{ id: 72, kind: "data_backfill", home: "/还没有的/WeQuant", params: { first_year: 2017, last_year: 2021 } }];
  const { cancelled } = await replay(page, jobs);
  await page.goto("#/setup");
  await expect(filling(page)).toContainText("正在补 2017–2021 年");
  Object.assign(jobs[0]!, { ...givingWay("补"), state: "queued", position: 1 });
  await expect(filling(page)).toContainText("先更新到今天，做完接着补");
  await expect(filling(page)).toContainText("40%");
  await expect(filling(page)).not.toContainText("正在补");
  await expect(page.getByRole("button", { name: "先去用，让它在后台跑" })).toBeEnabled();
  await page.getByRole("button", { name: "暂停" }).click();
  await expect(page.getByText("补全更早的历史已暂停，已经补上的部分保留。")).toBeVisible();
  expect(cancelled).toEqual([72]);
});

const BUILT = { status: "built", version: 1, version_name: "20261222.1", first: "2025-12-23", last: "2026-12-22", days: 243, requests: 9, seconds: 9, stocks: 5 };
const DATES = "2025-12-23 至 2026-12-22，243 个交易日";
const TEXT = "名单里有 1 只股票 BaoStock 没有这段时间的数据：000005.SZ。〔后端〕";
const about = (page: Page) => page.getByRole("note", { name: "这次建库的说明" });

for (const backfill of [true, false])
  test(`what a build has to say besides its days is on the step after it${backfill ? "" : ", also without the history"}, until the user goes on`, async ({ page }) => {
    const { status } = await setup(page, { setup: { step: "build", source: "baostock", years: 1, backfill, job_id: 71 } });
    const jobs: Job[] = [{ id: 71, kind: "data_build" }];
    await replay(page, jobs, ({ kind }) => ({ id: 72, kind }));
    await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { ...BUILT, text: TEXT } }));
    await page.goto("#/setup");
    await expect(building(page)).toBeVisible();
    status.has_data = true;
    Object.assign(jobs[0]!, { state: "succeeded", fraction: 1 });
    if (backfill) await expect(filling(page)).toBeVisible();
    else await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    await expect(page.getByText(DATES)).toBeVisible();
    await expect(about(page)).toHaveText(TEXT);
    if (!backfill) return;
    await page.getByRole("button", { name: "先去用，让它在后台跑" }).click();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    await expect(about(page)).toHaveCount(0);
    await expect(page.getByText(DATES)).toHaveCount(0);
  });

test("a build that made no data says why, and stays where it can be tried again", async ({ page }) => {
  await setup(page, {});
  const why = "选的股票在这段时间里 BaoStock 一根日线都没有：请换一些股票再建库";
  await replay(page, [{ id: 71, kind: "data_build", state: "succeeded", fraction: 1 }]);
  await page.route("**/api/jobs_result", (r) => r.fulfill({ json: { status: "not_published", days: 0, requests: 9, seconds: 9, text: why } }));
  await page.goto("#/setup");
  await expect(about(page)).toHaveText(why);
  await expect(page.getByRole("button", { name: "再试一次" })).toBeVisible();
  await expect(next(page)).toHaveCount(0);
});

test("back from the history that fills in: the build's step says its data is there, and neither going back nor on touches the history", async ({ page }) => {
  await setup(page, { has_data: true, setup: { step: "history", source: "baostock", years: 1, backfill: true, job_id: 72 } });
  const { cancelled, started } = await replay(page, [{ id: 72, kind: "data_backfill" }]);
  await page.goto("#/setup");
  await expect(filling(page)).toBeVisible();
  const back = page.getByRole("button", { name: "‹ 上一步" });
  await back.click();
  await expect(page.getByText("数据已经建好。")).toBeVisible();
  await expect(building(page)).toHaveCount(0);
  await back.click();
  await expect(page.getByText("数据放在哪里")).toBeVisible();
  await page.getByRole("button", { name: /建最近 1 年$/ }).click();
  await next(page).click();
  await expect(filling(page)).toBeVisible();
  expect({ cancelled, started }).toEqual({ cancelled: [], started: [] });
});

test.describe("from a folder with data", () => {
  const DATA = "/原来的/数据";
  const BARE = "/原来的/空的";
  // As the setup that made this data was left.
  const left = { home: DATA, has_data: true, setup: { step: "ready", source: "existing", home: DATA, years: 1, backfill: true, job_id: 60 } };
  const link = (folder: string) => `#/setup?folder=${encodeURIComponent(folder)}`;
  const folder = (page: Page) => page.getByLabel("数据文件夹", { exact: true });
  /** The folder picker lists DATA and an empty folder beside it, and their parent. */
  const listed = async (page: Page) => {
    await page.route("**/api/fs_list", (r) => {
      const { path } = r.request().postDataJSON() as { path: string };
      const up = path === dirname(DATA);
      if (![DATA, BARE].includes(path) && !up) return r.fallback();
      const dirs = up ? [DATA, BARE].map((p) => ({ name: basename(p), path: p, is_wequant_home: p === DATA, size_bytes: p === DATA ? 1024 : null })) : [];
      return r.fulfill({ json: { path, parent: up ? null : dirname(DATA), dirs, free_bytes: 1e12 } });
    });
    await page.route("**/api/fs_places", (r) => r.fulfill({ json: { rows: [] } }));
  };
  const choose = async (page: Page, path: string) => {
    await page.getByRole("button", { name: "浏览…" }).click();
    const picker = page.getByRole("dialog", { name: "选择数据存放的文件夹" });
    await picker.getByLabel("文件夹路径").fill(path);
    await picker.getByLabel("文件夹路径").press("Enter");
    await picker.getByRole("button", { name: "选择这个文件夹" }).click();
    await expect(folder(page)).toHaveText(path);
  };

  test("the folder a link names is only filled in: one that is not there yet, one that cannot be used and why; nothing is saved, switched or started until the user goes on", async ({ page }) => {
    const { asked } = await setup(page, left);
    const { started } = await replay(page, []);
    const missing = join(SCRATCH, `还没有-${Date.now()}`);
    await page.goto(link(missing));
    await expect(folder(page)).toHaveText(missing);
    await expect(page.getByLabel("文件夹情况")).toContainText("这个文件夹还不存在，下一步时会新建。");
    await expect(before(page)).toHaveText(`下一步会改用这个文件夹。原来的数据（${DATA}）不会动，想回去可以在这里选“使用已有的数据”。`);
    await expect(next(page)).toBeEnabled();
    await page.goto("#/data");
    const other = join(SCRATCH, `别的文件-${Date.now()}`);
    mkdirSync(join(other, "照片"), { recursive: true }); // Python's listing has folders only
    await page.goto(link(other));
    await expect(folder(page)).toHaveText(other);
    await expect(page.getByRole("note", { name: "不能继续的原因" })).toContainText(/^这个文件夹里(已经)?有别的文件/); // in the version's own words
    await expect(before(page)).toHaveCount(0);
    await expect(next(page)).toBeDisabled();
    expect({ asked, started }).toEqual({ asked: [], started: [] });
  });

  test("the folder browser opened from a folder that is not there keeps the folder the user opens in it", async ({ page }) => {
    await setup(page, { setup: {} });
    await replay(page, []);
    await listed(page);
    await page.goto(link(join(SCRATCH, `没有-${Date.now()}`)));
    await expect(page.getByLabel("文件夹情况")).toContainText("这个文件夹还不存在");
    await expect(before(page)).toHaveCount(0); // the folder in use has no data to leave
    await choose(page, DATA);
  });

  test("going on uses the new folder and says where the data was, until that is in use again", async ({ page }) => {
    const { asked, status } = await setup(page, left);
    let id = 70;
    const { started } = await replay(page, [], ({ kind }) => ({ id: ++id, kind, home: status.home }));
    await listed(page);
    const missing = join(SCRATCH, `新的-${Date.now()}`);
    await page.goto(link(missing));
    await page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: "1 年" }).click();
    await next(page).click();
    await expect(building(page)).toContainText("40%");
    await expect(page).toHaveURL(/#\/setup$/);
    expect(asked).toEqual([`use ${missing}`, "save build"]);
    expect(started.map((x) => x.kind)).toEqual(["data_build"]);
    await expect(before(page)).toHaveText(`原来的数据在 ${DATA}，没有动。想回去，在第 1 步选“使用已有的数据”，再用“浏览…”选它。`);
    // On to yet another folder: the data is still where it was. Back to it: nothing more to say.
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await choose(page, BARE);
    await next(page).click();
    await expect(building(page)).toContainText("40%");
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await expect(before(page)).toHaveText(`原来的数据在 ${DATA}，没有动。想回去，在第 1 步选“使用已有的数据”，再用“浏览…”选它。`);
    await page.getByRole("button", { name: /^使用已有的数据/ }).click();
    await choose(page, DATA);
    await page.getByRole("button", { name: "使用这份数据" }).click();
    await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
    expect(asked.filter((x) => x.startsWith("use "))).toEqual([`use ${missing}`, `use ${BARE}`, `use ${DATA}`]);
    await page.getByRole("button", { name: "‹ 上一步" }).click();
    await expect(page.getByText("这是现在的数据文件夹。")).toBeVisible();
    await expect(before(page)).toHaveCount(0);
  });
});
