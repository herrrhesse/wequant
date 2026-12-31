// The first build in the desktop app, done for real: the setup starts it, wq-service runs it as a
// job, and `wq fake-baostock` stands in for BaoStock with a made-up market of so many stocks that a build can be
// stopped halfway. Each test has an App of its own (builds.ts), which has data already, a copy of the demo data, but for
// the one with nothing at all.
// setup-build.spec.ts replays what this market never brings about.
import type { Page } from "@playwright/test";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createHash } from "node:crypto";
import { DONE, history, next, pressed, setupOn, test } from "./builds";
import { expect } from "./fixtures";
import { openApp } from "./ownApp";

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
const statusOf = async (page: Page, url: string) => (await (await page.request.post(`${url}api/data_status`, { data: {} })).json()) as { home: string; last_trade_date: string };

/** A build of one year of every stock starts there. */
async function start(page: Page, url: string, folder: string) {
  await setupOn(page, url, folder);
  await pressed(page, "建最近几年", /^1 年$/).click();
  await pressed(page, "下载哪些股票", /^沪深全部/).click();
  await history(page).uncheck();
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
  if (await history(page).isChecked()) await history(page).uncheck();
  await next(page).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  await expect(page.getByText(/^已建好：\d{4}-\d\d-\d\d 至 \d{4}-\d\d-\d\d，\d+ 个交易日$/)).toBeVisible();
  const now = await statusOf(page, url);
  expect(now.home).toBe(fresh);
  await page.goto(`${url}#/`);
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText(now.last_trade_date);
  expect(contents(data)).toEqual(before);
});

test("the App closed during a build: opened again, the setup is where it was, says that it is paused, and goes on; the data page then says that the market's indexes have too few members", async ({ page, apps: { fresh, open } }) => {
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
  // A third of its 800 stocks in each index.
  await page.goto(`${url}#/data`);
  const changes = page.getByRole("region", { name: "导入时的改动" });
  await expect(changes).toContainText(/\d 条是指数成分名单的问题/);
  await changes.getByRole("button", { name: /导入时的改动/ }).click();
  for (const [index, nominal] of [["000300.SH", 300], ["000905.SH", 500]]) await expect(changes.getByRole("row", { name: `${index}` }).first()).toContainText(`成分名单只数不对 · 实际 266 只，应有 ${nominal} 只`);
});

test("BaoStock goes away halfway: the setup says why the build waits and when it asks again; asked for at once, it goes on with what it had and is built", async ({ page, apps: { fresh, open, breakable } }) => {
  const line = await breakable();
  const { url } = await open();
  await halfway(page, url, fresh);
  line.cut();
  await expect(building(page)).toContainText(/BaoStock.*\d\d:\d\d 再试.*最晚试到/, { timeout: 90_000 });
  await expect(building(page)).toContainText("已经下载的都在。");
  line.mend();
  await building(page).getByRole("button", { name: "现在就试" }).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  await expect(page.getByRole("note", { name: "没有取全的股票" })).toHaveCount(0);
});

test("BaoStock blocks the address halfway: the build stops at once, and its card says so, how many stocks are there, and leads to BaoStock's own page", async ({ page, apps: { fresh, open, refusing } }) => {
  await refusing("10001011", 300);
  const { url } = await open();
  await start(page, url, fresh);
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("BaoStock 把你的网络地址拉黑了（10001011）。", DONE);
  await expect(alert).toContainText(/已经下载好 \d+ 只股票（一共 800 只），接着下载时不用重下。/);
  await expect(alert).toContainText("https://www.baostock.com/blacklist");
  await expect(page.getByRole("button", { name: "继续", exact: true })).toBeEnabled();
});

test("the user's own list where there is no data at all: read against BaoStock's list, with nothing in the folder before the build; the data then holds those stocks alone, and the list is a stock pool; one of them downloaded again is the same", async ({ page, apps: { fresh, open } }) => {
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
  await history(page).uncheck();
  expect(readdirSync(fresh)).toEqual([]);
  await next(page).click();
  await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  const codes = (rows: { code: string }[]) => rows.map((row) => row.code).sort();
  expect(codes((await ask("data_securities", { query: "", limit: 50 })).rows)).toEqual([...listed].sort());
  const { rows: pools } = (await ask("pools_list", {})) as { rows: { id: string; name: string }[] };
  expect(pools.map((pool) => pool.name)).toEqual(["我的名单"]);
  expect(codes((await ask("pools_show", { id: pools[0]!.id })).stocks)).toEqual([...listed].sort());
  // One of them downloaded again: BaoStock gives what it gave before.
  await page.goto(`${url}#/data?repair=1&stock=600000.SH`);
  const again = page.getByRole("group", { name: "重新下载一只股票" });
  await again.getByRole("button", { name: "重新下载" }).click();
  await expect(again.getByRole("status", { name: "重新下载的结果" })).toHaveText(/^BaoStock 现在给的 600000\.SH .*和已有的一样，数据没有改动。$/, { timeout: 60_000 });
});

test("the data in use does not open: a list is read all the same for a build in an empty folder, and neither folder is written to", async ({ page, apps: { data, fresh, open } }) => {
  mkdirSync(fresh);
  rmSync(join(data, "raw"), { recursive: true }); // the list of stocks downloaded with the data: another market's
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
    await expect(page.getByRole("alert")).toContainText("这个试用版不连接 BaoStock，没法下载数据");
    await expect(building(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "再试一次" })).toBeEnabled();
    expect(Object.keys(contents(fresh)).filter((path) => path.startsWith(join(fresh, "raw")))).toEqual([]);
    expect(contents(data)).toEqual(before);
  });

  test("no App opens here with an address that is not on this computer, or with an empty one", async ({ apps: { own } }) => {
    for (const source of ["", "192.0.2.1:10030", "example.com:10030", "127.0.0.1"]) await expect(openApp(own, { source }), source).rejects.toThrow("no stand-in for BaoStock on this computer");
  });
});
