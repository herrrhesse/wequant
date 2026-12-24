// 扩大数据范围 in the desktop app for real (WQ_BACKEND=rust only): 中证500 is added to a data folder of 沪深300 whose history
// goes back to 2006, with `wq fake-baostock` in place of BaoStock. widening.spec.ts replays what this market never brings
// about: a full disk, stocks BaoStock has no data of, a refusal.
import type { Page } from "@playwright/test";
import { DONE, history, next, pressed, setupOn, test } from "./builds";
import { expect, rust } from "./fixtures";

test.skip(!rust, "the App's own widening, against the Rust version only (WQ_BACKEND=rust)");
// What the pages ask that is not ported yet: Chrome logs its 422. The made-up market has as many stocks in each index:
// 600000 and on in 沪深300, then those of 中证500.
const EACH = 10;
const ADDED = "600010.SH";
test.use({ stocks: 3 * EACH, allowConsole: [/status of 422/] });
test.setTimeout(240_000);

const FLOOR = "2006-01-04"; // the first member list of 沪深300: where the data starts
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const inBar = (page: Page) => bar(page).getByRole("status", { name: "扩大数据范围", exact: true });
const card = (page: Page) => page.getByRole("region", { name: "数据范围" });
const inCard = (page: Page) => card(page).getByRole("status", { name: /^扩大数据范围：(沪深300 \+ )?中证500 · 正在补 \d{4}–\d{4} 年$/ });
const layers = (page: Page) => card(page).getByLabel("各部分的起始日");
const carryOn = (page: Page) => card(page).getByRole("button", { name: `继续扩大（补到 ${FLOOR}）` });

/** The data page of 沪深300 with all of its history. */
async function whole300(page: Page, url: string, folder: string) {
  await setupOn(page, url, folder);
  await pressed(page, "建最近几年", /^1 年$/).click();
  await pressed(page, "下载哪些股票", /^中证500/).click(); // both indexes are chosen at first
  await expect(history(page)).toBeChecked();
  await next(page).click();
  await expect(page.getByText(`更早的历史已经补齐到 ${FLOOR}。`)).toBeVisible(DONE);
  await page.goto(`${url}#/data`);
  await expect(card(page)).toContainText(`沪深300 · 2006-01 起 · 有日线的股票 ${EACH} 只`);
}

/** 中证500 is chosen and started, and its first piece is there while the next one is being filled in. */
async function firstPiece(page: Page) {
  await card(page).getByRole("button", { name: "扩大数据范围…" }).click();
  await pressed(page, "要补进来的股票", /^中证500/).click();
  await expect(card(page).getByRole("status", { name: "扩大范围的预计耗时" })).toHaveText(
    new RegExp(`^要补约 ${EACH} 只股票的数据，补到 ${FLOOR}，预计.+，要占约 [\\d.]+ [KMG]B 的硬盘（还有 [\\d.]+ [MG]B 可用）。从最近的年份往前补，每补完一段就能用上。$`),
  );
  await card(page).getByRole("button", { name: "开始扩大" }).click();
  await expect.poll(async () => (await layers(page).isVisible()) && (await inCard(page).isVisible()), { ...DONE, intervals: [100] }).toBe(true);
  await expect(inBar(page)).toContainText(/中证500 \d{4}–\d{4} 年/);
}

/** The day the wider part of the data starts on, by the card. */
const widerSince = async (page: Page) => /沪深300 \+ 中证500\s*(\d{4}-\d\d-\d\d) 起/.exec(await layers(page).innerText())?.[1] ?? "";
/** Where a new strategy chooses its stocks: what is said on 中证500. */
async function on500(page: Page, url: string) {
  await page.goto(`${url}#/strategy?new=1`);
  return page.getByRole("group", { name: "股票范围" }).getByRole("button", { name: /^中证500/ });
}

/** The widening is done: the card says so, with every stock, and the other pages have the new ones. */
async function done(page: Page, url: string) {
  await expect(card(page).getByText("数据范围已经扩大，所有页面已经换成新的数据。")).toBeVisible(DONE);
  await expect(card(page)).toContainText(`沪深300 + 中证500 · 2006-01 起 · 有日线的股票 ${2 * EACH} 只`);
  await expect(layers(page)).toHaveCount(0);
  await expect(card(page).getByRole("button", { name: /^继续扩大/ })).toHaveCount(0);
  await expect(inBar(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  const choice = await on500(page, url);
  await expect(choice).toBeVisible();
  await expect(choice).not.toContainText(/只含部分股票|起完整/);
  await page.goto(`${url}#/stock/${ADDED}`);
  await expect(page.getByRole("heading", { name: /股票11/ })).toBeVisible();
}

test("中证500 is added to 沪深300: paused halfway what is there stays and is said, it goes on before that, and at the end every page has the new stocks", async ({ page, apps: { fresh, open } }) => {
  const { url } = await open();
  await whole300(page, url, fresh);
  await expect(await on500(page, url)).toContainText("数据只含部分股票");
  await page.goto(`${url}#/data`);
  await firstPiece(page);
  await inCard(page).getByRole("button", { name: "暂停" }).click();
  await expect(card(page)).toContainText("扩大数据范围已暂停，已经补上的部分保留。");
  await expect(inBar(page)).toHaveCount(0);
  const since = await widerSince(page);
  expect(since > FLOOR, since).toBe(true);
  await expect(card(page)).toContainText(`沪深300 + 中证500已补到 ${since}，更早的部分还没补。`);
  await expect(await on500(page, url)).toContainText(`${since.slice(0, 7)} 起完整`);
  await page.goto(`${url}#/data`);
  await carryOn(page).click();
  await expect(inCard(page)).toBeVisible();
  await done(page, url);
});

test("the App closed halfway: opened again the widening does not go on by itself, the card says how far it got, and it goes on from there when asked to", async ({ page, apps: { fresh, open } }) => {
  const app = await open();
  await whole300(page, app.url, fresh);
  await firstPiece(page);
  await page.goto("about:blank");
  await app.close();
  const { url } = await open();
  await page.goto(`${url}#/data`);
  await expect(carryOn(page)).toBeEnabled();
  await expect(inCard(page)).toHaveCount(0);
  await expect(inBar(page)).toHaveCount(0);
  const since = await widerSince(page);
  expect(since > FLOOR, since).toBe(true);
  await carryOn(page).click();
  await done(page, url);
});
