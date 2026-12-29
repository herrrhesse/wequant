// 关于's 遇到问题 (src/components/Report.tsx) and what the page writes in the app's log (src/shell.ts), with a fake app
// in place of the real one, whose commands are src-tauri/src/log.rs. The operations go to the server as in a browser.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const LOG = "C:\\Users\\小明\\AppData\\Local\\io.github.herrrhesse.wequant\\logs\\wequant.log";
const ISSUES = "https://github.com/herrrhesse/wequant/issues";

/** The fake app; opens: whether the system can open what the page asks it to. */
async function fakeApp(page: Page, opens: boolean) {
  await page.addInitScript(
    ([log, can]) => {
      const w = window as unknown as Record<string, unknown>;
      const told: unknown[] = [];
      w.__wqTold = told;
      w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
      w.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        unregisterCallback: () => undefined,
        invoke: async (command: string, args: unknown) => {
          if (command === "log_path") return log;
          if (command === "update_check") return { current: "0.1.0", os: "windows", update: null };
          if (command !== "show" && command !== "page_failed") throw `no ${command} here`;
          told.push([command, args]);
          if (!can) throw "no program for it";
          return null;
        },
      };
    },
    [LOG, opens] as const,
  );
}

const told = (page: Page) => page.evaluate(() => (window as unknown as { __wqTold: unknown[] }).__wqTold);

async function about(page: Page) {
  await page.goto("#/");
  await page.getByRole("button", { name: /^关于 WeQuant/ }).click();
  return page.getByRole("dialog", { name: "关于 WeQuant 微框" });
}

test("关于 in the app says where the log is and opens its folder and the page for reports", async ({ page }) => {
  await fakeApp(page, true);
  const dialog = await about(page);
  await expect(dialog).toContainText("仅供研究学习，不构成投资建议。");
  await expect(dialog).toContainText(LOG);
  await expect(dialog).toContainText(ISSUES);
  await dialog.getByRole("button", { name: "打开文件夹" }).click();
  await dialog.getByRole("button", { name: "打开反馈页" }).click();
  await expect.poll(() => told(page)).toEqual([["show", { what: "log" }], ["show", { what: "issues" }]]);
  await expect(dialog.getByRole("alert")).toHaveCount(0);
});

test("关于 where the system opens nothing says to copy the address", async ({ page }) => {
  await fakeApp(page, false);
  const dialog = await about(page);
  await dialog.getByRole("button", { name: "打开反馈页" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("没能打开。请复制上面的内容，自己到浏览器或文件管理器里打开。");
});

test("关于 in a browser links to the page for reports and has no log", async ({ page }) => {
  const dialog = await about(page);
  await expect(dialog.getByRole("link", { name: "打开反馈页" })).toHaveAttribute("href", ISSUES);
  await expect(dialog).not.toContainText("日志");
});

test("an error of the page goes to the app's log", async ({ page }) => {
  await fakeApp(page, true);
  await page.goto("#/");
  await expect(page.locator(".app-foot")).toBeVisible();
  // As the browser tells of one; a real one would fail this test by itself (fixtures.ts).
  await page.evaluate(() => void dispatchEvent(new ErrorEvent("error", { error: new Error("the page broke here") })));
  await expect.poll(async () => JSON.stringify(await told(page))).toContain("the page broke here");
});
