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
  await page.getByRole("link", { name: "数据", exact: true }).click();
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

test.describe("days to come", () => {
  const button = (page: Page) => bar(page).getByRole("button", { name: "更新到今天" });
  const going = (page: Page) => bar(page).getByRole("status", { name: "正在更新" });
  const WAITS = "先更新到今天，做完接着补";

  /** The day n trading days ago: the made-up market trades on every weekday. */
  function daysAgo(n: number): string {
    const day = new Date(Date.now() + 8 * 3_600_000); // its days are Shanghai's
    for (let left = n; left > 0; ) {
      day.setUTCDate(day.getUTCDate() - 1);
      if (day.getUTCDay() % 6 !== 0) left--;
    }
    return day.toISOString().slice(0, 10);
  }

  /** The data page of one year of 沪深300 that ends some days ago, when BaoStock had no more, though it has now: the
   * first of those days' prices once go is called. */
  async function behindByDays(page: Page, { fresh, open, another }: { fresh: string; open: (home?: string) => Promise<{ url: string; close: () => Promise<unknown> }>; another: (until?: string, holdAt?: string) => Promise<() => void> }) {
    await another(daysAgo(3));
    const first = await open();
    await build(page, first.url, fresh, { then: "nothing" });
    await page.goto("about:blank");
    await first.close();
    const go = await another(undefined, daysAgo(2));
    const app = await open();
    await page.goto(`${app.url}#/data`);
    await expect(bar(page)).toContainText(daysAgo(3));
    return { ...app, go };
  }

  /** Each thing the status bar says of the history from now on. */
  async function listen(page: Page) {
    await bar(page).evaluate((element) => {
      const said: string[] = [];
      Object.assign(window, { __said: said });
      const look = () => {
        const text = element.querySelector('[aria-label="后台补齐历史"]')?.textContent;
        if (text && text !== said.at(-1)) said.push(text);
      };
      new MutationObserver(look).observe(element, { subtree: true, childList: true, characterData: true });
      look();
    });
    return () => page.evaluate(() => (window as unknown as { __said: string[] }).__said);
  }

  test("an update started while the history fills in goes first: the history says that it waits, goes on by itself from where it was, and both are done", async ({ page, apps }) => {
    const { go } = await behindByDays(page, apps);
    await firstPiece(page);
    const said = await listen(page);
    await button(page).click();
    await expect(inBar(page)).toContainText(WAITS); // an update of so few days would be over before it is seen
    go();
    await expect(bar(page)).toContainText(/更新完成：新增 \d+ 个交易日，数据到 \d{4}-\d\d-\d\d/, DONE);
    await expect(button(page)).toHaveCount(0); // nothing is due
    await expect(ended(page)).toContainText(`数据从 ${FLOOR} 开始。`, DONE);
    await expect(bar(page)).not.toContainText(daysAgo(3));
    await expect(inBar(page)).toHaveCount(0);
    await expect(bar(page)).not.toContainText(/失败|停下了/);
    await expect(page.getByRole("alert")).toHaveCount(0);
    const all = await said();
    const wait = all.findIndex((text) => text.includes(WAITS));
    expect(wait, all.join("\n")).toBeGreaterThan(0);
    expect(all.slice(wait).some((text) => /后台补齐历史 \d{4}–\d{4} 年/.test(text)), all.join("\n")).toBe(true);
    const done = all.map((text) => Number(/(\d+)%/.exec(text)?.[1]));
    expect(done).toEqual([...done].sort((a, b) => a - b)); // never back
  });

  test("the App closed while the history waits for the update: opened again neither goes on by itself, and each does when asked to", async ({ page, apps }) => {
    const app = await behindByDays(page, apps);
    await firstPiece(page);
    // BaoStock does not answer any more: the update tries for some seconds.
    await apps.cutOff();
    await button(page).click();
    await expect(inBar(page)).toContainText(WAITS);
    await expect(inCard(page)).toContainText(WAITS);
    await expect(going(page)).toBeVisible();
    await page.goto("about:blank");
    await app.close();
    await apps.another();
    const { url } = await apps.open();
    await page.goto(`${url}#/data`);
    await expect(card(page)).toContainText("补齐已暂停，已经补上的部分保留。");
    await expect(button(page)).toBeEnabled();
    await expect(going(page)).toHaveCount(0);
    await expect(inBar(page)).toHaveCount(0);
    await expect(bar(page)).not.toContainText(/失败|停下了/);
    await button(page).click();
    await expect(bar(page)).toContainText(/更新完成：新增 \d+ 个交易日/, DONE);
    await card(page).getByRole("button", { name: "继续补齐" }).click();
    await expect(ended(page)).toContainText(`数据从 ${FLOOR} 开始。`, DONE);
  });
});
