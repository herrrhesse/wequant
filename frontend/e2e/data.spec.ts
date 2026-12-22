// 数据: every button and state of the data page and the status bar's 更新 and 回到最新版本, beyond the flows in
// flows.spec.ts (the folder, the scope, the setup). Reads are held (never shown as empty), fail (said where their
// result would be) and come back empty (said). Writes that would change the e2e home for later tests (approving a data
// problem, cleaning up, the storage settings, an imported version, an update) answer from a route here: what is
// checked is what the page sends and says. Synthetic values only (D20).
import type { Page, Route } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs the API");
test.use({ allowConsole: [/status of (409|500)/] });

const fail = (status: number) => (route: Route) =>
  route.fulfill({ status, json: { name: status === 409 ? "LOCKED" : "INTERNAL", exit: status === 409 ? 4 : 1, message: "failed on purpose in the test", detail: [], complete: true } });

/** An operation's real answer with these fields changed. */
const changed = (page: Page, op: string, fields: (body: Record<string, unknown>) => Record<string, unknown>) =>
  page.route(`**/api/${op}`, async (route) => {
    const res = await route.fetch();
    const body = (await res.json()) as Record<string, unknown>;
    await route.fulfill({ response: res, json: { ...body, ...fields(body) } });
  });

const region = (page: Page, name: string) => page.getByRole("region", { name, exact: true });

test("数据问题 while read: no tab says there is nothing to decide; each tab's own empty text after; a failed read is said", async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route("**/api/data_resolve_list", async (route) => {
    await gate;
    await route.fallback();
  });
  await page.goto("#/data");
  const card = region(page, "数据问题");
  await expect(card).toBeVisible();
  await page.waitForTimeout(500);
  await expect(card.locator(".empty")).toHaveCount(0);
  release();
  await expect(card.locator(".empty")).toContainText("现在没有要你决定的数据问题");
  const tabs = card.getByRole("group", { name: "状态" });
  await expect(tabs.getByRole("button", { name: "待批准 0" })).toHaveAttribute("aria-pressed", "true");
  await tabs.getByRole("button", { name: "已批准" }).click();
  await expect(card.locator(".empty")).toHaveText("还没有批准过的处理。");
  await expect(tabs.getByRole("button", { name: "已批准 0" })).toHaveAttribute("aria-pressed", "true");
  await tabs.getByRole("button", { name: "已驳回" }).click();
  await expect(card.locator(".empty")).toHaveText("还没有驳回过的处理。");
  await page.unroute("**/api/data_resolve_list");
  await page.route("**/api/data_resolve_list", fail(500));
  await page.reload();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(card.locator(".empty")).toHaveCount(0);
});

test("数据问题 to decide: a proposal shows its level, kind and help; 批准 sends the 批注 typed and 驳回 its default; a failed decision is said; 在 K 线上查看 opens the stock on that day; a link for one stock and day lists only those, × lists all", async ({ page }) => {
  const row = { code: "600030.SH", date: "2024-03-01", kind: "price_mismatch", fields: ["close", "amount"], take: "seed", values: {}, category: "rule", level: "suspicious", verifications: [], evidence: "closes 10.00 and 10.10; the stored close repeats the seed's", status: "proposed", approval: "" };
  const other = { ...row, code: "000001.SZ", date: "2024-03-04", take: "mystery", fields: ["turnover"], evidence: "" };
  const asked: Record<string, unknown>[] = [];
  await page.route("**/api/data_resolve_list", async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    asked.push(body);
    const rows = body.status !== "proposed" ? [] : [row, other].filter((r) => !body.code || (r.code === body.code && r.date === body.date));
    await route.fulfill({ json: { total: rows.length, offset: 0, limit: 200, counts: [], rows } });
  });
  const sent: Record<string, unknown>[] = [];
  await page.route("**/api/data_resolve_approve", async (route) => {
    sent.push(route.request().postDataJSON());
    await route.fulfill({ json: { status: "approved", matched: 1, changed: 1 } });
  });
  await page.route("**/api/data_resolve_reject", fail(409));
  await page.goto("#/data");
  const card = region(page, "数据问题");
  await expect(card.locator(".issue")).toHaveCount(2);
  const item = card.locator(".issue").first();
  await expect(item.locator(".badge")).toHaveText("可疑");
  await expect(item).toContainText("价格不一致（已改正）");
  await expect(item).toContainText("两个来源的开高低收不一致");
  // What it suggests, by name; the backend's English sentence folded away; a take or field with no name as it is.
  await expect(item).toContainText("建议：保留本地原有的数据（收盘价、成交额）");
  const raw = item.locator("details");
  await expect(raw.locator("summary")).toHaveText("原始说明（英文）");
  await expect(raw.getByText(row.evidence)).toBeHidden();
  await raw.locator("summary").click();
  await expect(raw.getByText(row.evidence)).toBeVisible();
  await expect(card.locator(".issue").nth(1)).toContainText("建议：采用 mystery（turnover）");
  await expect(card.locator(".issue").nth(1).locator("details")).toHaveCount(0);
  await item.getByLabel("批注").fill("已核对交易所公告");
  await item.getByRole("button", { name: "批准" }).click();
  await expect.poll(() => sent).toEqual([{ code: "600030.SH", date: "2024-03-01", kind: "price_mismatch", note: "已核对交易所公告" }]);
  await item.getByLabel("批注").fill("");
  await item.getByRole("button", { name: "驳回" }).click();
  await expect(item.getByRole("alert")).toBeVisible();
  await item.getByRole("link", { name: "在 K 线上查看 ›" }).click();
  await expect(page).toHaveURL(/#\/stock\/600030\.SH\?date=2024-03-01&from=data$/);
  asked.length = 0;
  await page.goto("#/data?code=600030.SH&date=2024-03-01");
  await expect(card.locator(".tag.acc")).toContainText("只看 600030.SH 2024-03-01");
  await expect.poll(() => asked.at(-1)).toMatchObject({ code: "600030.SH", date: "2024-03-01" });
  await expect(card.locator(".issue")).toHaveCount(1);
  await card.getByRole("link", { name: "看全部" }).click();
  await expect(page).toHaveURL(/#\/data$/);
  await expect(card.locator(".tag.acc")).toHaveCount(0);
  await expect(card.locator(".issue")).toHaveCount(2);
});

test("导入时的改动: folded with the backend's count; 展开 lists each change with its stock linked on that day, 收起 folds it; a failed read is said, folded or not", async ({ page, request }) => {
  const issues = (await (await request.post("api/data_issues", { data: { limit: 200, codes: null } })).json()) as { total: number; rows: { code: string; date: string }[] };
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(fold).toContainText(`${issues.total} 条`);
  await expect(card.locator("table")).toHaveCount(0);
  await fold.click();
  await expect(fold).toContainText("收起 ▾");
  await expect(card.locator("tbody tr")).toHaveCount(issues.rows.length);
  if (issues.rows[0]) {
    await card.locator("tbody tr").first().getByRole("link").click();
    await expect(page).toHaveURL(new RegExp(`#/stock/${issues.rows[0].code.replace(".", "\\.")}\\?date=${issues.rows[0].date}&from=data$`));
    await page.goBack();
    // Back on the page, folded or as it was left: either way, unfolded to fold it next.
    await expect(fold).toBeVisible();
    if ((await fold.getAttribute("aria-expanded")) === "false") await fold.click();
    await expect(card.locator("tbody tr")).toHaveCount(issues.rows.length);
  }
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(card.locator("table")).toHaveCount(0);
  await page.route("**/api/data_issues", fail(500));
  await page.reload();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
});

test("导入时的改动 with none: unfolded, it says the import changed nothing", async ({ page }) => {
  await changed(page, "data_issues", () => ({ total: 0, rows: [], counts: [] }));
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  await card.getByRole("button", { name: /导入时的改动/ }).click();
  await expect(card).toContainText("导入时没有改动数据。");
  await expect(card.locator("table")).toHaveCount(0);
});

test("导入时的改动 opens folded each time the page is entered, also when the page left was gone back from before its code had loaded", async ({ page }) => {
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  // The stock page's code held: going back before it loads.
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  await page.route("**/assets/StockPage-*.js", async (route) => {
    await gate;
    await route.fallback();
  });
  await card.locator("tbody tr").first().getByRole("link").click();
  await expect(page).toHaveURL(/#\/stock\//);
  // The stock page waiting for its code: the data page is no longer shown.
  await expect(page.getByRole("main").getByText("正在读取…")).toBeVisible();
  await expect(card).toBeHidden();
  await page.goBack();
  await expect(page).toHaveURL(/#\/data$/);
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  release();
});

test("退市处理: folded at first; open, the backend's counts and every delisted stock, each kind filtering the table, an empty kind said; a failed read is said", async ({ page, request }) => {
  const data = (await (await request.post("api/data_delistings", { data: {} })).json()) as { counts: { total: number }; rows: { code: string; kind: string; day: string | null }[] };
  await page.goto("#/data");
  const fold = page.locator("details.fold-card", { has: page.locator("summary", { hasText: "退市处理" }) });
  await expect(fold).not.toHaveAttribute("open");
  await fold.locator("summary").click();
  const card = fold.getByRole("region", { name: "退市处理" });
  await expect(card.locator(".stat").first()).toContainText(`退市股${data.counts.total}`);
  await expect(card.locator("tbody tr")).toHaveCount(Math.max(data.rows.length, 1));
  const kinds = card.getByRole("group", { name: "分类" });
  for (const [kind, label] of [["forced", "强制退市"], ["merger", "吸收合并"], ["suspension", "长期停牌"], ["unknown", "原因不明"]] as const) {
    const button = kinds.getByRole("button", { name: label });
    if ((await button.count()) === 0) continue;
    await button.click();
    const n = data.rows.filter((r) => r.kind === kind).length;
    if (n) await expect(card.locator("tbody tr"), kind).toHaveCount(n);
    else await expect(card.locator("tbody"), kind).toHaveText("这一类没有退市股");
  }
  await kinds.getByRole("button", { name: "全部" }).click();
  const first = data.rows[0];
  if (first) {
    await card.locator("tbody tr").first().getByRole("link").click();
    await expect(page).toHaveURL(new RegExp(`#/stock/${first.code.replace(".", "\\.")}.*from=delistings`));
    await page.goBack();
  }
  await page.route("**/api/data_delistings", fail(500));
  await page.reload();
  await fold.locator("summary").click();
  await expect(fold.getByRole("alert")).toBeVisible();
});

test("版本历史: each version with its reason; 导出 downloads it; 从文件导入版本 sends the file and says what it imported; a failed 固定, switch or import is said", async ({ page }) => {
  await page.goto("#/data");
  const card = region(page, "版本历史");
  const rows = card.locator(".version-row");
  await expect(rows.first()).toBeVisible();
  await expect(rows.first().locator(".tag", { hasText: "最新" })).toBeVisible();
  await expect(rows.first().getByRole("button", { name: "切换到这个版本使用" })).toBeDisabled();
  await expect(rows.first()).toContainText(/ · 生成于 \d{4}-\d{2}-\d{2} \d{2}:\d{2}/);
  const download = page.waitForEvent("download");
  await rows.first().getByRole("button", { name: "导出" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toMatch(/\.wqver$/);
  await expect(card.getByRole("status")).toHaveText("已导出，浏览器开始下载");
  // The import, answered here: an imported version would change the versions later tests see.
  const imported: unknown[] = [];
  await page.route("**/api/data_import", async (route) => {
    imported.push(route.request().postDataJSON());
    await route.fulfill({ json: { data_version: 99, data_version_name: "20251231.9" } });
  });
  await card.locator('input[type=file][accept=".wqver"]').setInputFiles({ name: file.suggestedFilename(), mimeType: "application/octet-stream", buffer: (await import("node:fs")).readFileSync((await file.path())!) });
  await expect(card.getByRole("status")).toHaveText("已导入版本 20251231.9");
  expect(imported).toEqual([{ path: expect.stringMatching(/\.wqver$/) }]);
  for (const [op, click] of [
    ["data_import", () => card.locator('input[type=file][accept=".wqver"]').setInputFiles({ name: "x.wqver", mimeType: "application/octet-stream", buffer: Buffer.from("x") })],
    ["data_pin_version", () => rows.nth(1).getByRole("button", { name: /固定/ }).click()],
    ["data_use_version", () => rows.nth(1).getByRole("button", { name: "切换到这个版本使用" }).click()],
  ] as const) {
    await page.unroute("**/api/data_import");
    await page.route(`**/api/${op}`, fail(500));
    await click();
    await expect(card.getByRole("alert"), op).toBeVisible();
    await page.unroute(`**/api/${op}`);
    await page.reload();
  }
  await expect(page.getByRole("region", { name: "正在使用旧版本" })).toHaveCount(0);
});

test("版本历史: kept versions that do not read (the App's data_status) are named under the list with the backend's reason and no buttons; with none, nothing is said", async ({ page }) => {
  await page.goto("#/data");
  const card = region(page, "版本历史");
  const block = region(page, "读不出来的旧版本");
  // The versions that read: each row has its 导出.
  const rows = card.locator(".version-row").filter({ has: page.getByRole("button", { name: "导出" }) });
  await expect(rows.first()).toBeVisible();
  const n = await rows.count();
  await expect(block).toHaveCount(0);
  await expect(card.getByText("读不出来")).toHaveCount(0);
  const unreadable = [
    { id: 41, hint: "〔后端〕这个版本的清单文件坏了。" },
    { id: 7, hint: "〔后端〕这个版本缺少数据文件。" },
  ];
  await changed(page, "data_status", () => ({ unreadable_versions: unreadable }));
  await page.reload();
  await expect(block).toContainText("有 2 个旧版本读不出来");
  for (const v of unreadable) {
    await expect(block.getByText(`版本 ${v.id}`, { exact: true })).toBeVisible();
    await expect(block.getByText(v.hint, { exact: true })).toBeVisible();
  }
  await expect(block.locator("a, button, input, select")).toHaveCount(0);
  // Under the versions that read, which stay as they were.
  await expect(rows).toHaveCount(n);
  expect((await block.boundingBox())!.y).toBeGreaterThan((await rows.last().boundingBox())!.y);
});

test("存储: 清理 offers what it would free and says what it removed; the archive limit and versions kept are saved when the box is left, never key by key (a version count whole); 0 or less refused beside the box and not saved; a failed preview, change or cleanup is said", async ({ page }) => {
  const cleanups: unknown[] = [];
  await page.route("**/api/storage_cleanup", async (route) => {
    const body = route.request().postDataJSON() as { dry_run: boolean };
    const res = await route.fetch();
    const real = (await res.json()) as Record<string, unknown>;
    const usage = real.before as Record<string, number>;
    if (!body.dry_run) cleanups.push(body);
    await route.fulfill({ response: res, json: { ...real, before: { ...usage, free: 3 * 1024 ** 2 }, files_removed: 7, runs_removed: ["r1", "r2"] } });
  });
  const updates: unknown[] = [];
  await page.route("**/api/settings_update", async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    updates.push(body);
    await route.fulfill({ json: { runs_limit_gb: 2, keep_versions: 5, version_in_use: null, pinned_versions: [], pinned_runs: [], problems: [], ...Object.fromEntries(Object.entries(body).filter(([, v]) => v !== null)) } });
  });
  await page.goto("#/data");
  const card = region(page, "存储");
  const clean = card.getByRole("button", { name: /^清理可清理的部分/ });
  await expect(clean).toHaveText("清理可清理的部分（约 3.0 MB）");
  await clean.click();
  await expect(card.getByRole("status")).toHaveText("已清理：删除 7 个文件、2 个回测存档");
  expect(cleanups).toEqual([{ dry_run: false }]);
  const limit = card.getByLabel("回测存档上限");
  const keep = card.getByLabel("数据版本保留个数");
  await limit.fill("3.5");
  await limit.press("Tab");
  await keep.fill("2.6");
  await keep.press("Tab");
  await limit.fill("0");
  await limit.press("Tab");
  await expect.poll(() => updates).toEqual([{ runs_limit_gb: 3.5 }, { keep_versions: 3 }]);
  // Refused where it is typed, not saved, the box back at the saved value.
  await expect(card.getByRole("alert")).toHaveText("上限要大于 0，没有保存");
  await expect(limit).toHaveValue("2");
  await keep.fill("0.4");
  await keep.press("Enter");
  await expect(card.getByText("至少保留 1 个版本，没有保存")).toBeVisible();
  await expect(keep).toHaveValue("5");
  // Typed key by key: saved once, when the box is left (not 1, then 12).
  updates.length = 0;
  await limit.click();
  await limit.press("Control+a");
  await limit.pressSequentially("12");
  await page.waitForTimeout(300);
  expect(updates).toEqual([]);
  await limit.press("Tab");
  await expect.poll(() => updates).toEqual([{ runs_limit_gb: 12 }]);
  await expect(card.getByText("上限要大于 0，没有保存")).toHaveCount(0);
  // Failures.
  await page.unroute("**/api/storage_cleanup");
  await page.route("**/api/storage_cleanup", fail(500));
  await page.reload();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(clean).toBeDisabled();
  await page.unroute("**/api/storage_cleanup");
  await page.unroute("**/api/settings_update");
  await page.route("**/api/settings_update", fail(500));
  await page.reload();
  await expect(card.getByRole("alert")).toHaveCount(0);
  await limit.fill("4");
  await limit.press("Tab");
  await expect(card.getByRole("alert")).toBeVisible();
});

test("存储位置: the trading calendar's span and how many days; a failed status read is said and 更改位置… is greyed; 重新运行首次启动向导 opens the setup", async ({ page, request }) => {
  const cal = (await (await request.post("api/data_calendar", { data: {} })).json()) as { first: string; last: string; dates: string[] };
  await page.goto("#/data");
  const card = region(page, "存储位置");
  await expect(card).toContainText(`交易日历 ${cal.first} 至 ${cal.last}，共 ${cal.dates.length.toLocaleString("en-US")} 个交易日`);
  await expect(card).toContainText(/数据、版本和回测存档共 [\d.]+ (KB|MB|GB) · 缓存/);
  await expect(card.getByRole("button", { name: "更改位置…" })).toBeEnabled();
  await card.getByRole("link", { name: "重新运行首次启动向导 ›" }).click();
  await expect(page).toHaveURL(/#\/setup$/);
  await page.route("**/api/data_status", fail(500));
  await page.goto("#/data");
  await page.reload();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(card.getByRole("button", { name: "更改位置…" })).toBeDisabled();
});

test("更新到今天: shown only when the backend says an update is due; one that cannot start is said beside it, and nothing starts", async ({ page }) => {
  const bar = page.getByRole("region", { name: "数据状态" });
  await page.goto("#/data");
  await expect(bar).toContainText("本地最新交易日");
  await expect(bar.getByRole("button", { name: "更新到今天" })).toHaveCount(0);
  await changed(page, "data_status", () => ({ update_due: true }));
  const started: unknown[] = [];
  await page.route("**/api/jobs_start", async (route) => {
    started.push(route.request().postDataJSON());
    await fail(409)(route);
  });
  await page.reload();
  await bar.getByRole("button", { name: "更新到今天" }).click();
  await expect(bar.getByRole("alert")).toBeVisible();
  expect(started).toEqual([{ kind: "data_update", request: {} }]);
  await expect(bar.getByRole("status", { name: "正在更新" })).toHaveCount(0);
});

test("回到最新版本 that fails is said under the notice, which stays", doesNotNeed("data_use_version"), async ({ page }) => {
  await changed(page, "data_status", (s) => ({ using_old_version: true, version_in_use: (s.version_list as { id: number }[]).at(-1)?.id ?? s.current_version }));
  await page.route("**/api/data_use_version", fail(500));
  await page.goto("#/");
  const notice = page.getByRole("region", { name: "正在使用旧版本" });
  await notice.getByRole("button", { name: "回到最新版本" }).click();
  await expect(notice.getByRole("alert")).toBeVisible();
  await expect(notice).toBeVisible();
});
