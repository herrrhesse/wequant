// Every page opens with all it asks answered: no operation of a page is one the app lacks, and nothing stays at
// 正在读取… for good. What a page asks of a folder is asked again of folder_check where there is no fs_list
// (src/api/folders.ts): that is no failure once folder_check has answered.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const PAGES = ["#/", "#/setup", "#/strategy?new=1", "#/strategy?view=list", "#/strategy?new=pick", "#/picks", "#/backtest", "#/data", "#/stock/600030.SH"];

/** The operations that failed while the page loaded. */
function failures(page: Page): Set<string> {
  const failed = new Set<string>();
  page.on("response", (r) => {
    const op = /\/api\/(\w+)$/.exec(r.url())?.[1];
    if (!op || r.request().method() !== "POST") return;
    const listing = () => `fs_list ${(r.request().postDataJSON() as { path: string }).path}`;
    if (!r.ok()) failed.add(op === "fs_list" ? listing() : op);
    else if (op === "folder_check") failed.delete(listing());
  });
  return failed;
}

for (const hash of PAGES) {
  test(`${hash}: every operation the page asks is answered, and nothing stays at 正在读取…`, async ({ page }) => {
    const failed = failures(page);
    await page.goto(hash);
    await page.waitForLoadState("networkidle");
    await expect(page.getByText("正在读取…")).toHaveCount(0);
    expect([...failed]).toEqual([]);
  });
}

test.describe("a folder that does not answer", () => {
  test.use({ allowConsole: [/status of 422/] });
  test("#/setup: a folder that folder_check does not answer for either is a failure, and said", async ({ page }) => {
    const why = "没有权限打开这个文件夹";
    await page.route("**/api/folder_check", (route) =>
      route.fulfill({ status: 422, json: { exit: 2, name: "USAGE", message: "x", detail: [{ code: "no_access", message: "x", loc: ["path"], path: [], position: null, hint: why }], complete: true } }),
    );
    const failed = failures(page);
    await page.goto("#/setup");
    await expect(page.getByRole("alert").filter({ hasText: why })).toBeVisible();
    expect([...failed].filter((f) => f.startsWith("fs_list "))).toHaveLength(1);
  });
});
