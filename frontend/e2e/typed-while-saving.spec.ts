// The strategy page stays editable while a save runs. What is typed meanwhile, settings or name, stays as unsaved changes
// of the strategy that opens next: the same one, the new one, or the copy. The save's answer is held back to type.
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test } from "./fixtures";


const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;

const bar = (page: Page) => page.getByRole("region", { name: "策略状态" });
const field = (page: Page) => page.getByLabel("策略名称");
/** Holds the answer to the next save back until the returned function is called. */
async function holdSave(page: Page) {
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  let asked = () => {};
  const answered = new Promise<void>((done) => (asked = done));
  await page.route("**/api/strategy_save", async (route) => {
    const response = await route.fetch();
    asked();
    await held;
    await route.fulfill({ response });
  });
  return { answered, release: () => release() };
}

for (const mode of ["form", "code"] as const) {
  /** One more change of the settings, or of the text. */
  const change = async (page: Page, hold: string) => {
    if (mode === "form") {
      await page.getByLabel("持有", { exact: true }).fill(hold);
      await page.keyboard.press("Tab");
    } else {
      await page.getByRole("textbox", { name: "策略代码" }).focus();
      await page.keyboard.press("Control+End");
      await page.keyboard.type(" ");
    }
  };
  /** What was changed, as the strategy has it saved: the hold count, or the spaces typed after the text. */
  const saved = async (request: APIRequestContext, id: string) => {
    const s = await (await request.post("api/strategy_show", { data: { id } })).json();
    return { name: s.name, changed: mode === "form" ? s.strategy.top_n : s.code.length - code.length };
  };

  for (const [what, how] of [["a new version", "保存"], ["a strategy saved the first time", "保存"], ["a copy", "另存为"]] as const) {
    test(`${mode}: what is typed while ${what} is saved stays, settings alone or the name alone; with nothing typed it is saved`, async ({ page, request }) => {
      // The strategy reads again last of all: the next editor then opens on the draft as the save leaves it.
      await page.route("**/api/strategy_show", async (route) => {
        const response = await route.fetch();
        await new Promise((done) => setTimeout(done, 400));
        await route.fulfill({ response });
      });
      for (const typed of ["nothing", "settings", "name"] as const) {
        await test.step(`typed: ${typed}`, async () => {
          const name = `e2e-保存中-${mode}-${how}-${typed}-${STAMP}`;
          if (what === "a strategy saved the first time") {
            // Written where no editor is open: an open one writes its own draft.
            await page.goto("#/strategy?view=list");
            await expect(page.getByRole("region", { name: "我的策略" })).toBeVisible();
            await page.evaluate((d) => localStorage.setItem("wequant.strategy.draft", JSON.stringify(d)), { id: null, name, ...(mode === "form" ? { spec } : { spec: {}, code }) });
            await page.goto("#/strategy?new=1");
          } else {
            const { id } = await (await request.post("api/strategy_save", { data: { ...(mode === "form" ? { strategy: spec } : { code }), name } })).json();
            await page.goto(`#/strategy?id=${id}`);
          }
          await expect(field(page)).toHaveValue(name);
          await change(page, "7");
          const before = page.url();
          const save = await holdSave(page);
          await bar(page).getByRole("button", { name: how, exact: true }).click();
          await save.answered;
          if (typed === "settings") await change(page, "9");
          if (typed === "name") await field(page).fill(`${name}-改`);
          // The page has taken it in: a key pressed as the answer arrives may fall between the two editors.
          const typedIn = () => page.evaluate(() => JSON.parse(localStorage.getItem("wequant.strategy.draft") ?? "null"));
          if (typed === "settings") await expect.poll(async () => (mode === "form" ? (await typedIn()).spec.top_n : (await typedIn()).code.length - code.length)).toBe(mode === "form" ? 9 : 2);
          if (typed === "name") await expect.poll(async () => (await typedIn()).name).toBe(`${name}-改`);
          save.release();
          if (what !== "a new version") await expect(page).not.toHaveURL(before);

          const first = { name: how === "另存为" ? `${name}（副本）` : name, changed: mode === "form" ? 7 : 1 };
          const next = typed === "settings" ? { ...first, changed: mode === "form" ? 9 : 2 } : typed === "name" ? { ...first, name: `${name}-改` } : first;
          await expect(bar(page).locator(".state")).toHaveText(typed === "nothing" ? "已保存" : "草稿：有未保存的修改");
          await expect(field(page)).toHaveValue(next.name);
          const id = new URL(page.url()).hash.replace(/^.*id=/, "");
          expect(await saved(request, id)).toEqual(first);
          await page.unroute("**/api/strategy_save");
          if (typed !== "nothing") await bar(page).getByRole("button", { name: "保存", exact: true }).click();
          await expect(bar(page).locator(".state")).toHaveText("已保存");
          expect(await saved(request, id)).toEqual(next);
        });
      }
    });
  }
}

test("a strategy saved the first time opens where the page was, not at its top", async ({ page }) => {
  await page.route("**/api/strategy_show", async (route) => {
    const response = await route.fetch();
    await new Promise((done) => setTimeout(done, 400));
    await route.fulfill({ response });
  });
  await page.goto("#/strategy?view=list");
  await page.evaluate((d) => localStorage.setItem("wequant.strategy.draft", JSON.stringify(d)), { id: null, name: `e2e-第一次保存-${STAMP}`, spec });
  await page.goto("#/strategy?new=1");
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await page.evaluate(() => window.scrollTo(0, 400));
  const at = () => page.evaluate(() => Math.round(window.scrollY));
  await expect.poll(at).toBe(400);
  // Pressed where it is: a click would first scroll to it.
  await bar(page).getByRole("button", { name: "保存", exact: true }).dispatchEvent("click");
  await expect(page).toHaveURL(/id=/);
  await expect(bar(page).locator(".state")).toHaveText("已保存");
  expect(await at()).toBe(400);
});
