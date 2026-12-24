// The earlier history in the desktop app, filled in for real (WQ_BACKEND=rust only): after a build of one year of
// 沪深300, back to that index's first member list, with `wq fake-baostock` in place of BaoStock. Only what the pages show
// is looked at. jobs-home.spec.ts and setup-build.spec.ts replay what this market never brings about: a failure, a job
// of another folder.
import type { Page } from "@playwright/test";
import { DONE, history, next, pressed, setupOn, test } from "./builds";
import { expect, rust } from "./fixtures";

/** The first member list of 沪深300. */
const FLOOR = "2006-01-04";

test.skip(!rust, "the App's own history, against the Rust version only (WQ_BACKEND=rust)");
// What the pages ask that is not ported yet: Chrome logs its 422.
test.use({ stocks: 30, allowConsole: [/status of 422/] });
test.setTimeout(150_000);

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const inBar = (page: Page) => bar(page).getByRole("status", { name: "后台补齐历史" });
const card = (page: Page) => page.getByRole("region", { name: "数据范围" });
const inCard = (page: Page) => card(page).getByRole("status", { name: /^后台补齐更早的历史（到 2006 年）/ });
const inSetup = (page: Page) => page.getByRole("status", { name: /^后台补全更早的历史（到 2006 年）/ });
const ended = (page: Page) => card(page).getByRole("note", { name: "补齐历史停在这里" });

/** One year of 沪深300 is built in a new folder; the setup is then at the history where that is asked for, else ready. */
async function build(page: Page, url: string, folder: string, { then }: { then: "history" | "nothing" }) {
  await setupOn(page, url, folder);
  await pressed(page, "建最近几年", /^1 年$/).click();
  await pressed(page, "下载哪些股票", /^中证500/).click(); // both indexes are chosen at first
  await expect(history(page)).toBeChecked();
  await expect(history(page)).toHaveAccessibleName(/到 2006 年（(约 [\d.]+ (分钟|小时)|不到 1 分钟)，可以随时暂停）$/);
  if (then === "nothing") await history(page).uncheck();
  await next(page).click();
  if (then === "nothing") await expect(page.getByRole("heading", { name: "准备好了" })).toBeVisible(DONE);
  else await expect(inSetup(page)).toBeVisible(DONE);
}

/** The month the data starts in, as the card's head says it. */
const since = async (page: Page) => / · (\d{4}-\d\d) 起/.exec(await card(page).innerText())?.[1] ?? "";
/** The day the data starts on, as the card says it once the history stands still. */
const firstDay = async (page: Page) => /数据从 (\d{4}-\d\d-\d\d) 开始。/.exec(await card(page).innerText())?.[1] ?? "";
/** The last of the years being filled in, by a page's words; 0 when they name none. */
const upTo = (words: string) => Number(/正在补 \d{4}–(\d{4}) 年/.exec(words)?.[1] ?? 0);
/** The history is started on the data page, and the first piece of it is there: the card says that the data starts
 * earlier, while the next piece is being filled in. */
async function firstPiece(page: Page) {
  await expect.poll(() => since(page)).not.toBe(""); // the card has read the data
  const before = await since(page);
  await card(page).getByRole("button", { name: "补齐更早的历史（到 2006 年）" }).click();
  await expect
    .poll(async () => (await inCard(page).isVisible()) && (await since(page)) < before && (await inCard(page).isVisible()), { ...DONE, intervals: [100] })
    .toBe(true);
}

test("asked for in the setup, the history starts once the build is done, and says the years it is at there, then in the status bar and on the data page; at the end the data page says how far back it goes and why no further", async ({ page, apps: { fresh, open } }) => {
  const { url } = await open();
  await build(page, url, fresh, { then: "history" });
  await expect(page.getByText("最近 1 年的数据已经可用：现在就能选股和回测。")).toBeVisible();
  await expect(inSetup(page)).toContainText(/ · 正在补 \d{4}–\d{4} 年/);
  await expect(page.getByText("关闭 WeQuant 会暂停，下次打开后在数据页继续。")).toBeVisible();
  // One piece is there by the time the setup is left: the data page starts with what it brought. That the setup itself
  // reads the data again is seen by its asking: on the pages after it the status bar would do so with the next piece,
  // which on a busy computer is there before the data page is.
  let reads = 0;
  page.on("request", (r) => void (r.url().endsWith("/api/data_status") && reads++));
  const last = upTo(await inSetup(page).innerText());
  await expect.poll(async () => upTo(await inSetup(page).innerText()), { ...DONE, intervals: [100] }).toBeLessThan(last);
  await expect.poll(() => reads).toBeGreaterThan(0);
  await expect(inSetup(page)).toBeVisible();
  await page.getByRole("button", { name: "先去用，让它在后台跑" }).click();
  await expect(page.getByText("更早的历史还在后台补全，进度在顶部状态栏。")).toBeVisible();
  await page.getByRole("button", { name: /先不用，去今日页/ }).click();
  await expect(inBar(page)).toContainText(/后台补齐历史 \d{4}–\d{4} 年 · /);
  await bar(page).getByRole("link", { name: /待处理的数据问题/ }).click();
  await expect(inCard(page)).toBeVisible();
  // At once, not only when the next piece is there.
  await expect
    .poll(async () => Number((await since(page)).slice(0, 4)) - upTo(await card(page).innerText()), { timeout: 700, intervals: [100] })
    .toBe(1);
  await expect(ended(page)).toHaveText(`数据从 ${FLOOR} 开始。沪深300的成分名单最早到 ${FLOOR}，更早的历史补不了；要补更早的历史，请把数据范围扩大到沪深全部`, DONE);
  await expect(inBar(page)).toHaveCount(0);
  await expect(card(page).getByRole("button", { name: /补齐/ })).toHaveCount(0);
  await expect(card(page)).toContainText("2006-01 起");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("watched in the setup, the end is said there, with the day it goes back to", async ({ page, apps: { fresh, open } }) => {
  const { url } = await open();
  await build(page, url, fresh, { then: "history" });
  await expect(page.getByText(`更早的历史已经补齐到 ${FLOOR}。`)).toBeVisible(DONE);
  await expect(inSetup(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "继续补全" })).toHaveCount(0);
  await expect(next(page)).toBeEnabled();
});

test("paused halfway on the data page, what is there stays, and it goes on before that", async ({ page, apps: { fresh, open } }) => {
  const { url } = await open();
  await build(page, url, fresh, { then: "nothing" });
  await page.goto(`${url}#/data`);
  await firstPiece(page);
  await inCard(page).getByRole("button", { name: "暂停" }).click();
  await expect(card(page)).toContainText("补齐已暂停，已经补上的部分保留。");
  await expect(inBar(page)).toHaveCount(0);
  const first = await firstDay(page);
  expect(first > FLOOR).toBe(true);
  await card(page).getByRole("button", { name: "继续补齐" }).click();
  await expect(inCard(page)).toContainText(`–${Number(first.slice(0, 4)) - 1} 年`);
  await expect(ended(page)).toContainText(`数据从 ${FLOOR} 开始。`, DONE);
});

test("the App closed halfway: opened again, the history does not go on by itself, the data page says where the data starts, and it goes on from there when asked to", async ({ page, apps: { fresh, open } }) => {
  const app = await open();
  await build(page, app.url, fresh, { then: "nothing" });
  await page.goto(`${app.url}#/data`);
  await firstPiece(page);
  await page.goto("about:blank");
  await app.close();
  const { url } = await open();
  await page.goto(`${url}#/data`);
  await expect(card(page)).toContainText(/数据从 \d{4}-\d\d-\d\d 开始。补齐已暂停，已经补上的部分保留。/);
  await expect(inCard(page)).toHaveCount(0);
  await expect(inBar(page)).toHaveCount(0);
  const first = await firstDay(page);
  expect(first > FLOOR).toBe(true);
  await card(page).getByRole("button", { name: "继续补齐" }).click();
  await expect(inCard(page)).toContainText(`–${Number(first.slice(0, 4)) - 1} 年`);
  await expect(ended(page)).toContainText(`数据从 ${FLOOR} 开始。`, DONE);
});

test("stocks listed later than the history could go back to: at the end the pages say where the data really starts, not the year that was asked for, and offer no more of it", async ({ page, apps: { fresh, open } }) => {
  const { url } = await open(fresh);
  await page.goto(url);
  await pressed(page, "建最近几年", /^1 年$/).click();
  await pressed(page, "下载哪些股票", /^自定义名单/).click();
  await page.getByLabel("粘贴股票清单").fill("600007"); // listed in 2016
  await page.getByRole("button", { name: "加入名单" }).click();
  await expect(page.getByText("名单共 1 只")).toBeVisible();
  await page.getByLabel("股票池名称").fill("我的名单");
  await expect(history(page)).toHaveAccessibleName(/到 2000 年/);
  await next(page).click();
  await expect(page.getByText(/^补历史做完了，数据从 2016-\d\d-\d\d 开始。$/)).toBeVisible(DONE);
  await page.goto(`${url}#/data`);
  await expect(card(page).getByText(/^数据从 2016-\d\d-\d\d 开始，更早的历史已经补齐。$/)).toBeVisible();
  await expect(card(page).getByRole("button", { name: /补齐/ })).toHaveCount(0);
});
