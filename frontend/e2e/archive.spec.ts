// Archiving strategies: put away from 我的策略 with 撤销, listed under 已归档, still opened, saved and named elsewhere.
import type { APIRequestContext, Page } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;

const post = async (request: APIRequestContext, op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
const saved = async (request: APIRequestContext, name: string, what: object = { strategy: spec }): Promise<{ id: string; name: string }> => {
  const { id } = await post(request, "strategy_save", { ...what, name: `${name}-${STAMP}` });
  return { id, name: `${name}-${STAMP}` };
};
/** Whether the strategy is archived, and how many versions it has, as saved. */
async function stored(request: APIRequestContext, id: string) {
  const row = (await post(request, "strategy_list", { archived: true })).rows.find((r: { id: string }) => r.id === id);
  return { archived: row.archived, versions: row.versions };
}
// Other tests' strategies are in the same folder: what is archived already is restored, so that the counts are this file's.
test.beforeEach(async ({ request }) => {
  for (const r of (await post(request, "strategy_list", { archived: true })).rows) if (r.archived) await post(request, "strategy_archive", { id: r.id, restore: true });
});
/** The archived strategies before the others: the list is in the order of the ids, which are random. */
async function archivedFirst(page: Page) {
  await page.route("**/api/strategy_list", async (route) => {
    const all = await (await route.fetch()).json();
    await route.fulfill({ json: { ...all, rows: [...all.rows.filter((r: { archived: boolean }) => r.archived), ...all.rows.filter((r: { archived: boolean }) => !r.archived)] } });
  });
}
const list = (page: Page) => page.getByRole("region", { name: "我的策略" });
const card = (page: Page, name: string) => list(page).locator(".strategy-item", { hasText: name });
const fold = (page: Page) => list(page).getByRole("button", { name: /已归档（\d+）/ });
const put = (page: Page) => list(page).getByRole("list", { name: "已归档的策略" });
const said = (page: Page) => list(page).getByRole("status", { name: "归档结果" });

test("归档 puts a strategy away at once; 撤销 brings back the last one only; 已归档 lists the rest, closed at first, and restores or opens them", doesNotNeed("screen", "expr_indicators"), async ({ page, request }) => {
  const [a, b, c] = [await saved(request, "e2e-归档-a"), await saved(request, "e2e-归档-b", { code }), await saved(request, "e2e-归档-c")];
  await page.goto("#/strategy?view=list");
  await expect(card(page, a.name)).toBeVisible();
  await expect(fold(page)).toHaveCount(0);
  const count = async () => Number((await list(page).getByText(/^\d+ 个策略$/).textContent())!.replace(/\D/g, ""));
  const before = await count();

  await card(page, a.name).getByRole("button", { name: "归档" }).click();
  await expect(said(page)).toContainText(`已归档“${a.name}”，可以在“已归档”里找回`);
  await expect(card(page, a.name)).toHaveCount(0);
  await expect(fold(page)).toHaveText(/已归档（1）/);
  await expect(put(page)).toHaveCount(0);
  expect(await count()).toBe(before - 1);
  expect(await stored(request, a.id)).toEqual({ archived: true, versions: 1 });

  await card(page, b.name).getByRole("button", { name: "归档" }).click();
  await expect(said(page)).toContainText(`已归档“${b.name}”`);
  await expect(said(page)).not.toContainText(a.name);
  await said(page).getByRole("button", { name: "撤销" }).click();
  await expect(card(page, b.name)).toBeVisible();
  await expect(said(page)).toHaveCount(0);
  await expect(fold(page)).toHaveText(/已归档（1）/);

  // Restoring another one leaves what was said of the last one archived, with its 撤销.
  await card(page, c.name).getByRole("button", { name: "归档" }).click();
  await expect(said(page)).toContainText(`已归档“${c.name}”`);
  await fold(page).click();
  await put(page).getByRole("listitem").filter({ hasText: a.name }).getByRole("button", { name: "恢复" }).click();
  await expect(card(page, a.name)).toBeVisible();
  await expect(said(page)).toContainText(`已归档“${c.name}”`);
  await expect(said(page).getByRole("button", { name: "撤销" })).toBeEnabled();
  await card(page, a.name).getByRole("button", { name: "归档" }).click();
  await expect(said(page)).toContainText(`已归档“${a.name}”`);
  await said(page).getByRole("button", { name: "知道了" }).click();
  await expect(said(page)).toHaveCount(0);
  await page.reload();
  await expect(fold(page)).toHaveText(/已归档（2）/);
  await expect(put(page)).toHaveCount(0);
  await fold(page).click();
  await expect(put(page).getByRole("listitem")).toHaveCount(2);
  await put(page).getByRole("listitem").filter({ hasText: a.name }).getByRole("button", { name: "恢复" }).click();
  await expect(card(page, a.name)).toBeVisible();
  await expect(put(page).getByRole("listitem")).toHaveCount(1);
  await put(page).getByRole("link", { name: c.name }).click();
  await expect(page).toHaveURL(new RegExp(`id=${c.id}$`));
  await expect(page.getByLabel("策略名称")).toHaveValue(c.name);
});

for (const [mode, what] of [["form", { strategy: spec }], ["code", { code }]] as const) {
  test(`an archived ${mode} strategy opens and says so; a save leaves it archived; 恢复 beside it brings it back`, mode === "form" ? doesNotNeed("expr_indicators", "screen") : doesNotNeed("screen"), async ({ page, request }) => {
    const s = await saved(request, `e2e-归档-${mode}`, what);
    await page.goto(`#/strategy?id=${s.id}`);
    const note = page.getByRole("note", { name: "这个策略已归档" });
    await expect(page.getByLabel("策略名称")).toHaveValue(s.name);
    await expect(note).toHaveCount(0);
    await post(request, "strategy_archive", { id: s.id });
    await page.reload();
    await expect(note).toBeVisible();
    await page.getByLabel("策略名称").fill(`${s.name}-改`);
    await page.getByRole("region", { name: "策略状态" }).getByRole("button", { name: "保存", exact: true }).click();
    await expect(page.locator(".strat-bar .state")).toHaveText("已保存");
    await expect(note).toBeVisible();
    expect((await stored(request, s.id)).archived).toBe(true);
    await note.getByRole("button", { name: "恢复" }).click();
    await expect(note).toHaveCount(0);
    expect((await stored(request, s.id)).archived).toBe(false);
  });
}

test("a strategy archived from 我的策略 is not the one 策略 opens again", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const s = await saved(request, "e2e-归档-last");
  await archivedFirst(page);
  await page.goto(`#/strategy?id=${s.id}`);
  await expect(page.getByLabel("策略名称")).toHaveValue(s.name);
  await page.getByRole("link", { name: "我的策略", exact: true }).click();
  await card(page, s.name).getByRole("button", { name: "归档" }).click();
  await expect(said(page)).toBeVisible();
  await list(page).getByRole("link", { name: "← 回到编辑" }).click();
  await expect(page.getByLabel("策略名称")).toBeVisible();
  await expect(page.getByLabel("策略名称")).not.toHaveValue(s.name);
});

test("选股 and 回测 name an archived strategy a link opens, as archived, and offer it to nobody else; its backtest keeps its name, on 今日 too", async ({ page, request }) => {
  test.setTimeout(120_000);
  const s = await saved(request, "e2e-归档-回测", { strategy: { ...spec, top_n: 9 } });
  await page.goto(`#/backtest?use=${s.id}`);
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page).toHaveURL(/#\/backtest\?.*run=[0-9a-f]+/, { timeout: 90_000 });
  const run = page.url();
  await post(request, "strategy_archive", { id: s.id });
  await page.reload();
  const chosen = page.getByLabel("策略", { exact: true }).locator("option:checked");
  await expect(chosen).toHaveText(`${s.name}（已归档）`);
  await expect(page.getByRole("region", { name: "运行记录" }).getByRole("row").filter({ hasText: s.name }).first()).toBeVisible();
  await page.goto(`#/picks?id=${s.id}`);
  await expect(chosen).toHaveText(`${s.name}（已归档）`);
  await archivedFirst(page);
  await page.goto("#/picks");
  await page.reload();
  await expect(chosen).not.toHaveText(/已归档|正在读取|^$/);
  await expect(page.getByLabel("策略", { exact: true }).locator("option", { hasText: s.name })).toHaveCount(0);
  // Without a backtest, 回测 opens with the first strategy that is not archived.
  await page.route("**/api/runs_list", async (route) => route.fulfill({ json: { ...(await (await route.fetch()).json()), rows: [] } }));
  await page.goto("#/backtest");
  await page.reload();
  await expect(chosen).not.toHaveText(/已归档|正在读取|^$/);
  await expect(page.getByLabel("策略", { exact: true }).locator("option", { hasText: s.name })).toHaveCount(0);
  await page.unroute("**/api/runs_list");
  await page.goto("#/");
  await page.reload();
  await expect(page.getByRole("region", { name: "最近的回测" })).toContainText(s.name);
  await page.goto(run);
  await expect(chosen).toHaveText(`${s.name}（已归档）`);
});

test("在今日显示: an archived strategy leaves 今日 and comes back there once restored", doesNotNeed("screen"), async ({ page, request }) => {
  const s = await saved(request, "e2e-归档-今日");
  await page.goto("#/strategy?view=list");
  await card(page, s.name).getByRole("switch").check({ force: true });
  const followed = page.getByRole("region", { name: s.name });
  await page.goto("#/");
  await expect(followed).toBeVisible();
  await post(request, "strategy_archive", { id: s.id });
  await page.reload();
  await expect(page.getByRole("region", { name: "最近的回测" })).toBeVisible();
  await expect(followed).toHaveCount(0);
  await post(request, "strategy_archive", { id: s.id, restore: true });
  await page.reload();
  await expect(followed).toBeVisible();
});

test("with every strategy archived, 我的策略 lists them under 已归档 and does not say that none was ever saved", async ({ page, request }) => {
  await saved(request, "e2e-归档-全部");
  await page.route("**/api/strategy_list", async (route) => {
    const all = await (await route.fetch()).json();
    await route.fulfill({ json: { ...all, rows: all.rows.map((r: object) => ({ ...r, archived: true })) } });
  });
  await page.goto("#/strategy?view=list");
  await expect(fold(page)).toBeVisible();
  await expect(list(page)).toContainText("0 个策略");
  await expect(list(page)).not.toContainText("还没有保存过策略");
});

test.describe("what cannot be archived or restored", () => {
  // The refusals, logged by Chrome.
  test.use({ allowConsole: [/status of 422/] });
  const refusal = { status: 422, json: { exit: 2, name: "USAGE", message: "x", detail: [{ code: "file_in_use", message: "x", loc: ["id"], path: [], position: null, hint: "meta.json 正在被另一个程序使用" }], complete: true } };

  test("says 没有归档 or 没有恢复 with the backend's reason, and the strategy stays where it is", async ({ page, request }) => {
    const [a, b] = [await saved(request, "e2e-归档-拒绝a"), await saved(request, "e2e-归档-拒绝b")];
    await post(request, "strategy_archive", { id: b.id });
    await page.route("**/api/strategy_archive", (route) => route.fulfill(refusal));
    await page.goto("#/strategy?view=list");
    const problem = list(page).locator(".problem");
    await card(page, a.name).getByRole("button", { name: "归档" }).click();
    await expect(problem.locator("strong")).toHaveText("没有归档");
    await expect(problem.getByRole("listitem")).toHaveText("meta.json 正在被另一个程序使用");
    await expect(card(page, a.name)).toBeVisible();
    await expect(said(page)).toHaveCount(0);
    await fold(page).click();
    await put(page).getByRole("button", { name: "恢复" }).click();
    await expect(problem.locator("strong")).toHaveText("没有恢复");
    await expect(put(page).getByRole("listitem")).toHaveCount(1);
  });
});

test("a strategy whose meta.json cannot be read: the reason in full, no 归档, no 导出, and 全选 leaves it out", async ({ page, request }) => {
  const [ok, bad] = [await saved(request, "e2e-归档-好"), await saved(request, "e2e-归档-坏")];
  const reason = "meta.json 现在读不了（没有权限）：名称先显示为编号，备注和归档状态看不到，保存时间取自版本文件。这个文件本身可能没有问题，请检查它的权限，或者关掉正在使用它的程序";
  await page.route("**/api/labels", async (route) => {
    const labels = await (await route.fetch()).json();
    const own = { code: "meta_unreadable", label: "策略索引现在读不了", template: reason.replace("没有权限", "{reason}"), params: ["reason"], optional: {}, repeat: null };
    labels.warnings = [...(labels.warnings as { code: string }[]).filter((w) => w.code !== own.code), own];
    await route.fulfill({ json: labels });
  });
  await page.route("**/api/strategy_list", async (route) => {
    const all = await (await route.fetch()).json();
    const meta_unreadable = { code: "meta_unreadable", text: "x", params: { reason: "没有权限" } };
    await route.fulfill({ json: { ...all, rows: all.rows.filter((r: { id: string }) => r.id === ok.id || r.id === bad.id).map((r: { id: string }) => (r.id === bad.id ? { ...r, name: r.id, meta_unreadable } : r)) } });
  });
  let exported: string[] = [];
  await page.route("**/api/strategy_export", (route) => {
    exported = route.request().postDataJSON().ids;
    return route.continue();
  });
  await page.goto("#/strategy?view=list");
  const it = card(page, bad.id);
  await expect(it).toContainText(`策略索引现在读不了：${reason}。现在不能导出，也不能归档。`);
  await expect(it.getByRole("button", { name: "归档" })).toHaveCount(0);
  await expect(it.getByRole("button", { name: "导出" })).toBeDisabled();
  await expect(it.getByRole("checkbox", { name: /选中/ })).toBeDisabled();
  const fits = await it.evaluate((e) => [...e.querySelectorAll("*")].every((x) => x.scrollWidth <= x.clientWidth + 1 || getComputedStyle(x).overflowX === "visible"));
  expect(fits, "nothing on the card is cut off").toBe(true);
  await list(page).getByLabel("全选").check();
  await list(page).getByRole("button", { name: "导出选中的 1 个" }).click();
  await expect.poll(() => exported).toEqual([ok.id]);
});
