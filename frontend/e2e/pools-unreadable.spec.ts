// Stock pools the App cannot open: pools_list names their files with why, and checking a strategy that copied one gives
// pool_unreadable in place of pool_drift. Both are the App's own, given from a route here for every case;
// unreadable-rust.spec.ts shows wq-service's answers for a damaged file.
import type { Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();
const factors = [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }];
const BAD = "这个股票池的文件坏了，打不开";
const NAMED = "这不是 WeQuant 起的文件名，没有当成股票池读取";

/** pools_list as the App gives it when these pools' files do not open, with a file that is no pool's beside them. */
async function closed(page: Page, ids: string[]) {
  await page.route("**/api/pools_list", async (route) => {
    const { rows } = await (await route.fetch()).json();
    const unreadable = [...ids.map((id) => ({ file: `${id}.json`, code: "bad_file", hint: BAD })), { file: "我的备份.json", code: "bad_name", hint: NAMED }];
    await route.fulfill({ json: { rows: rows.filter((r: { id: string }) => !ids.includes(r.id)), unreadable } });
  });
}

test("自定义名单: a strategy whose pool does not open says so in the selector and in the notes, calls it neither changed nor deleted, and lists the files on 展开", doesNotNeed("expr_indicators", "screen", "data_securities"), async ({ page, request }) => {
  const post = async (op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
  const codes = ["600030.SH", "600036.SH"];
  const name = `e2e-打不开-${STAMP}`;
  const pool = await post("pools_save", { name, codes });
  const other = await post("pools_save", { name: `${name}-另一个`, codes: codes.slice(0, 1) });
  const { id } = await post("strategy_save", { strategy: { pool: { stocks: { codes, pool_id: pool.id, pool_name: name } }, factors, top_n: 1 }, name });
  await closed(page, [pool.id]);
  await page.route("**/api/labels", async (route) => {
    const labels = await (await route.fetch()).json();
    const own = { code: "pool_unreadable", label: "股票池现在读不出来", template: "这个策略引用的股票池{pool}现在读不出来（{reason}），策略仍用它自己存的那份名单", params: ["pool", "reason"], optional: {}, repeat: null };
    labels.warnings = [...(labels.warnings as { code: string }[]).filter((w) => w.code !== own.code), own];
    await route.fulfill({ json: labels });
  });
  await page.route("**/api/strategy_validate", async (route) => {
    const check = await (await route.fetch()).json();
    const own = (check.pool_drift ?? null) !== null || route.request().postDataJSON().strategy?.pool?.stocks?.pool_id === pool.id;
    await route.fulfill({ json: own ? { ...check, pool_drift: null, warnings: [...(check.warnings ?? []), { code: "pool_unreadable", text: "x", params: { pool: `「${name}」`, reason: "它的文件坏了" } }] } : check });
  });
  await page.goto(`#/strategy?id=${id}`);
  const picker = page.locator(".pool-picker");
  const note = page.getByRole("list", { name: "提示" }).getByRole("listitem");
  await expect(note.filter({ hasText: "股票池现在读不出来：" })).toHaveText(`股票池现在读不出来：这个策略引用的股票池「${name}」现在读不出来（它的文件坏了），策略仍用它自己存的那份名单`);
  await expect(picker.locator("option:checked")).toHaveText(`${name}（打不开）`);
  await expect(picker).toContainText(`来自股票池“${name}”（2 只）`);
  await expect(picker).not.toContainText(/股票池已有改动|已经删除/);
  await expect(picker.getByRole("button", { name: "更新为最新名单" })).toHaveCount(0);

  const files = picker.getByRole("list", { name: "打不开的股票池" });
  await expect(files).toBeHidden();
  await picker.getByText("有 2 个股票池打不开", { exact: true }).click();
  await expect(files.getByRole("listitem")).toHaveText([`${pool.id}.json${BAD}`, `我的备份.json${NAMED}`]);

  await picker.getByLabel("股票池", { exact: true }).selectOption(other.id);
  await expect(picker).toContainText(`来自股票池“${name}-另一个”（1 只）`);
  await expect(picker.locator("option", { hasText: "（打不开）" })).toHaveCount(0);
  await expect(note.filter({ hasText: "股票池现在读不出来" })).toHaveCount(0);
});

test("自定义名单: with every pool closed the selector does not say there is none; without the field nothing is said", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: { pool: { stocks: { codes: ["600030.SH"] } }, factors, top_n: 1 }, name: `e2e-没有股票池-${STAMP}` } })).json();
  await page.goto(`#/strategy?id=${id}`);
  const picker = page.locator(".pool-picker");
  await expect(picker.locator("option").first()).toHaveText(/^(选一个股票池|还没有股票池)$/);
  await expect(picker.locator("details")).toHaveCount(0);
  const { rows } = await (await request.post("api/pools_list", { data: {} })).json();
  await closed(page, rows.map((r: { id: string }) => r.id));
  await page.reload();
  await expect(picker.locator("option")).toHaveText(["股票池都打不开"]);
  await expect(picker.getByText(`有 ${rows.length + 1} 个股票池打不开`, { exact: true })).toBeVisible();
});

test("自定义名单: a pool the strategy keeps no name of is not left blank, closed or deleted", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const post = async (op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
  const codes = ["600030.SH"];
  const pool = await post("pools_save", { name: `e2e-无名-${STAMP}`, codes });
  await post("pools_save", { name: `e2e-无名-${STAMP}-另一个`, codes });
  const { id } = await post("strategy_save", { strategy: { pool: { stocks: { codes, pool_id: pool.id } }, factors, top_n: 1 }, name: `e2e-无名-${STAMP}` });
  await closed(page, [pool.id]);
  await page.goto(`#/strategy?id=${id}`);
  const picker = page.locator(".pool-picker");
  await expect(picker.locator("option:checked")).toHaveText("（打不开的股票池）");
  await expect(picker).toContainText("名单里有 1 只股票");
  await expect(picker).not.toContainText("“”");
  await page.unroute("**/api/pools_list");
  await post("pools_delete", { id: pool.id });
  await page.reload();
  await expect(picker.locator("option:checked")).toHaveText("（已经删除的股票池）");
});
