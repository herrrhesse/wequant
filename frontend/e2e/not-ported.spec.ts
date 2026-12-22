// When operations fail, the pages say so: nothing stays at 正在读取… for good, every failed read is said where its
// result would be, and a button that needs what failed is greyed instead of doing nothing. The failure here is the
// Rust version's not_ported, for every operation it does not compute yet: against the Rust version the real answers,
// against Python the same answers stood in by the fixture (everythingNotPorted). Each "greyed" check holds while the
// operations it names are not ported; once they are, the page has what it needs and the check no longer applies.
import type { Page } from "@playwright/test";
import { expect, operationOf, PORTED, PORTED_KNOWN, test, withApi } from "./fixtures";

test.use({ everythingNotPorted: true, allowConsole: [/status of 422/] });
test.skip(!withApi, "needs the API");
test.skip(!PORTED_KNOWN, "no wq for the operations the Rust version computes (wq ops; cargo build -p wq-cli): the same checks run against the Rust version itself in desktop.yml's screens job");

interface Case {
  hash: string;
  /** Buttons greyed while every operation listed is not ported. */
  greyed?: { name: string; exact?: boolean; unless: string[] }[];
  /** Texts that would be untrue with those operations failing. */
  untrue?: { text: RegExp; unless: string[] }[];
}

const CASES: Case[] = [
  { hash: "#/" },
  { hash: "#/setup" },
  {
    hash: "#/strategy?new=1",
    greyed: [{ name: "保存", exact: true, unless: ["strategy_validate"] }],
    untrue: [{ text: /有 \d+ 处要改|左边有 \d+ 处需要修改/, unless: ["strategy_validate"] }],
  },
  { hash: "#/strategy?view=list", untrue: [{ text: /\d+ 个策略/, unless: ["strategy_list"] }] },
  { hash: "#/strategy?new=pick" },
  { hash: "#/picks", greyed: [{ name: "选股", exact: true, unless: ["strategy_list"] }, { name: "临时调整", unless: ["strategy_list"] }] },
  { hash: "#/backtest", greyed: [{ name: "开始回测", unless: ["strategy_list", "data_calendar"] }] },
  { hash: "#/data", greyed: [{ name: "扩大数据范围…", unless: ["data_status"] }, { name: "更改位置…", unless: ["data_status"] }] },
  { hash: "#/stock/600030.SH" },
];

const applies = (unless: string[]) => unless.some((op) => !PORTED.has(op));

/** The operations that failed while the page loaded. An fs_list of a folder is none once folder_check has answered for
 * the same folder: the page asks that instead (api/folders.ts), and has what it wanted to know. */
function failures(page: Page): Set<string> {
  const failed = new Set<string>();
  page.on("response", (r) => {
    const op = r.headers()["x-wq-not-ported"];
    const listing = () => `fs_list ${(r.request().postDataJSON() as { path: string }).path}`;
    if (op) failed.add(op === "fs_list" ? listing() : op);
    else if (r.ok() && operationOf(r.url(), r.request().method()) === "folder_check") failed.delete(listing());
  });
  return failed;
}

for (const c of CASES) {
  test(`${c.hash}: with the operations the Rust version lacks failing, nothing stays at 正在读取…, the failures are said, and what needs them is greyed`, async ({ page }) => {
    const failed = failures(page);
    await page.goto(c.hash);
    await page.waitForLoadState("networkidle");
    await expect(page.getByText("正在读取…")).toHaveCount(0);
    if (failed.size) await expect(page.getByRole("alert").first()).toBeVisible();
    for (const b of c.greyed ?? []) if (applies(b.unless)) await expect(page.locator("main").getByRole("button", { name: b.name, exact: b.exact })).toBeDisabled();
    for (const u of c.untrue ?? []) if (applies(u.unless)) await expect(page.locator("main")).not.toContainText(u.text);
  });
}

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
