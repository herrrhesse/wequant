// Files that do not read, as wq-service itself answers for them (WQ_BACKEND=rust only): saved strategies, a strategy's
// versions, stock pools, the settings, an older data version and the trading calendar, damaged in the App data directory scripts/e2e.mjs exports, which every test gets
// back as it was. The fields are the App's own, so against Python flows.spec.ts and data.spec.ts give them from a route,
// with every case; here the real fields and hints are shown.
import { cpSync, existsSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, sep } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { expect, rust, test } from "./fixtures";

test.skip(!rust, "damaged files as wq-service answers for them: against the Rust version only (WQ_BACKEND=rust)");

// The backtests, the preview and the storage are not ported yet: Chrome logs their 422.
test.use({ allowConsole: [/status of 422/] });

/** The App data directory in the sandbox scripts/e2e.mjs made for this run. An error for any other folder, or none, so
 * that nothing outside the sandbox is ever deleted. */
function sandboxed(): { app: string; kept: string } {
  const { WQ_RUST_APP_HOME: home, WQ_E2E_SCRATCH: scratch } = process.env;
  if (!home || !scratch) throw new Error("WQ_RUST_APP_HOME and WQ_E2E_SCRATCH name no sandbox: run it with npm run e2e");
  const [app, sandbox] = [realpathSync(home), realpathSync(dirname(scratch))];
  if (!app.startsWith(sandbox + sep)) throw new Error(`${app} is not in the run's sandbox ${sandbox}: nothing was deleted`);
  return { app, kept: join(scratch, "app-home-kept") };
}
/** What the tests change: the versions and what names them, the settings, and the strategies and stock pools, of which each test starts
 * with none. */
const CHANGED = ["manifest.json", "versions", "settings.json", "trading_days.json", "strategies", "pools"];

test.beforeEach(() => {
  const { app, kept } = sandboxed();
  rmSync(kept, { recursive: true, force: true });
  mkdirSync(kept, { recursive: true });
  for (const f of CHANGED) if (existsSync(join(app, f))) cpSync(join(app, f), join(kept, f), { recursive: true });
  for (const f of ["strategies", "pools"]) rmSync(join(app, f), { recursive: true, force: true });
});

test.afterEach(() => {
  const { app, kept } = sandboxed();
  for (const f of CHANGED) {
    rmSync(join(app, f), { recursive: true, force: true });
    if (existsSync(join(kept, f))) cpSync(join(kept, f), join(app, f), { recursive: true });
  }
});

interface Meta {
  versions: { n: number; saved_at: string }[];
}
/** The demo home's strategy as Python saved it: its index and its version's file. */
const demo = () => {
  const folder = join(process.env.WQ_DEMO_HOME ?? "", "strategies", "demo-momentum");
  return { meta: JSON.parse(readFileSync(join(folder, "meta.json"), "utf8")) as Meta, version: readFileSync(join(folder, "1.json"), "utf8") };
};
/** A file whose end was never written. */
const cut = (text: string) => text.slice(0, text.length / 2);

/** Read whole, in the App's smallest window and in a narrower one: nothing of it is cut off. */
async function seenWhole(page: Page, said: Locator) {
  const size = page.viewportSize()!;
  for (const width of [1024, 420]) {
    await page.setViewportSize({ width, height: 800 });
    await said.scrollIntoViewIfNeeded();
    await expect(said, `${width}`).toBeInViewport({ ratio: 1 });
    expect(await said.evaluate((x) => [x, ...x.querySelectorAll("*")].every((y) => y.scrollWidth <= y.clientWidth + 1 || getComputedStyle(y).display === "inline")), `${width}`).toBe(true);
  }
  await page.setViewportSize(size);
}

/** A saved strategy of these files. */
function put(id: string, files: Record<string, string>) {
  const folder = join(sandboxed().app, "strategies", id);
  mkdirSync(folder, { recursive: true });
  for (const [name, text] of Object.entries(files)) writeFileSync(join(folder, name), text);
}

test("我的策略: a strategy with no file that reads and one a newer WeQuant saved are named with wq-service's hints, beside one that reads", async ({ page }) => {
  const { meta, version } = demo();
  put("s-good", { "meta.json": JSON.stringify({ ...meta, id: "s-good", name: "读得出来的" }), "1.json": version });
  put("s-cut", { "meta.json": cut(JSON.stringify(meta)), "1.json": cut(version) });
  put("s-newer", { "meta.json": JSON.stringify({ ...meta, id: "s-newer", name: "更新版本存的", format: 2 }), "1.json": version });
  await page.goto("#/strategy?view=list");
  const block = page.getByRole("region", { name: "读不出来的策略" });
  const newer = page.getByRole("region", { name: "更新版本的 WeQuant 保存的策略" });
  await expect(block.getByRole("heading")).toHaveText("有 1 个策略读不出来，文件还在，没有被删除");
  await expect(block.getByRole("listitem")).toHaveText(["s-cut这个策略的版本文件都读不出来，打不开"]); // no name: its meta.json does not read either
  await expect(newer.getByRole("heading")).toHaveText("有 1 个策略是更新版本的 WeQuant 保存的，没有坏，更新 WeQuant 以后就能看");
  await expect(newer.getByRole("listitem")).toHaveText(["更新版本存的这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看"]);
  await expect(page.locator(".strategy-item")).toHaveCount(1);
  await expect(page.locator(".strategy-item")).toContainText("读得出来的");
});

test("修改历史: the versions whose files do not read, listed by meta.json or not, have wq-service's hints; the one that reads is compared", async ({ page }) => {
  const { meta, version } = demo();
  const versions = [meta.versions[0]!, { ...meta.versions[0]!, n: 2 }, { ...meta.versions[0]!, n: 3 }];
  // The 3rd (the one saved now) reads; the 2nd does not; the 4th neither, and meta.json does not list it.
  put("s-part", { "meta.json": JSON.stringify({ ...meta, id: "s-part", name: "坏了两版", versions }), "1.json": version, "2.json": cut(version), "3.json": version, "4.json": "{" });
  await page.goto("#/strategy?id=s-part");
  await page.getByRole("button", { name: "修改历史" }).click();
  const history = page.getByRole("region", { name: "修改历史" });
  const items = history.locator(".hist-list > *");
  await expect(items).toHaveCount(4);
  await expect(items.nth(0)).toHaveText("第 4 版第 4 版的文件读不出来，打不开");
  await expect(items.nth(2)).toContainText("第 2 版的文件读不出来，打不开");
  await expect(history.locator(".hist-bad")).toHaveCount(2);
  await expect(history.locator(".hist-list button")).toHaveCount(2);
  await expect(items.nth(1)).toHaveAttribute("aria-pressed", "true");
  await expect(history.getByRole("alert")).toHaveCount(0);
});

test("版本历史: an older version whose record does not read says so in wq-service's words, under the one in use, and cannot be gone back to", async ({ page }) => {
  // A second version, current, made of the first one's record; then the first one's is cut short.
  const { app } = sandboxed();
  const file = (n: number) => join(app, "versions", `${n}.json`);
  const manifest = join(app, "manifest.json");
  const first = readFileSync(file(1), "utf8");
  writeFileSync(file(2), JSON.stringify({ ...(JSON.parse(first) as object), id: 2 }));
  writeFileSync(manifest, JSON.stringify({ ...(JSON.parse(readFileSync(manifest, "utf8")) as object), current: 2, previous: 1, last_id: 2 }));
  writeFileSync(file(1), cut(first));
  await page.goto("#/data");
  const rows = page.getByRole("region", { name: "版本历史", exact: true }).locator(".version-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0).locator(".tag")).toHaveText("正在使用");
  await expect(rows.nth(1).locator(".big")).toHaveText("版本 1");
  await expect(rows.nth(1).locator(".tag")).toHaveText(["上一版", "读不出来"]);
  await expect(rows.nth(1)).toContainText("versions/1.json");
  await expect(rows.nth(1).getByRole("button")).toHaveCount(0);
});

test("自定义名单: a strategy's pool whose file is damaged has wq-service's note, and its file and hint among those that do not open", async ({ page, request }) => {
  const post = async (op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
  const codes = ["600030.SH", "600036.SH"];
  const pool = await post("pools_save", { name: "坏了的", codes });
  await post("pools_save", { name: "好的", codes });
  const strategy = { pool: { stocks: { codes, pool_id: pool.id, pool_name: "坏了的" } }, factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 1 };
  const { id } = await post("strategy_save", { strategy, name: "用坏了的池子" });
  const file = join(sandboxed().app, "pools", `${pool.id}.json`);
  writeFileSync(file, cut(readFileSync(file, "utf8")));
  await page.goto(`#/strategy?id=${id}`);
  const picker = page.locator(".pool-picker");
  await expect(page.getByRole("list", { name: "提示" }).getByRole("listitem").filter({ hasText: "股票池" })).toHaveText(
    "股票池现在读不出来：这个策略引用的股票池「坏了的」现在读不出来（它的文件坏了），没法比较名单有没有变化；策略仍用它自己存的那份名单",
  );
  await expect(picker.locator("option:checked")).toHaveText("坏了的（打不开）");
  await expect(picker).not.toContainText(/股票池已有改动|已经删除|更新为最新名单/);
  await picker.getByText("有 1 个股票池打不开", { exact: true }).click();
  const { unreadable } = await post("pools_list", {});
  expect(unreadable).toHaveLength(1);
  await expect(picker.getByRole("list", { name: "打不开的股票池" }).getByRole("listitem")).toHaveText([`${pool.id}.json${unreadable[0].hint}`]);
});

test("存储: what is wrong in settings.json is said in wq-service's words; the limit typed again puts its line right, and the other stays", async ({ page }) => {
  const file = join(sandboxed().app, "settings.json");
  writeFileSync(file, JSON.stringify({ later: 1, runs_limit_gb: 0 }));
  await page.goto("#/data");
  const card = page.getByRole("region", { name: "存储", exact: true });
  const lines = card.getByRole("note", { name: "设置的问题" }).locator("span");
  const unknown = "settings.json 里的“later”不是设置项，没有用到；保存设置时会原样留着";
  await expect(lines).toHaveText([unknown, "回测存档上限（runs_limit_gb）不是大于 0 的数，现在按 2 GB 算，也不清理回测存档：请重新设置上限"]);
  const limit = card.getByLabel("回测存档上限");
  await expect(limit).toHaveValue("2");
  await limit.fill("2");
  await limit.press("Tab");
  await expect(lines).toHaveText([unknown]);
  expect(JSON.parse(readFileSync(file, "utf8"))).toMatchObject({ later: 1, runs_limit_gb: 2 });
});

test("交易日历: one that does not read is said on the data page; where 调仓日 and a weekly 试算 need it, wq-service's whole reason stands in their place, and a daily one goes on", async ({ page, request }) => {
  writeFileSync(join(sandboxed().app, "trading_days.json"), '{"days": [');
  await page.goto("#/data");
  await expect(page.getByRole("note", { name: "读不出来的文件" }).locator("span")).toHaveText([
    "交易日历（trading_days.json）读不出来：用到周线或月线的选股、解释和公式试算，还有调仓日程，现在都不能用；别的不受影响。更新一次数据会重新写好它，或者从备份恢复这个文件",
  ]);
  const why = "交易日历（trading_days.json）读不出来，不知道数据之后哪天开市：更新一次数据会重新写好它，或者从备份恢复这个文件";
  const { meta, version } = demo();
  put("s-good", { "meta.json": JSON.stringify({ ...meta, id: "s-good", name: "读得出来的" }), "1.json": version });
  await page.goto("#/strategy?id=s-good");
  const days = page.getByRole("alert").filter({ hasText: "接下来的调仓日" });
  await expect(days).toHaveText(`接下来的调仓日没有读出来：${why}`);
  await seenWhole(page, days);

  const { rows } = (await (await request.post("api/data_securities", { data: { query: "60", limit: 1 } })).json()) as { rows: { code: string }[] };
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const row = page.locator(".cond").filter({ has: page.getByLabel("公式", { exact: true }) });
  await row.getByLabel("公式", { exact: true }).fill("M:=MA(C,5);\nXG:C>M;");
  await row.getByRole("button", { name: "展开编辑、帮助和试算" }).click();
  const box = page.getByRole("dialog");
  const stock = box.getByRole("searchbox", { name: "试算的股票" });
  await stock.fill(rows[0]!.code);
  await expect(box.getByRole("option").first()).toContainText(rows[0]!.code);
  await stock.press("Enter");
  const table = box.getByRole("table", { name: "试算结果" });
  const refused = box.getByRole("region", { name: "试算" }).getByRole("alert");
  for (const period of ["周线", "月线"]) {
    await box.getByRole("group", { name: "周期" }).getByRole("button", { name: period }).click();
    await box.getByRole("button", { name: "试算", exact: true }).click();
    await expect(refused, period).toHaveText(`没有试算${why}`);
    await expect(table, period).toHaveCount(0);
    await seenWhole(page, refused);
  }
  await box.getByRole("group", { name: "周期" }).getByRole("button", { name: "日线" }).click();
  await box.getByRole("button", { name: "试算", exact: true }).click();
  await expect(table).toBeVisible();
  await expect(refused).toHaveCount(0);
});
