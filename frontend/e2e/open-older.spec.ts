// 策略: a strategy whose newest version does not open (its file changed by hand, or saved by a newer WeQuant) goes on
// from an older one, or from what the browser still has of it. The files are really changed, of strategies of these
// tests' own, and put back; what cannot be brought about in both versions is posed.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { APIRequestContext, Locator, Page } from "@playwright/test";
import { expect, rust, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs the API");
// strategy_show refuses the version (422); what the App cannot do yet does too.
test.use({ allowConsole: [/status of (422|500)/] });

const HOME = (rust ? process.env.WQ_RUST_APP_HOME : process.env.WQ_DEMO_HOME) ?? "";
const CHANGED = "文件被改动：保存后的策略版本文件被手工改过";
const ask = async (request: APIRequestContext, op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
const changedFiles = new Map<string, string>();
/** Changes a version's file, as by hand: its content is not what was saved. */
function change(id: string, n: number, how = (text: string) => text.replace(/"top_n": ?\d+/, '"top_n": 99')) {
  const file = join(HOME, "strategies", id, `${n}.json`);
  const was = readFileSync(file, "utf8");
  changedFiles.set(file, was);
  writeFileSync(file, how(was));
  expect(readFileSync(file, "utf8")).not.toBe(was);
  return () => readFileSync(file, "utf8");
}
test.afterEach(() => {
  for (const [file, was] of changedFiles) writeFileSync(file, was);
  changedFiles.clear();
});

// Of these tests alone: a strategy with the content of one saved already is not chosen when it is imported, as other
// files' tests do.
const FACTORS = [{ name: "26 日涨跌幅", expr: { text: "C / REF(C, 26) - 1", period: "day" } }];
/** A strategy of the test's own with a version for each number of stocks held. */
async function saved(request: APIRequestContext, name: string, ...tops: number[]) {
  let id: string | null = null;
  for (const top_n of tops) ({ id } = (await ask(request, "strategy_save", { strategy: { factors: FACTORS, top_n }, id, name })) as { id: string });
  return id!;
}
const card = (page: Page) => page.getByRole("region", { name: "打不开这个策略" });
const history = (page: Page) => page.getByRole("region", { name: "修改历史" });
const rows = (page: Page) => history(page).locator(".hist-list > *");
const state = (page: Page) => page.locator(".strat-bar .state");
const held = (page: Page) => page.getByLabel("持有", { exact: true });
/** The user comes back to the window: the strategy, not read yet, is asked for again. */
async function comeBack(page: Page) {
  const answered = page.waitForResponse((r) => r.url().endsWith("/api/strategy_show") && (r.request().postDataJSON() as { n?: number }).n === undefined);
  await page.evaluate(() => window.dispatchEvent(new Event("visibilitychange")));
  await answered;
}
/** Marks an element, to tell it from another put in its place. */
const mark = (at: Locator) => at.evaluate((x: HTMLElement) => void (x.dataset.marked = "yes"));
const marked = (at: Locator) => expect(at).toHaveAttribute("data-marked", "yes");

test("an older version opens in place of the newest one that does not, and once saved the strategy opens again; another that was changed too says so and stays in the list", doesNotNeed("screen"), async ({ page, request }) => {
  const id = await saved(request, "e2e-older", 5, 6, 7);
  const files = [change(id, 1), change(id, 3)];
  const before = files.map((read) => read());
  const asked: (number | undefined)[] = [];
  page.on("request", (r) => void (r.url().endsWith("/api/strategy_show") && asked.push((r.postDataJSON() as { n?: number }).n)));
  await page.goto(`#/strategy?id=${id}`);
  await expect(card(page).getByRole("alert")).toContainText(CHANGED);
  await expect(card(page)).toContainText("以前保存的版本还能打开：在修改历史里选一个，保存以后就接着用它。");
  await expect(card(page)).not.toContainText("上次在编辑页里的内容");
  await expect(card(page).locator("button, a")).toHaveText(["修改历史", "我的策略", "新建"]);
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).nth(0)).toHaveClass("hist-bad");
  await expect(rows(page).nth(0)).toContainText(`当前保存的${CHANGED}`);
  await expect(rows(page).nth(1)).toHaveAttribute("aria-pressed", "true");
  await expect(history(page).locator(".main")).toContainText(/保存的版本.*在沪深全部股票中/s);
  expect(asked).not.toContain(3); // refused already
  // Nobody knew of the oldest until it was read: its reason is beside it, and another can be picked.
  await rows(page).nth(2).click();
  await expect(rows(page).nth(2)).toHaveClass("hist-bad");
  await expect(rows(page).nth(2)).toContainText(CHANGED);
  await expect(history(page).getByRole("button", { name: "打开这一版" })).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`strategy\\?id=${id}$`));
  // Asked for again, the newest is refused again: the list stays, with what was found of the oldest.
  await mark(history(page));
  await comeBack(page);
  await marked(history(page));
  await expect(rows(page).nth(2)).toContainText(CHANGED);
  await rows(page).nth(1).click();
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  await expect(held(page)).toHaveValue("6");
  await expect(state(page)).toHaveText("草稿：有未保存的修改");
  await mark(held(page));
  await comeBack(page);
  await marked(held(page));
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toHaveText(/^打开的是 \d{4}-\d\d-\d\d \d\d:\d\d(:\d\d)? 保存的版本，还没有保存。保存以后，这个策略就用它；打不开的那一版不会动。$/);
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state(page)).toHaveText("已保存");
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toHaveCount(0);
  // Saved, it is over: a later read that fails is said, and does not bring the older version back.
  await page.route("**/api/strategy_show", (route) => route.fulfill({ status: 500, json: { name: "INTERNAL", exit: 1, message: "failed on purpose in the test", detail: [], complete: true } }));
  await held(page).fill("8");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(card(page).getByRole("alert")).toBeVisible();
  await expect(held(page)).toHaveCount(0);
  // Not a refusal, so it may pass: no other version is offered in its place.
  await page.waitForLoadState("networkidle");
  await expect(card(page).locator("button, a")).toHaveText(["我的策略", "新建"]);
  await page.unroute("**/api/strategy_show");
  await page.reload();
  await expect(held(page)).toHaveValue("8");
  await expect(state(page)).toHaveText("已保存");
  expect(await ask(request, "strategy_show", { id })).toMatchObject({ n: 5, strategy: { top_n: 8 } });
  expect(await ask(request, "strategy_show", { id, n: 4 })).toMatchObject({ strategy: { top_n: 6 } });
  expect(files.map((read) => read())).toEqual(before);
});

test("what the browser still has of the strategy goes on too, the content of the version that does not open among it; opening an older one asks before it replaces that", doesNotNeed("screen"), async ({ page, request }) => {
  const id = await saved(request, "e2e-left", 5, 6);
  await page.goto(`#/strategy?id=${id}`);
  await expect(held(page)).toHaveValue("6");
  await expect(state(page)).toHaveText("已保存");
  change(id, 2);
  await page.reload();
  await expect(card(page)).toContainText("上次在编辑页里的内容也还留着，可以接着编辑，保存以后就是新的一版。");
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  const question = history(page).getByRole("alertdialog");
  await expect(question).toContainText("上次在编辑页里的内容还没有保存，打开这一版会换掉它。");
  await question.getByRole("button", { name: "不换" }).click();
  await expect(question).toHaveCount(0);
  await card(page).getByRole("button", { name: "接着编辑" }).click();
  // The backend knows this content as the 2nd version's: it can be saved all the same.
  await expect(held(page)).toHaveValue("6");
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toContainText("这是上次在编辑页里的内容，还没有保存。");
  await expect(state(page)).toHaveText("草稿：有未保存的修改");
  await page.reload();
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  await question.getByRole("button", { name: "换掉，打开这一版" }).click();
  await expect(held(page)).toHaveValue("5");
  await page.reload();
  await card(page).getByRole("button", { name: "接着编辑" }).click();
  await expect(held(page)).toHaveValue("5");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state(page)).toHaveText("已保存");
  expect(await ask(request, "strategy_show", { id })).toMatchObject({ n: 3, strategy: { top_n: 5 } });
});

test("a code strategy's older version opens with its text as it was saved", doesNotNeed("screen"), async ({ page, request }) => {
  const text = (top: number) => `{\n  "factors": [{"name": "26 日涨幅", "expr": {"text": "C / REF(C, 26) - 1"}}],\n  "top_n": ${top}\n}`;
  const { id } = await ask(request, "strategy_save", { code: text(6), name: "e2e-older-code" });
  await ask(request, "strategy_save", { code: text(7), id, name: "e2e-older-code" });
  change(id, 2, (t) => `${t} `.replace(/7/g, "8"));
  await page.goto(`#/strategy?id=${id}`);
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  await expect(page.getByRole("textbox", { name: "策略代码" })).toHaveValue(text(6));
  await expect(state(page)).toHaveText("草稿：有未保存的修改");
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toContainText("保存以后，这个策略就用它");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state(page)).toHaveText("已保存");
  expect(await ask(request, "strategy_show", { id })).toMatchObject({ n: 3, code: text(6) });
});

test("what is typed in an older version stays when the strategy is asked for again, and in what was gone on with; opened by then, the strategy has it as unsaved", doesNotNeed("screen"), async ({ page, request }) => {
  const text = (top: number) => `{\n  "factors": [{"name": "26 日涨幅", "expr": {"text": "C / REF(C, 26) - 1"}}],\n  "top_n": ${top}\n}`;
  const { id } = await ask(request, "strategy_save", { code: text(8), name: "e2e-typed-older" });
  await ask(request, "strategy_save", { code: text(9), id, name: "e2e-typed-older" });
  change(id, 2, (t) => `${t} `.replace(/9/g, "3"));
  const box = page.getByRole("textbox", { name: "策略代码" });
  await page.goto(`#/strategy?id=${id}`);
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  await expect(box).toHaveValue(text(8));
  await box.fill(text(11));
  await mark(box);
  await comeBack(page);
  await marked(box);
  await expect(box).toHaveValue(text(11));
  await page.reload();
  await card(page).getByRole("button", { name: "接着编辑" }).click();
  await expect(box).toHaveValue(text(11));
  await box.fill(text(12));
  await mark(box);
  await comeBack(page);
  await marked(box);
  await expect(box).toHaveValue(text(12));
  // The file is as it was again: the strategy opens, and what was typed is a change to it.
  for (const [file, was] of changedFiles) writeFileSync(file, was);
  await comeBack(page);
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toHaveCount(0);
  await expect(box).toHaveValue(text(12));
  await expect(state(page)).toHaveText("草稿：有未保存的修改");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state(page)).toHaveText("已保存");
  expect(await ask(request, "strategy_show", { id })).toMatchObject({ n: 3, code: text(12) });
});

test("one a newer WeQuant saved is not said to be damaged; with no other version that opens there is only the reason", async ({ page, request }) => {
  const id = await saved(request, "e2e-newer", 5, 6, 7);
  const listed = "第 3 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
  const hint = `这个策略的${listed}。可以先在「修改历史」里打开其他版本`;
  const lost = "第 2 版的文件读不出来，打不开";
  const refuse = (code: string) => ({ status: 422, json: { exit: 2, name: "USAGE", message: "refused", detail: [{ code, message: "refused", loc: [], path: null, position: null, hint }], complete: true } });
  await page.route("**/api/strategy_show", (route) => ((route.request().postDataJSON() as { n?: number }).n === 1 ? route.fallback() : route.fulfill(refuse("saved_by_newer"))));
  let answer: (body: { rows: object[] }) => object = (body) => ({ ...body, unreadable: [{ n: 2, hint: lost }, { n: 3, hint: listed }] });
  await page.route("**/api/strategy_versions", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: answer(await res.json()) });
  });
  await page.goto(`#/strategy?id=${id}`);
  await expect(card(page)).toContainText("也可以先用以前保存的版本：在修改历史里选一个。保存以后，这个策略就用它，更新版本存的那一版不会动。");
  await card(page).getByRole("button", { name: "修改历史" }).click();
  // The backend's words for the list, the ones it refused the newest with being the card's.
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).nth(0).locator(".small")).toHaveText(listed);
  await expect(rows(page).nth(1).locator(".small")).toHaveText(lost);
  await expect(rows(page).nth(2)).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("main")).not.toContainText(/坏了|删除/);
  answer = (body) => ({ ...body, unreadable: [1, 2, 3].map((n) => ({ n, hint })) });
  await page.reload();
  await expect(card(page).getByRole("alert")).toContainText(hint);
  await page.waitForLoadState("networkidle");
  await expect(card(page).locator("button, a")).toHaveText(["我的策略", "新建"]);
  await page.unroute("**/api/strategy_versions");
  await page.route("**/api/strategy_versions", (route) => route.fulfill(refuse("saved_by_newer")));
  await page.reload();
  await expect(card(page).getByRole("alert")).toContainText(hint);
  await page.waitForLoadState("networkidle");
  await expect(card(page).locator("button, a")).toHaveText(["我的策略", "新建"]);
  await expect(page.getByRole("alert").filter({ hasText: hint })).toHaveCount(1);
});

test("a version a newer WeQuant really saved: an older one opens and is saved after it, and it stays as it is; with none that opens, the strategy is said to need the update", async ({ page, request }) => {
  test.skip(!rust, "wq-service's own answers: the App alone tells such a version from one changed by hand");
  const id = await saved(request, "e2e-really-newer", 5, 6);
  /** Version n with a rule this WeQuant does not know, under the number of a later one. */
  const byNewer = (n: number) => {
    const read = change(id, n, (text) => JSON.stringify({ ...(JSON.parse(text) as object), new_rule: { days: 3 } }));
    const file = join(HOME, "strategies", id, "meta.json");
    const meta = JSON.parse(readFileSync(file, "utf8")) as { versions: { n: number; strategy_version: number }[] };
    if (!changedFiles.has(file)) changedFiles.set(file, JSON.stringify(meta));
    meta.versions = meta.versions.map((v) => (v.n === n ? { ...v, strategy_version: 99 } : v));
    writeFileSync(file, JSON.stringify(meta));
    return read;
  };
  const read = byNewer(2);
  const before = read();
  const second = "第 2 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
  await page.goto(`#/strategy?id=${id}`);
  await expect(card(page).getByRole("alert").getByRole("listitem")).toHaveText(`这个策略的${second}。可以先在「修改历史」里打开其他版本`);
  await expect(card(page)).toContainText("更新版本存的那一版不会动。");
  await card(page).getByRole("button", { name: "修改历史" }).click();
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).nth(0).locator(".small")).toHaveText(second);
  await history(page).getByRole("button", { name: "打开这一版" }).click();
  await expect(held(page)).toHaveValue("5");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(state(page)).toHaveText("已保存");
  expect(await ask(request, "strategy_show", { id })).toMatchObject({ n: 3, strategy: { top_n: 5 } });
  expect(read()).toBe(before);
  // The usual 修改历史 says the same of it.
  await page.getByRole("button", { name: "修改历史" }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).nth(1).locator(".small")).toHaveText(second);
  for (const n of [1, 3]) byNewer(n);
  await page.reload();
  const whole = "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
  await expect(card(page).getByRole("alert").getByRole("listitem")).toHaveText(whole);
  // No older version, and wq-service saves nothing in it: what the browser has of it can become another strategy.
  await expect(card(page)).toContainText("上次在编辑页里的内容也还留着，可以接着编辑，再用「另存为」存成新的策略。");
  await expect(card(page).locator("button, a")).toHaveText(["接着编辑", "我的策略", "新建"]);
  await card(page).getByRole("link", { name: "我的策略" }).click();
  await expect(page.getByRole("region", { name: "更新版本的 WeQuant 保存的策略" }).getByRole("listitem")).toHaveText(`e2e-really-newer${whole}`);
  await page.goBack();
  await card(page).getByRole("button", { name: "接着编辑" }).click();
  await expect(held(page)).toHaveValue("5");
  await expect(page.getByRole("note", { name: "还没有保存的版本" })).toHaveText("这是上次在编辑页里的内容，还没有保存。这个策略要更新 WeQuant 以后才能改，现在请用「另存为」存成新的策略。");
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(page.getByRole("alert").filter({ hasText: "没有保存" })).toContainText(whole);
  await expect(held(page)).toHaveValue("5");
  await page.getByRole("button", { name: "另存为" }).click();
  await expect(state(page)).toHaveText("已保存");
  await expect(page).not.toHaveURL(new RegExp(id));
  const copy = new URL(page.url().replace("#/", "")).searchParams.get("id");
  expect(await ask(request, "strategy_show", { id: copy })).toMatchObject({ n: 1, name: "e2e-really-newer（副本）", strategy: { top_n: 5 } });
  expect(read()).toBe(before);
});
