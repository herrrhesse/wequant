// 版本历史 in the desktop app, done for real: the versions are made by updates over a made-up
// market (`wq fake-baostock` on this computer), days apart by a clock the test sets, and wq-service itself keeps them,
// goes back, marks them, says what is wrong with one, and makes manifest.json anew from them. Every sentence for every case is versionWords.test.ts's, and the
// answers these updates never bring about are role-versions.spec.ts's.
import type { Page } from "@playwright/test";
import { cpSync, existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { KeptVersions } from "../src/api/types.gen";
import { expect, test as base } from "./fixtures";
import { openApp, ownFolder, setClock, standIn } from "./ownApp";

interface App {
  url: string;
  data: string;
  /** It is this day's evening from now on. */
  day: (day: string) => void;
}
/** The demo data end on 2025-12-31, and the market trades on every weekday after. */
const test = base.extend<{ app: App }>({
  app: async ({}, use, info) => {
    const own = ownFolder(`roles-${info.testId}`);
    const [data, clock] = [join(own, "data"), join(own, "clock")];
    cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
    const day = (d: string) => setClock(clock, `${d}T12:00:00+00:00`);
    day("2026-01-02");
    const market = await standIn(data, "--days", "40");
    const app = await openApp(own, { home: data, source: market.address, clock });
    await use({ url: app.url, data, day });
    await app.close();
    await market.end();
  },
  baseURL: async ({ app }, use) => use(app.url),
});

// What the pages ask that is not ported yet: Chrome logs its 422.
test.use({ allowConsole: [/status of 422/] });

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const update = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
const card = (page: Page) => page.getByRole("region", { name: "版本历史" });
const row = (page: Page, name: string) => card(page).getByRole("region", { name, exact: true });
const question = (page: Page) => card(page).getByRole("alertdialog");
const notice = (page: Page) => page.getByRole("region", { name: "正在使用退回后的数据" });
const ask = async (page: Page, op: string, data: object = {}) => (await page.request.post(`api/${op}`, { data })).json();
/** The versions kept, the one in use first: its name and what it is kept for. */
const kept = async (page: Page) => ((await ask(page, "data_versions")) as KeptVersions).versions.map((v) => `${v.name} ${v.roles.join(" ")}`);

/** Updates in the evening of each of these days, without a page: how the versions came about is not what is tested. */
async function updates(page: Page, app: App, ...days: string[]) {
  for (const day of days) {
    app.day(day);
    let job = await ask(page, "jobs_start", { kind: "data_update", request: {} });
    await expect.poll(async () => (job = await ask(page, "jobs_show", { id: job.id })).state).toBe("succeeded");
  }
}

test("going back to a version, on to the newer one again, and back once more: the next update downloads those days again and makes a version of its own", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05", "2026-01-06");
  await page.goto("#/data");
  await expect(card(page).locator(".version-row .big")).toHaveText(["20260106.1", "20260105.1", "20260102.1"]);
  await expect(card(page).locator(".version-row .tag")).toHaveText(["正在使用", "上一版", "观察中"]);
  await expect(card(page)).toContainText("还没有可靠版：20260102.1 到 2026-01-09 满 7 天。");
  await row(page, "20260102.1").getByRole("button", { name: "退回到这一版" }).click();
  await expect(question(page).getByRole("listitem")).toHaveText([
    "选股、个股和今日页马上改用它。",
    "数据到哪天：2026-01-06 → 2026-01-02",
    "会马上删掉 20260105.1，不能恢复。",
    "想反悔，随时可以回到 20260106.1。下次更新、补历史或扩大范围以后，它会删掉，就回不去了。",
    "下次更新从 2026-01-05 接着补，这几天重新下载。",
  ]);
  await question(page).getByRole("button", { name: "退回到 20260102.1" }).click();
  await expect(notice(page).locator("strong")).toHaveText("正在使用退回后的数据 20260102.1，到 2026-01-02");
  await expect(bar(page)).toContainText("本地最新交易日 2026-01-02");
  await expect(update(page)).toBeEnabled();
  expect(await kept(page)).toEqual(["20260106.1 previous", "20260102.1 current candidate"]);

  // On to the newer one from another page.
  await page.goto("#/strategy?view=list");
  await notice(page).getByRole("button", { name: "回到 20260106.1" }).click();
  await expect(notice(page)).toHaveCount(0);
  await expect(bar(page)).toContainText("本地最新交易日 2026-01-06");
  await expect(update(page)).toHaveCount(0);

  await page.goto("#/data");
  await row(page, "20260102.1").getByRole("button", { name: "退回到这一版" }).click();
  await question(page).getByRole("button", { name: "退回到 20260102.1" }).click();
  await expect(notice(page)).toBeVisible();
  await update(page).click();
  await expect(bar(page).getByText("更新完成：新增 2 个交易日，数据到 2026-01-06", { exact: true })).toBeVisible();
  await expect(notice(page)).toHaveCount(0);
  await expect(card(page).locator(".version-row .big")).toHaveText(["20260106.2", "20260102.1"]);
  await expect(card(page).locator(".version-row .tag")).toHaveText(["正在使用", "上一版", "观察中"]);
});

test("a version watched for 7 days without an error is the reliable one after the next update; the user marks another one, which then stays, and undoes that", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05", "2026-01-13");
  await page.goto("#/data");
  await expect(row(page, "20260102.1").locator(".tag")).toHaveText("可靠版");
  await expect(row(page, "20260113.1").locator(".tag")).toHaveText(["正在使用", "观察中"]);
  await row(page, "20260105.1").getByRole("button", { name: "标为可靠" }).click();
  await expect(question(page)).toContainText("现在的可靠版 20260102.1 会马上删掉，不能恢复。");
  await question(page).getByRole("button", { name: "标为可靠" }).click();
  await expect(row(page, "20260105.1").locator(".tag")).toHaveText(["上一版", "可靠版 · 你标的"]);
  await expect(row(page, "20260102.1")).toHaveCount(0);
  // Another version is watched long enough, and the user's stays all the same.
  await updates(page, app, "2026-01-14", "2026-01-21");
  await page.reload();
  await expect(row(page, "20260105.1").locator(".tag")).toHaveText("可靠版 · 你标的");
  await row(page, "20260105.1").getByRole("button", { name: "取消可靠标记" }).click();
  await question(page).getByRole("button", { name: "取消标记" }).click();
  await expect(card(page).getByRole("status", { name: "已经换好" })).toContainText("已取消标记");
  await expect(card(page)).not.toContainText("你标的");
});

test("the version before is marked as wrong, which is refused on a list that has changed since", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05");
  await page.goto("#/data");
  await row(page, "20260102.1").getByRole("button", { name: "标为有问题" }).click();
  await expect(question(page)).toBeVisible();
  await updates(page, app, "2026-01-06"); // in another window
  await question(page).getByRole("button", { name: "标为有问题" }).click();
  await expect(row(page, "20260102.1").getByRole("alert")).toHaveText("版本刚刚变了，请再看一遍。");
  await expect(card(page).locator(".version-row .big")).toHaveText(["20260106.1", "20260105.1", "20260102.1"]);
  await row(page, "20260105.1").getByRole("button", { name: "标为有问题" }).click();
  await question(page).getByRole("button", { name: "标为有问题" }).click();
  await expect(row(page, "20260105.1").locator(".tag")).toHaveText(["上一版", "有问题 · 你标的"]);
});

test("a file of the version in use is put back: on coming back to the window nothing is said of it any more", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05");
  const lost = /grid\/close\/2026\.[0-9a-f]+\.bin/.exec(readFileSync(join(app.data, "versions", "3.json"), "utf8"))![0];
  renameSync(join(app.data, lost), join(app.data, "gone"));
  await page.clock.install();
  await page.goto("#/stock/600030.SH");
  const damaged = page.getByRole("region", { name: "正在使用的数据有问题" });
  await expect(damaged).toContainText(lost);
  await expect(page.getByRole("main")).toContainText("数据打不开");
  renameSync(join(app.data, "gone"), join(app.data, lost));
  await page.clock.fastForward("02:00");
  await page.evaluate(() => void window.dispatchEvent(new Event("focus")));
  await expect(damaged).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("数据打不开");
});

for (const [what, file, statusReads] of [
  ["a file of prices, which the data status does without", /grid\/close\/2026\.[0-9a-f]+\.bin/, true],
  ["the days it holds, without which nothing reads", /axis\/calendar\.[0-9a-f]+\.bin/, false],
  ["its record", null, false],
] as const)
  test(`a file of the version in use is gone (${what}): the App opens, every page says which file and leads to the version to go back to`, async ({ page, app }) => {
    await updates(page, app, "2026-01-02", "2026-01-05");
    const record = join(app.data, "versions", "3.json");
    const lost = file ? file.exec(readFileSync(record, "utf8"))![0] : "versions/3.json";
    if (file) renameSync(join(app.data, lost), join(app.data, "gone"));
    else writeFileSync(record, readFileSync(record, "utf8").slice(0, 200));
    const said = statusReads ? page.getByRole("region", { name: "正在使用的数据有问题" }) : bar(page);
    for (const at of ["#/strategy?view=list", "#/stock/600030.SH", "#/"]) {
      await page.goto(at);
      await expect(said).toContainText(lost);
      await expect(said.getByRole("link", { name: "退回到留着的一版 ›" })).toBeVisible();
    }
    await said.getByRole("link", { name: "退回到留着的一版 ›" }).click();
    const used = card(page).locator(".version-row").first();
    await expect(used.locator(".tag")).toHaveText(["正在使用", "读不出来"]);
    await expect(used).toContainText(lost);
    await row(page, "20260102.1").getByRole("button", { name: "退回到这一版" }).click();
    await question(page).getByRole("button", { name: "退回到 20260102.1" }).click();
    await expect(notice(page)).toContainText("读不出来，回不去");
    await expect(bar(page)).toContainText("本地最新交易日 2026-01-02");
    await expect(page.locator("body")).not.toContainText("数据打不开");
    // The days lost come again with the next update.
    await update(page).click();
    await expect(bar(page).getByText("更新完成：新增 1 个交易日，数据到 2026-01-05", { exact: true })).toBeVisible();
    await expect(page.locator("body")).not.toContainText(/读不出来|不见了/);
  });

const mend = (page: Page) => page.getByRole("region", { name: "重建 manifest.json" });
const rebuild = (page: Page) => mend(page).getByRole("button", { name: "重建 manifest.json…" });

test("manifest.json is gone: every page leads to the data page, where it is made anew once the user agrees, and updates go on", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05", "2026-01-06");
  const before = await kept(page);
  const manifest = join(app.data, "manifest.json");
  rmSync(manifest);
  await page.goto("#/stock/600030.SH");
  await page.getByRole("main").getByRole("link", { name: "去数据页 ›" }).first().click();
  await rebuild(page).click();
  const asked = mend(page).getByRole("alertdialog", { name: "重建 manifest.json，使用版本 20260106.1？" });
  await expect(asked.locator(".tag")).toHaveText(["正在使用", "上一版", "观察中"]);
  await page.keyboard.press("Escape");
  await expect(asked).toHaveCount(0);
  await expect(rebuild(page)).toBeFocused();
  expect(existsSync(manifest)).toBe(false);
  await rebuild(page).click();
  await asked.getByRole("button", { name: "重建", exact: true }).click();
  await expect(mend(page)).toContainText("manifest.json 重建好了，正在使用版本 20260106.1。");
  await expect(rebuild(page)).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("数据打不开");
  expect(await kept(page)).toEqual(before);
  await updates(page, app, "2026-01-07");
  expect((await kept(page))[0]).toBe("20260107.1 current");
});

test("manifest.json damaged while WeQuant is open: the first page that asks finds out, the data page says it once with the way to mend it right below, steadily, and the data can still be left for others", async ({ page, app }) => {
  await updates(page, app, "2026-01-02");
  await page.goto("#/data");
  await expect(page.getByRole("region", { name: "数据范围" })).toBeVisible();
  writeFileSync(join(app.data, "manifest.json"), "{");
  await page.goto("#/stock/600030.SH");
  await expect(bar(page)).toContainText("manifest.json 坏了");
  await page.goto("#/data");
  await expect(rebuild(page)).toBeInViewport();
  await expect(page.getByRole("main").getByRole("alert")).toHaveCount(1);
  await expect(page.getByRole("region")).toHaveCount(3); // the status bar, the rebuilding and 存储位置
  await expect(page.getByRole("region", { name: "存储位置" }).getByRole("button", { name: "更改位置…" })).toBeEnabled();
  // Nothing comes and goes: neither on the page nor what is asked for it.
  let asked = 0;
  page.on("request", (request) => (asked += Number(request.url().includes("/api/"))));
  await page.evaluate(() => {
    const seen = new MutationObserver((changes) => (document.body.dataset.changes = String(Number(document.body.dataset.changes ?? 0) + changes.length)));
    seen.observe(document.querySelector("main")!, { childList: true, subtree: true });
  });
  await page.waitForTimeout(1500);
  expect(await page.evaluate(() => document.body.dataset.changes ?? "0")).toBe("0");
  expect(asked).toBe(0);
  await page.screenshot({ path: `${process.env.WQ_E2E_SHOTS ?? test.info().outputDir}/unopened.png`, fullPage: true });
  await rebuild(page).click();
  await mend(page).getByRole("alertdialog").getByRole("button", { name: "重建", exact: true }).click();
  await expect(mend(page)).toContainText("manifest.json 重建好了");
  await expect(bar(page)).toContainText("本地最新交易日 2026-01-02");
  await expect(page.getByRole("region", { name: "数据范围" })).toBeVisible();
  await expect(page.locator("body")).not.toContainText("数据打不开");
});

test("manifest.json and the newest version are damaged: what is missing is said with the file to look for, and the version before it is used", async ({ page, app }) => {
  await updates(page, app, "2026-01-02", "2026-01-05");
  const lost = /axis\/calendar\.[0-9a-f]+\.bin/.exec(readFileSync(join(app.data, "versions", "3.json"), "utf8"))![0];
  rmSync(join(app.data, lost));
  writeFileSync(join(app.data, "manifest.json"), "{");
  await page.goto("#/data");
  await rebuild(page).click();
  const asked = mend(page).getByRole("alertdialog", { name: "重建 manifest.json，使用版本 20260102.1？" });
  await expect(asked).toContainText(lost);
  await expect(asked).toContainText("更新一次就能补上");
  await expect(asked.getByRole("listitem").first()).toContainText("不完整");
  for (const width of [1024, 420]) {
    await page.setViewportSize({ width, height: 800 });
    expect(await asked.evaluate((x) => [x, ...x.querySelectorAll("*")].every((y) => y.scrollWidth <= y.clientWidth + 1 || getComputedStyle(y).display === "inline")), `${width}`).toBe(true);
    await asked.screenshot({ path: `${process.env.WQ_E2E_SHOTS ?? test.info().outputDir}/rebuild-${width}.png` });
  }
  await asked.getByRole("button", { name: "重建", exact: true }).click();
  await expect(bar(page)).toContainText("本地最新交易日 2026-01-02");
  await update(page).click();
  await expect(bar(page).getByText("更新完成：新增 1 个交易日，数据到 2026-01-05", { exact: true })).toBeVisible();
});
