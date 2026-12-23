// The first build in the desktop app, done for real (WQ_BACKEND=rust only): the setup starts it, wq-service runs it as a
// job, and `wq fake-baostock` stands in for BaoStock with a made-up market of so many stocks that a build can be
// stopped halfway. Each test has an App of its own (ownApp.ts), which has data already, a copy of the demo data, but for
// the one with nothing at all.
// setup-build.spec.ts replays what this market never brings about.
import type { Page } from "@playwright/test";
import { cpSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createHash } from "node:crypto";
import { expect, rust, test as base } from "./fixtures";
import { openApp, ownFolder, standIn } from "./ownApp";

const STOCKS = 800;

interface Apps {
  /** The test's own folder. */
  own: string;
  /** The data folder in use at first. */
  data: string;
  /** A folder that is not there yet. */
  fresh: string;
  /** Opens the App, or opens it again once it is closed. home: the folder in use at first, data when not given. */
  open: (home?: string) => ReturnType<typeof openApp>;
}
/** source: whether this wq is told of the stand-in; without, it is told of no server at all. */
const test = base.extend<{ source: boolean; apps: Apps }>({
  source: [true, { option: true }],
  apps: async ({ page, source }, use, info) => {
    const own = ownFolder(`build-${info.testId}`);
    const [data, fresh] = [join(own, "data"), join(own, "新的数据")];
    cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
    const market = await standIn("--stocks", `${STOCKS}`);
    const opened: Awaited<ReturnType<typeof openApp>>[] = [];
    const open = async (home = data) => {
      const app = await openApp(own, { home: opened.length ? undefined : home, source: source ? market.address : null });
      opened.push(app);
      return app;
    };
    await use({ own, data, fresh, open });
    await page.goto("about:blank"); // what it still asks for would be refused once the App is closed, and Chrome logs that
    for (const app of opened) await app.close();
    await market.end();
  },
});

test.skip(!rust, "the App's own first build, against the Rust version only (WQ_BACKEND=rust)");
// What the pages ask that is not ported yet: Chrome logs its 422.
test.use({ allowConsole: [/status of 422/] });
test.setTimeout(150_000);

/** Every file of a folder and what is in it, as one hash each; not the locks, which whoever reads it leaves there. */
const contents = (folder: string) =>
  Object.fromEntries(
    readdirSync(folder, { recursive: true, withFileTypes: true })
      .filter((f) => f.isFile() && !f.name.endsWith(".lock"))
      .map((f) => join(f.parentPath, f.name))
      .sort()
      .map((path) => [path, createHash("sha256").update(readFileSync(path)).digest("hex")]),
  );
const building = (page: Page) => page.getByRole("status", { name: "用 BaoStock 建最近 1 年的数据" });
const next = (page: Page) => page.getByRole("button", { name: "下一步", exact: true });
const pressed = (page: Page, group: string, name: RegExp) => page.getByRole("group", { name: group }).getByRole("button", { name });
const statusOf = async (page: Page, url: string) => (await (await page.request.post(`${url}api/data_status`, { data: {} })).json()) as { home: string; last_trade_date: string };
const DONE = { timeout: 90_000 };

/** The setup opened on a folder, as 接着建 opens it: at this address, and anew. */
async function setupOn(page: Page, url: string, folder: string) {
  await page.goto(`${url}#/setup?folder=${encodeURIComponent(folder)}`);
  await page.reload();
  await expect(page.getByLabel("数据文件夹", { exact: true })).toHaveText(folder);
}

/** A build of one year of every stock starts there. */
async function start(page: Page, url: string, folder: string) {
  await setupOn(page, url, folder);
  await pressed(page, "建最近几年", /^1 年$/).click();
  await pressed(page, "下载哪些股票", /^沪深全部/).click();
  await page.getByRole("checkbox", { name: /^建好后在后台补齐到/ }).uncheck();
  await next(page).click();
}

/** The same, seen among its downloads. */
async function halfway(page: Page, url: string, folder: string) {
  await start(page, url, folder);
  await expect(building(page)).toContainText(/已完成 [1-9]/);
}

test("paused halfway, the data there was is used again as it was; the folder then goes on as it was asked for, and is the data in use once built", async ({ page, apps: { own, data, fresh, open } }) => {
  const before = contents(data);
  const { url } = await open();
  await halfway(page, url, fresh);
  await building(page).getByRole("button", { name: "暂停" }).click();
  await expect(page.getByText("已暂停。已下载的部分保留，继续时会接着下载。")).toBeVisible();
  await expect(page.getByRole("note", { name: "原来的数据" })).toContainText(data);
  // Step 1 counts what is there, and only for that folder.
  const estimate = page.getByRole("status", { name: "预计耗时" });
  await page.getByRole("list", { name: "步骤" }).getByRole("button", { name: /位置和来源/ }).click();
  await expect(estimate).toContainText(/；上次已经下载了 [1-9]\d* 只股票，不用重下$/);
  await setupOn(page, url, join(own, "另一个"));
  await expect(estimate).toContainText("预计");
  await expect(estimate).not.toContainText("已经下载");
  // Back to the data there was.
  await setupOn(page, url, data);
  await page.getByRole("button", { name: /^使用已有的数据/ }).click();
  await page.getByRole("button", { name: "使用这份数据" }).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible();
  expect((await statusOf(page, url)).home).toBe(data);
  // On with the build: nothing is to be chosen again.
  await setupOn(page, url, fresh);
  await expect(page.getByRole("note", { name: "上次的建库" })).toHaveText("上次建库没有做完，会接着下载，已经下载的不会重下。");
  await expect(estimate).toContainText(/；上次已经下载了 [1-9]\d* 只股票，不用重下$/);
  await expect(pressed(page, "建最近几年", /^1 年$/)).toHaveAttribute("aria-pressed", "true");
  await expect(pressed(page, "下载哪些股票", /^沪深全部/)).toHaveAttribute("aria-pressed", "true");
  const history = page.getByRole("checkbox", { name: /^建好后在后台补齐到/ });
  if (await history.isChecked()) await history.uncheck();
  await next(page).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  await expect(page.getByText(/^已建好：\d{4}-\d\d-\d\d 至 \d{4}-\d\d-\d\d，\d+ 个交易日$/)).toBeVisible();
  const now = await statusOf(page, url);
  expect(now.home).toBe(fresh);
  await page.goto(`${url}#/`);
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText(now.last_trade_date);
  expect(contents(data)).toEqual(before);
});

test("the App closed during a build: opened again, the setup is where it was, says that it is paused, and goes on", async ({ page, apps: { fresh, open } }) => {
  const first = await open();
  await halfway(page, first.url, fresh);
  await page.goto("about:blank");
  await first.close();
  const { url } = await open();
  await page.goto(url);
  await expect(page).toHaveURL(/#\/setup$/);
  await expect(page.getByText("已暂停。已下载的部分保留，继续时会接着下载。")).toBeVisible();
  await page.getByRole("button", { name: "继续", exact: true }).click();
  await expect(building(page)).toBeVisible();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  expect((await statusOf(page, url)).home).toBe(fresh);
});

test("the user's own list where there is no data at all: read against BaoStock's list, with nothing in the folder before the build; the data then holds those stocks alone, and the list is a stock pool", async ({ page, apps: { fresh, open } }) => {
  mkdirSync(fresh);
  const { url } = await open(fresh);
  const ask = async (op: string, data: object) => (await page.request.post(`${url}api/${op}`, { data })).json();
  await page.goto(url);
  await pressed(page, "下载哪些股票", /^自定义名单/).click();
  await page.getByLabel("粘贴股票清单").fill("600000 股票2 430047 没有这只");
  await page.getByRole("button", { name: "加入名单" }).click();
  await expect(page.getByText("名单共 2 只")).toBeVisible();
  const unread = page.getByLabel("没能识别的项");
  await expect(unread).toContainText("有 2 项没能识别");
  await expect(unread).toContainText("430047");
  await expect(unread).toContainText("北交所暂不支持");
  await expect(unread).toContainText("没有这只");
  await expect(page.getByLabel("自定义名单的股票数和耗时")).toContainText("约 2 只");
  const listed = (await page.locator(".scope-list").innerText()).split("、").map((one) => one.split(" ").at(-1));
  expect(listed).toEqual(["600000.SH", expect.stringMatching(/^\d{6}\.S[HZ]$/)]);
  await page.getByLabel("股票池名称").fill("我的名单");
  await pressed(page, "建最近几年", /^1 年$/).click();
  await page.getByRole("checkbox", { name: /^建好后在后台补齐到/ }).uncheck();
  expect(readdirSync(fresh)).toEqual([]);
  await next(page).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  const codes = (rows: { code: string }[]) => rows.map((row) => row.code).sort();
  expect(codes((await ask("data_securities", { query: "", limit: 50 })).rows)).toEqual([...listed].sort());
  const { rows: pools } = (await ask("pools_list", {})) as { rows: { id: string; name: string }[] };
  expect(pools.map((pool) => pool.name)).toEqual(["我的名单"]);
  expect(codes((await ask("pools_show", { id: pools[0]!.id })).stocks)).toEqual([...listed].sort());
});

test("the data in use does not open: a list is read all the same for a build in an empty folder, and neither folder is written to", async ({ page, apps: { data, fresh, open } }) => {
  mkdirSync(fresh);
  writeFileSync(join(data, "manifest.json"), "{ not a manifest");
  const before = contents(data);
  const { url } = await open();
  await setupOn(page, url, fresh);
  await pressed(page, "下载哪些股票", /^自定义名单/).click();
  await page.getByLabel("粘贴股票清单").fill("600000 股票2");
  await page.getByRole("button", { name: "加入名单" }).click();
  await expect(page.getByText("名单共 2 只")).toBeVisible();
  await expect(page.getByLabel("没能识别的项")).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(next(page)).toBeEnabled();
  expect(readdirSync(fresh)).toEqual([]);
  expect(contents(data)).toEqual(before);
});

test.describe("no stand-in", () => {
  test.use({ source: false });

  test("a wq that is told of no server connects to none: the build fails at once and says so, with nothing downloaded", async ({ page, apps: { data, fresh, open } }) => {
    const before = contents(data);
    const { url } = await open();
    await start(page, url, fresh);
    await expect(page.getByRole("alert")).toContainText("这是开发版，不连接 BaoStock，没法下载数据");
    await expect(building(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "再试一次" })).toBeEnabled();
    expect(Object.keys(contents(fresh)).filter((path) => path.startsWith(join(fresh, "raw")))).toEqual([]);
    expect(contents(data)).toEqual(before);
  });

  test("no App opens here with an address that is not on this computer, or with an empty one", async ({ apps: { own } }) => {
    for (const source of ["", "192.0.2.1:10030", "example.com:10030", "127.0.0.1"]) await expect(openApp(own, { source }), source).rejects.toThrow("no stand-in for BaoStock on this computer");
  });
});
