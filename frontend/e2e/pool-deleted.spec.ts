// A strategy whose stock pool was deleted: it keeps its own copy of the list, and nothing offers to edit or take a list
// from a pool that is gone.
import { expect, test, withApi } from "./fixtures";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();

test("自定义名单: deleting the strategy's stock pool says it is deleted at once and after a reload, offers no update and no edit, and the strategy keeps its list", async ({ page, request }) => {
  const post = async (op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
  const { rows } = await post("data_securities", { query: "6000", limit: 3 });
  const codes = rows.map((r: { code: string }) => r.code);
  const name = `e2e-deleted-${STAMP}`;
  const pool = await post("pools_save", { name, codes });
  const strategy = { pool: { stocks: { codes, pool_id: pool.id, pool_name: name } }, factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 2 };
  const { id } = await post("strategy_save", { strategy, name });
  await page.goto(`#/strategy?id=${id}`);
  const picker = page.locator(".pool-picker");
  const edit = picker.getByRole("button", { name: "编辑", exact: true });
  const deleted = picker.getByText("这个股票池已经删除，策略仍用自己存的那份名单", { exact: true });
  await expect(picker).toContainText(`来自股票池“${name}”（3 只）`);
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await expect(deleted).toHaveCount(0);

  page.on("dialog", (ask) => void ask.accept());
  await edit.click();
  await page.getByRole("dialog", { name: "编辑股票池" }).getByRole("button", { name: "删除这个股票池" }).click();
  for (const reload of [false, true]) {
    if (reload) await page.reload();
    await expect(deleted).toBeVisible();
    await expect(picker).toContainText(`来自股票池“${name}”（3 只）`);
    await expect(picker).not.toContainText("股票池已有改动");
    await expect(picker.getByRole("button", { name: "更新为最新名单" })).toHaveCount(0);
    await expect(edit).toBeDisabled();
  }
  const kept = await post("strategy_show", { id });
  expect(kept.strategy.pool.stocks.codes).toEqual(codes);
  // Another pool can still be chosen, and is no longer called deleted.
  const other = await post("pools_save", { name: `${name}-2`, codes: codes.slice(0, 2) });
  await page.reload();
  // The selector names the deleted one, not the first of the others.
  await expect(picker.locator("option:checked")).toHaveText(`${name}（已经删除）`);
  await picker.getByLabel("股票池").selectOption(other.id);
  await expect(picker).toContainText(`来自股票池“${name}-2”（2 只）`);
  await expect(deleted).toHaveCount(0);
  await expect(edit).toBeEnabled();
});
