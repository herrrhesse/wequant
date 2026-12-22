// What the strategy pages say when the system does not let a strategy's files be read or written (no permission, open in
// another program): what did not happen, the backend's reason, and the notes on such a strategy. The refusals are
// wq-service's own answers (no_access), given from a route: Python has no such answer.
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;

async function saved(request: APIRequestContext, name: string, what: object): Promise<string> {
  return (await (await request.post("api/strategy_save", { data: { ...what, name: `${name}-${STAMP}` } })).json()).id;
}
// Two notes on reading a saved version: one about that version, one about the strategy, whatever its draft is.
const unread = { code: "meta_unreadable", text: "meta.json cannot be read now", params: { reason: "没有权限" } };
const rebuilt = { code: "meta_rebuilt", text: "meta.json disagreed with the version files", params: { versions: 1 } };

/** The labels with the App's meta_unreadable, its sentence short. */
async function appLabels(page: Page) {
  await page.route("**/api/labels", async (route) => {
    const labels = await (await route.fetch()).json();
    const own = { code: "meta_unreadable", label: "策略索引现在读不了", template: "meta.json 现在读不了（{reason}）", params: ["reason"], optional: {}, repeat: null };
    labels.warnings = [...(labels.warnings as { code: string }[]).filter((w) => w.code !== own.code), own];
    await route.fulfill({ json: labels });
  });
}

/** The strategy as strategy_show gives it while its meta.json cannot be read, its id in place of its name, until
 * readable() lets it be read; hold() keeps the answers after that back until release(). */
async function unreadable(page: Page, id: string) {
  await appLabels(page);
  let read = false;
  let held: Promise<void> = Promise.resolve();
  let release = () => {};
  await page.route("**/api/strategy_show", async (route) => {
    if (route.request().postDataJSON().id !== id) return route.continue();
    const shown = await (await route.fetch()).json();
    if (!read) return route.fulfill({ json: { ...shown, name: id, warnings: [rebuilt, unread] } });
    await held;
    await route.fulfill({ json: shown });
  });
  await page.goto(`#/strategy?id=${id}`);
  await expect(page.getByLabel("策略名称")).toHaveValue(id);
  return {
    readable: () => void (read = true),
    hold: () => void (held = new Promise((done) => (release = done))),
    release: () => release(),
  };
}
const saveButton = (page: Page) => page.getByRole("region", { name: "策略状态" }).getByRole("button", { name: "保存", exact: true });
const state = (page: Page) => page.locator(".strat-bar .state");
/** The strategy's name and how many versions it has, as saved. */
async function now(request: APIRequestContext, id: string) {
  const s = await (await request.post("api/strategy_show", { data: { id } })).json();
  return [s.name, s.n];
}

for (const [mode, what] of [["form", { strategy: spec }], ["code", { code }]] as const) {
  test.describe(`a ${mode} strategy whose meta.json cannot be read when it is opened`, () => {
    const edit = async (page: Page, hold = "6") => {
      if (mode === "form") {
        await page.getByLabel("持有", { exact: true }).fill(hold);
        await page.keyboard.press("Tab");
      } else {
        await page.getByRole("textbox", { name: "策略代码" }).focus();
        await page.keyboard.press("Control+End");
        await page.keyboard.type(" ");
      }
      await expect(state(page)).toHaveText("草稿：有未保存的修改");
    };

    test("a name typed meanwhile is the one saved; what is typed while it reads again stays, name and settings, and is saved next", async ({ page, request }) => {
      const id = await saved(request, `e2e-typed-${mode}`, what);
      const strategy = await unreadable(page, id);
      const name = page.getByLabel("策略名称");
      await edit(page);
      await name.fill(`e2e-输入-${mode}-${STAMP}`);
      strategy.readable();
      strategy.hold();
      await saveButton(page).click();
      await expect.poll(() => now(request, id)).toEqual([`e2e-输入-${mode}-${STAMP}`, 2]);
      await name.fill(`e2e-再改-${mode}-${STAMP}`);
      await edit(page, "8");
      strategy.release();
      await expect(page.getByRole("list", { name: "提示" })).toHaveCount(0);
      await expect(name).toHaveValue(`e2e-再改-${mode}-${STAMP}`);
      await expect(state(page)).toHaveText("草稿：有未保存的修改");
      await saveButton(page).click();
      await expect.poll(() => now(request, id)).toEqual([`e2e-再改-${mode}-${STAMP}`, 3]);
    });

    test("另存为 names the copy 新策略（副本）, not after the id, and leaves the strategy as it was", async ({ page, request }) => {
      const id = await saved(request, `e2e-copied-${mode}`, what);
      await unreadable(page, id);
      await page.getByRole("button", { name: "另存为" }).click();
      await expect(page.getByLabel("策略名称")).toHaveValue("新策略（副本）");
      await expect(page).not.toHaveURL(new RegExp(id));
      const copy = new URL(page.url()).hash.replace(/^.*id=/, "");
      expect(await now(request, copy)).toEqual(["新策略（副本）", 1]);
      expect(await now(request, id)).toEqual([`e2e-copied-${mode}-${STAMP}`, 1]);
    });
  });
}

test("选股: a variant of a strategy whose name cannot be read is saved as 新策略（变体）, not after its id", async ({ page, request }) => {
  const id = await saved(request, "e2e-variant", { strategy: spec });
  await unreadable(page, id);
  await page.goto(`#/picks?id=${id}`);
  await page.getByRole("button", { name: "临时调整" }).click();
  await page.getByLabel("20 日涨跌幅 权重").fill("4");
  await page.getByRole("button", { name: "另存为新策略" }).click();
  await expect(page.getByLabel("策略名称")).toHaveValue("新策略（变体）");
});
