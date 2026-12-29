// 数据: every button and state of the data page and the status bar's 更新 and 回到最新版本, beyond the flows in
// flows.spec.ts (the folder, the scope, the setup). Reads are held (never shown as empty), fail (said where their
// result would be) and come back empty (said). Writes that would change the e2e home for later tests (approving a data
// problem, cleaning up, the storage settings, an imported version, an update) answer from a route here: what is
// checked is what the page sends and says. Synthetic values only (D20).
import type { Locator, Page, Route } from "@playwright/test";
import { asApp, asPython } from "./backend";
import { expect, rust, test, withApi } from "./fixtures";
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
  await asPython(page);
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
  await asPython(page);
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
    // The first of them: an error, if there is one.
    const [code, date] = await card.locator("tbody tr").first().locator("td").allInnerTexts();
    await card.locator("tbody tr").first().getByRole("link").click();
    await expect(page).toHaveURL(new RegExp(`#/stock/${code!.replace(".", "\\.")}\\?date=${date}&from=data$`));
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

interface Asked {
  kind?: string;
  codes?: string[] | null;
  start?: string;
  end?: string;
  limit: number;
}
const issue = (code: string, kind: string, date = "2024-03-01") => ({ table: "bars", code, date, kind, action: "own_kept", detail: null as string | null, source: "" });
type Issue = ReturnType<typeof issue>;
/** One about an index's member list, with what its detail has. */
const list = (code: string, kind: string, date: string, detail: object | null): Issue => ({ ...issue(code, kind, date), table: "index_members", action: "flagged", detail: detail && JSON.stringify(detail) });
const FEW = { check: "count", members: 296, nominal: 300 };

/** data_issues over these rows, as the backends answer: the matching ones counted by kind, the first of them listed in
 * the order of their codes, dates and kinds. */
async function issues(page: Page, all: Issue[], failing: string[] = []): Promise<Asked[]> {
  const asked: Asked[] = [];
  const key = (r: Issue) => `${r.code}/${r.date}/${r.kind}`;
  await page.route("**/api/data_issues", async (route) => {
    const q = route.request().postDataJSON() as Asked;
    asked.push(q);
    if (q.kind && failing.includes(q.kind)) return fail(500)(route);
    const rows = all.filter((r) => (!q.kind || r.kind === q.kind) && (!q.codes || q.codes.includes(r.code)) && (!q.start || r.date >= q.start) && (!q.end || r.date <= q.end));
    rows.sort((a, b) => (key(a) < key(b) ? -1 : 1));
    const counts = [...new Set(rows.map((r) => r.kind))].map((kind) => ({ table: "bars", kind, action: "own_kept", rows: rows.filter((r) => r.kind === kind).length }));
    await route.fulfill({ json: { data_version: 1, data_version_name: "20240301.1", total: rows.length, counts, rows: rows.slice(0, q.limit) } });
  });
  return asked;
}
const NOTED = Array.from({ length: 250 }, (_, i) => issue(`000${String(i + 1).padStart(3, "0")}.SZ`, "limit_breach"));

test("导入时的改动 with errors beyond the first 200 rows: how many are errors is said beside the title, folded; unfolded they come first, marked, whatever their stocks, and it is said that not all are listed", async ({ page }) => {
  const asked = await issues(page, [...NOTED, issue("600030.SH", "price_mismatch"), issue("600000.SH", "price_mismatch"), issue("600010.SH", "own_price_order"), issue("600020.SH", "volume_mismatch")]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toContainText("254 条，其中 3 条是错误展开 ▸");
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  // Kind by kind only once they are to be seen.
  expect(asked.filter((q) => q.kind)).toEqual([]);
  await fold.click();
  const rows = card.locator("tbody tr");
  await expect(rows).toHaveCount(203);
  await expect(card.locator("tbody tr td:first-child")).toContainText(["600000.SH", "600010.SH", "600030.SH", "000001.SZ", "000002.SZ"]);
  await expect(rows.nth(0)).toContainText("错误 价格不一致（已改正）");
  await expect(rows.nth(1).locator(".badge.level-error")).toHaveText("错误");
  await expect(card.locator(".badge")).toHaveCount(3);
  expect(asked.flatMap((q) => q.kind ?? []).sort()).toEqual(["own_price_order", "price_mismatch"]);
  await expect(card).toContainText("这里只列出 203 条，错误排在最前面。");
});

test("导入时的改动 all listed: the errors among them come first without another read; none, and nothing is said of errors", async ({ page }) => {
  const asked = await issues(page, [issue("000001.SZ", "limit_breach"), issue("600030.SH", "price_mismatch")]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toContainText("2 条，其中 1 条是错误");
  await fold.click();
  await expect(card.locator("tbody tr td:first-child")).toHaveText(["600030.SH", "000001.SZ"]);
  await expect(card).not.toContainText("只列出");
  expect(asked.filter((q) => q.kind)).toEqual([]);
  await page.unroute("**/api/data_issues");
  await issues(page, NOTED);
  await page.reload();
  await expect(fold).toContainText("250 条展开 ▸");
  await fold.click();
  await expect(card.locator("tbody tr")).toHaveCount(200);
  await expect(card.locator(".badge")).toHaveCount(0);
  await expect(card).toContainText("这里只列出 200 条。");
});

test("导入时的改动 of a kind the labels do not have: an error, shown by its code; while the labels do not read, nothing is called one", async ({ page }) => {
  await issues(page, [issue("000001.SZ", "limit_breach"), issue("600030.SH", "from_a_later_version")]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toContainText("2 条，其中 1 条是错误");
  await fold.click();
  await expect(card.locator("tbody tr").first()).toContainText("错误 from_a_later_version");
  await page.route("**/api/labels", fail(500));
  await page.reload();
  await expect(fold).toContainText("2 条展开 ▸");
  await fold.click();
  await expect(card.locator("tbody tr td:first-child")).toHaveText(["000001.SZ", "600030.SH"]);
  await expect(card.locator(".badge")).toHaveCount(0);
});

test("导入时的改动 whose errors of one kind do not read: said, with the other errors and the rest listed", async ({ page }) => {
  await issues(page, [...NOTED, issue("600030.SH", "price_mismatch"), issue("600010.SH", "own_price_order")], ["price_mismatch"]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  await card.getByRole("button", { name: /导入时的改动/ }).click();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(card.locator("tbody tr td:first-child")).toContainText(["600010.SH", "000001.SZ"]);
  await expect(card.locator(".badge.level-error")).toHaveCount(1);
});

/** The labels with the two kinds about member lists, which only the desktop app's updates find: the Python version has no
 * words for them. */
const listLabels = (page: Page) =>
  changed(page, "labels", (labels) => {
    const known = labels.issue_kinds as { code: string }[];
    const kind = (code: string, label: string) => ({ code, label, help: `${label}的说明`, table: "index_members", level: "suspicious", state: false, anomaly: null });
    const added = [kind("members_unusable", "成分名单没用上"), kind("member_count_off", "成分名单只数不对")];
    return { issue_kinds: [...known, ...added.filter((a) => known.every((k) => k.code !== a.code))] };
  });

test("导入时的改动 about an index's member list: how many is said beside the title, not as a warning; unfolded they come after the errors, the days without members first, each with what its detail has, and the index is no link to a stock", async ({ page }) => {
  await asApp(page);
  await listLabels(page);
  const asked = await issues(page, [
    list("000300.SH", "member_count_off", "2024-01-31", FEW),
    list("000300.SH", "members_unusable", "2024-03-01", { check: "empty", kept: true, last: "2024-03-05" }),
    list("000300.SH", "members_unusable", "2024-04-01", { check: "date", updateDate: "x" }), // as an older version wrote it
    list("000905.SH", "members_unusable", "2024-01-02", { check: "date", kept: false, last: "2024-01-04", updateDate: "x" }),
    issue("000001.SZ", "limit_breach"),
    issue("600030.SH", "price_mismatch"),
  ]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toContainText("6 条，其中 1 条是错误，4 条是指数成分名单的问题展开 ▸");
  await expect(card.locator(".warn-text")).toHaveText("1 条是错误");
  const why = card.getByText("成分名单只数不对的，名单照样用了，可能是 BaoStock 给的名单不准，不用你处理。");
  await expect(why).toHaveCount(0);
  await fold.click();
  await expect(why).toBeVisible();
  const cells = (n: number) => card.locator(`tbody tr td:nth-child(${n})`);
  await expect(cells(1)).toHaveText(["600030.SH", /^000905\.SH 中证 ?500$/, /^000300\.SH 沪深 ?300$/, /^000300\.SH/, /^000300\.SH/, "000001.SZ"]);
  await expect(cells(2)).toHaveText(["2024-03-01", "2024-01-02", "2024-01-31", "2024-03-01", "2024-04-01", "2024-03-01"]);
  await expect(cells(3)).toHaveText([
    /^错误 价格不一致/,
    "成分名单没用上 · 2024-01-02 到 2024-01-04，名单里的更新日期读不出来，这段时间没有成分股",
    "成分名单只数不对 · 实际 296 只，应有 300 只",
    "成分名单没用上 · 2024-03-01 到 2024-03-05，名单是空的，沿用上一份名单",
    "成分名单没用上 · 名单里的更新日期读不出来",
    /^[^·]+$/,
  ]);
  await expect(card.locator(".badge")).toHaveCount(1);
  await expect(card.locator("tbody a")).toHaveText(["600030.SH", "000001.SZ"]);
  // In a narrow window what a row says may take two lines, not its code or date.
  await page.setViewportSize({ width: 760, height: 800 });
  const lines = (n: number) => cells(n).evaluateAll((all) => all.map((td) => { const text = document.createRange(); text.selectNodeContents(td); return new Set([...text.getClientRects()].map((r) => Math.round(r.bottom / 10))).size; }));
  expect(Math.max(...(await lines(3)))).toBeGreaterThan(1);
  expect(await lines(2)).toEqual([1, 1, 1, 1, 1, 1]);
  expect(asked.filter((q) => q.kind)).toEqual([]);
});

test("导入时的改动 about member lists beyond the first 200 rows: asked for by kind once they are to be seen, and listed first; without a count that is off, nothing is said of one", async ({ page }) => {
  await asApp(page);
  await listLabels(page);
  const empty = list("000300.SH", "members_unusable", "2024-03-01", { check: "empty", kept: true, last: "2024-03-01" });
  const asked = await issues(page, [...NOTED, { ...empty, code: "000905.SH" }]);
  await page.goto("#/data");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toContainText("251 条，其中 1 条是指数成分名单的问题展开 ▸");
  await expect(card.locator(".warn-text")).toHaveCount(0);
  expect(asked.filter((q) => q.kind)).toEqual([]);
  await fold.click();
  const rows = card.locator("tbody tr");
  await expect(rows).toHaveCount(201);
  await expect(rows.first()).toContainText("成分名单没用上 · 名单是空的，沿用上一份名单");
  await expect(card.locator(".badge")).toHaveCount(0);
  await expect(card).toContainText("这里只列出 201 条。");
  await expect(card).not.toContainText("名单照样用了");
  expect(asked.flatMap((q) => q.kind ?? [])).toEqual(["members_unusable"]);
});

test("the App has no data problems to decide on: no card, no count in the status bar, no block to choose on 今日, and they are not asked for", async ({ page }) => {
  await asApp(page);
  const asked: string[] = [];
  page.on("request", (r) => asked.push(r.url().split("/").at(-1)!));
  await page.goto("#/");
  await page.getByRole("button", { name: "自定义" }).click();
  const choose = page.getByRole("dialog", { name: "自定义今日页" });
  await expect(choose.getByRole("checkbox")).toHaveCount(3);
  await expect(choose).not.toContainText("数据问题");
  await page.goto("#/data");
  await expect(region(page, "导入时的改动")).toContainText("条");
  await page.waitForLoadState("networkidle");
  await expect(region(page, "数据状态")).toContainText("本地最新交易日");
  // 版本历史 may lead to what a first build found wrong; there is nothing to decide on there
  await expect(page.getByText("数据问题").filter({ hasNotText: "看数据问题" })).toHaveCount(0);
  expect(asked).not.toContain("data_resolve_list");
});

test("the data page opened first, before it is known which version answers: it does not ask for data problems until then", async ({ page }) => {
  await asApp(page);
  let known!: () => void;
  const gate = new Promise<void>((r) => (known = r));
  await page.route("**/api/settings_show", async (route) => {
    await gate;
    await route.fallback();
  });
  const asked: string[] = [];
  page.on("request", (r) => asked.push(r.url().split("/").at(-1)!));
  await page.goto("#/data");
  await expect(region(page, "数据状态")).toContainText("本地最新交易日");
  await expect(region(page, "导入时的改动")).toContainText("条");
  await expect.poll(() => asked).toContain("settings_show");
  await page.waitForTimeout(300);
  expect(asked).not.toContain("data_resolve_list");
  known();
  await expect(region(page, "数据问题")).toHaveCount(0);
  await page.waitForLoadState("networkidle");
  expect(asked).not.toContain("data_resolve_list");
});

test("in the App the stock page's link to a day's change opens 导入时的改动 with only that one, brought into view; × lists all", async ({ page }) => {
  await asApp(page);
  await issues(page, [...NOTED, issue("600030.SH", "price_mismatch"), issue("600030.SH", "price_mismatch", "2024-03-04")]);
  await page.setViewportSize({ width: 1280, height: 400 }); // too low for the card to be seen where the page begins
  await page.goto("#/data?code=600030.SH&date=2024-03-04");
  const card = region(page, "导入时的改动");
  const fold = card.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  await expect(fold).toContainText("1 条，其中 1 条是错误");
  await expect(card.locator("tbody tr")).toHaveCount(1);
  await expect(card.locator("tbody tr")).toContainText("2024-03-04");
  await expect(card.locator(".tag.acc")).toContainText("只看 600030.SH 2024-03-04");
  await expect(card.locator("tbody tr")).toBeInViewport();
  await card.getByRole("link", { name: "看全部" }).click();
  await expect(page).toHaveURL(/#\/data\?changes=1$/);
  await expect(card.locator(".tag.acc")).toHaveCount(0);
  await expect(fold).toContainText("252 条，其中 2 条是错误");
  await expect(card.locator("tbody tr")).toHaveCount(202);
  await expect(card.locator("tbody tr").first()).toBeInViewport();
  // Its address opens it by itself too.
  await page.goto("about:blank");
  await page.goto("#/data?changes=1");
  await expect(card.locator("tbody tr").first()).toBeInViewport();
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

test("退市处理: a table of overrides used is said, and what the App says of one not taken yet, in its words, with or without one used; with neither, nothing", async ({ page }) => {
  const used = "退市类型用到了人工覆盖表 overrides/delisting.toml，表里的条目优先于规则。";
  const hint = "退市类型的覆盖文件 overrides/delisting.toml 改过，这里还没有用上：下次更新数据时生效";
  const fold = page.locator("details.fold-card", { has: page.locator("summary", { hasText: "退市处理" }) });
  const card = fold.getByRole("region", { name: "退市处理" });
  let answer: Record<string, unknown> = {};
  await changed(page, "data_delistings", () => answer);
  for (const [overrides, pending] of [[false, false], [true, false], [false, true], [true, true]] as const) {
    answer = { overrides, ...(pending ? { overrides_pending: { code: "changed", hint } } : {}) };
    await page.goto("#/data");
    await page.reload();
    await fold.locator("summary").click();
    await expect(card.locator(".stat").first()).toBeVisible();
    await expect(card.getByText(used, { exact: true })).toHaveCount(overrides ? 1 : 0);
    await expect(card.getByText(hint, { exact: true })).toHaveCount(pending ? 1 : 0);
    await expect(card.getByText("overrides/delisting.toml")).toHaveCount(Number(overrides) + Number(pending));
  }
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
  // The App keeps versions by their roles and has no such box: the test "with no number of versions to keep" below.
  await changed(page, "settings_show", (s) => ({ keep_versions: s.keep_versions ?? 5 }));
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

test("版本历史 and 存储 with a number of versions to keep: said with the number, a box to change it, and each version can be pinned", async ({ page, request }) => {
  const { keep_versions: n } = (await (await request.post("api/settings_show", { data: {} })).json()) as { keep_versions: number | null };
  test.skip(n === null, "this backend keeps versions by their roles");
  await page.goto("#/data");
  await expect(region(page, "版本历史")).toContainText(`的第 2 版。自动保留最近 ${n} 个版本，另外保留固定的版本。切换到旧版本后`);
  await expect(region(page, "存储").getByLabel("数据版本保留个数")).toHaveValue(String(n));
  await expect(region(page, "存储")).toContainText("保留的存档和固定的版本不会被自动删除。");
  const rows = region(page, "版本历史").locator(".version-row");
  await expect(rows.getByRole("button", { name: "固定", exact: true })).toHaveCount(await rows.getByRole("button", { name: "导出" }).count());
});

test("存储: what is wrong in the settings is said, a line for each, until a save answers without it; typing the limit it reads as now is saved then, not otherwise", async ({ page }) => {
  const wrong = ["settings.json 里的“later”不是设置项，没有用到；保存设置时会原样留着", "回测存档上限（runs_limit_gb）不是大于 0 的数，现在按 2 GB 算，也不清理回测存档：请重新设置上限"];
  let hints: string[] | undefined = wrong;
  await changed(page, "settings_show", () => ({ runs_limit_gb: 2, ...(hints && { problem_hints: hints }) }));
  const updates: unknown[] = [];
  await page.route("**/api/settings_update", async (route) => {
    updates.push(route.request().postDataJSON());
    hints = undefined;
    await route.fulfill({ json: { runs_limit_gb: 2, keep_versions: null, version_in_use: null, pinned_versions: [], pinned_runs: [], problems: [] } });
  });
  await page.goto("#/data");
  const card = region(page, "存储");
  const said = card.getByRole("note", { name: "设置的问题" });
  await expect(said.locator("span")).toHaveText(wrong);
  const limit = card.getByLabel("回测存档上限");
  // Only looked at: nothing is saved.
  await limit.click();
  await limit.press("Tab");
  await page.evaluate(() => fetch("api/token")); // a save would have been sent before this
  expect(updates).toEqual([]);
  await expect(said.locator("span")).toHaveText(wrong);
  await limit.fill("2");
  await limit.press("Tab");
  await expect(said).toHaveCount(0);
  expect(updates).toEqual([{ runs_limit_gb: 2 }]);
  // Enter alone, on the number it reads as, says that it is meant; with nothing wrong, it is no change, nor is the
  // same number typed.
  hints = wrong;
  await page.reload();
  await expect(said.locator("span")).toHaveText(wrong);
  await limit.press("Enter");
  await expect(said).toHaveCount(0);
  expect(updates.splice(0, 1)).toEqual([{ runs_limit_gb: 2 }]);
  await limit.press("Enter");
  await limit.fill("2.0");
  await limit.press("Tab");
  await expect(limit).toHaveValue("2");
  await limit.fill("3");
  await limit.press("Tab");
  await expect.poll(() => updates).toEqual([{ runs_limit_gb: 2 }, { runs_limit_gb: 3 }]);
});

test("存储 in the app: how far the backtests are over their limit, and what will go; why none goes instead, once; the Python version's card is as it was", async ({ page }) => {
  await asApp(page);
  const [MB, GB] = [2 ** 20, 2 ** 30];
  let usage: object = {};
  await changed(page, "storage_usage", () => ({ runs_limit: 2 * GB, ...usage }));
  const card = region(page, "存储");
  const note = card.getByRole("note", { name: "回测存档的清理" });
  const says = async (now: object, text: string | null) => {
    usage = now;
    await page.goto("#/data");
    await page.reload();
    await expect(card.getByText("回测存档", { exact: true })).toBeVisible();
    await (text === null ? expect(note).toHaveCount(0) : expect(note).toHaveText(text));
  };
  const rest = "可以提高上限、取消几条保留，或者删掉坏了的记录。";
  await says({ runs: 2 * GB, free_runs: 0 }, null);
  await says({ runs: 2 * GB + 300 * MB, free_runs: 310 * MB }, "回测存档超过上限 300.0 MB，下次保存回测时会从最旧的删起，保留的不删。");
  await says({ runs: 2 * GB + 300 * MB, free_runs: 299 * MB }, `回测存档超过上限 300.0 MB，下次保存回测时会从最旧的删起。保留的和读不出来的不会自动删，删完其他的还会超过；${rest}`);
  await says({ runs: 2 * GB + 300 * MB, free_runs: 0 }, `回测存档超过上限 300.0 MB。剩下的都是保留的和读不出来的，不会自动删；${rest}`);
  const why = "〔后端〕设置读不出来，不清理回测存档";
  await says({ runs: 2 * GB + 300 * MB, free_runs: 0, runs_kept: why }, why);
  // Where it is among what is wrong in the settings already, it is not said again.
  await changed(page, "settings_show", () => ({ keep_versions: null, problem_hints: [why] }));
  await says({ runs: 2 * GB + 300 * MB, free_runs: 0, runs_kept: why }, null);
  await expect(card.getByText(why)).toHaveCount(1);
  await page.unroute("**/api/settings_show");
  await asPython(page);
  await says({ runs: 2 * GB + 300 * MB, free_runs: 310 * MB }, null);
});

test("存储 with no number of versions to keep (null, the App): no box for a number, nothing said of pinned ones; the archive limit stays", async ({ page }) => {
  await asApp(page);
  await changed(page, "storage_usage", () => ({ keep_versions: null }));
  await page.goto("#/data");
  const card = region(page, "存储");
  await expect(card.getByLabel("回测存档上限")).toBeVisible();
  await expect(card.getByLabel("数据版本保留个数")).toHaveCount(0);
  await expect(card).not.toContainText("数据版本保留个数");
  await expect(card).toContainText("自动删除最旧的未保留存档；保留的存档不会被自动删除。");
  await expect(page.getByRole("main")).not.toContainText(/null|最近\s*—?\s*个版本/);
});

test("存储: what the button offers to free is asked again after a cleanup, and after a new archive limit", async ({ page }) => {
  let free = 3 * 1024 ** 2;
  await page.route("**/api/storage_cleanup", async (route) => {
    const dry = (route.request().postDataJSON() as { dry_run: boolean }).dry_run;
    const res = await route.fetch({ postData: { dry_run: true } });
    const real = (await res.json()) as { before: object };
    await route.fulfill({ response: res, json: { ...real, before: { ...real.before, free }, files_removed: dry ? 0 : 4 } });
    if (!dry) free = 0;
  });
  await page.route("**/api/settings_update", async (route) => {
    free = 5 * 1024 ** 2;
    await route.fulfill({ json: { runs_limit_gb: 1, keep_versions: 5, version_in_use: null, pinned_versions: [], pinned_runs: [], problems: [] } });
  });
  await page.goto("#/data");
  const card = region(page, "存储");
  const clean = card.getByRole("button", { name: /^清理可清理的部分/ });
  await expect(clean).toHaveText("清理可清理的部分（约 3.0 MB）");
  await clean.click();
  await expect(card.getByRole("status")).toHaveText("已清理：删除 4 个文件、0 个回测存档");
  await expect(clean).toHaveText("清理可清理的部分（约 0 KB）");
  await expect(clean).toBeDisabled();
  await card.getByLabel("回测存档上限").fill("1");
  await card.getByLabel("回测存档上限").press("Enter");
  await expect(clean).toHaveText("清理可清理的部分（约 5.0 MB）");
  await expect(clean).toBeEnabled();
});

test.describe("读不出来的文件", () => {
  // As wq-service answers over HTTP: it has no fs_list, and folder_check in its place.
  test.use({ allowConsole: [/status of 422/] });

  test("a file of the data folder that does not read (the App's folder_check) is named above the page's cards in the backend's words, until it reads again", doesNotNeed("fs_list"), async ({ page }) => {
    const hints = ["〔后端〕交易日历读不出来：周线、月线的选股现在不能用。", "〔后端〕另一个文件读不出来。"];
    let unreadable: { file: string; hint: string }[] | undefined = hints.map((hint, i) => ({ file: `${i}.json`, hint }));
    const detail = [{ code: "not_ported", message: "", loc: [], path: null, position: null, hint: null }];
    await page.route("**/api/fs_list", (route) => route.fulfill({ status: 422, json: { name: "USAGE", exit: 2, message: "not ported", detail, complete: true } }));
    await page.route("**/api/folder_check", (route) => {
      const { path } = route.request().postDataJSON() as { path: string };
      return route.fulfill({ json: { path, kind: "app_data", why: null, free_bytes: 2 ** 34, data_bytes: 2 ** 30, has_dirs: true, unreadable } });
    });
    await page.goto("#/data");
    const files = page.getByRole("note", { name: "读不出来的文件" });
    await expect(files.locator("span")).toHaveText(hints);
    await expect(files.locator("a, button")).toHaveCount(0);
    // A notice under the status bar, seen without scrolling; the rest of the page is as ever.
    await expect(files).toBeInViewport();
    expect((await files.boundingBox())!.y).toBeLessThan((await region(page, "版本历史").boundingBox())!.y);
    await expect(region(page, "存储位置").getByRole("button", { name: "更改位置…" })).toBeEnabled();
    unreadable = undefined;
    await page.reload();
    await expect(region(page, "存储位置")).toContainText("所在磁盘还有 16.00 GB 可用");
    await expect(files).toHaveCount(0);
  });
});

test("the data folder is looked at once, though two parts of the page tell of it; with every file read, nothing is said", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", (r) => {
    if (/\/api\/(fs_list|folder_check)$/.test(r.url())) asked.push(`${r.url().split("/").pop()} ${r.postData()}`);
  });
  // setup_status names the folder in use too, and is there long before this one.
  const late = page.waitForResponse("**/api/data_status");
  await page.route("**/api/data_status", async (r) => {
    await new Promise((ok) => setTimeout(ok, 1000));
    await r.fallback();
  });
  await page.goto("#/data");
  await expect(region(page, "存储位置")).toContainText(/所在磁盘还有 [\d.]+ (KB|MB|GB|TB) 可用/);
  await expect(page.getByRole("note", { name: "读不出来的文件" })).toHaveCount(0);
  await late;
  await page.waitForTimeout(300);
  expect(asked.length).toBeGreaterThan(0);
  expect(asked).toEqual([...new Set(asked)]);
});

test.describe("存储 refused", () => {
  test.use({ allowConsole: [/status of (409|422)/] });

  const refuse = (status: number, code: string, hint: string) => (route: Route) =>
    route.fulfill({ status, json: { name: status === 409 ? "LOCKED" : "USAGE", exit: status === 409 ? 5 : 2, message: "refused on purpose in the test", detail: [{ code, message: "", hint, loc: [] }], complete: true } });
  /** Read whole: nothing of it cut off or running out of the card, in the App's smallest window and in a narrower one. */
  const whole = async (page: Page, said: Locator) => {
    for (const width of [1280, 1024, 420]) {
      await page.setViewportSize({ width, height: 800 });
      await expect(said).toBeVisible();
      expect(await said.evaluate((x) => [x, ...x.querySelectorAll("*")].every((y) => y.scrollWidth <= y.clientWidth + 1 || getComputedStyle(y).display === "inline")), `${width}`).toBe(true);
      const [box, card] = [(await said.boundingBox())!, (await region(page, "存储").boundingBox())!];
      expect(box.x + box.width, `${width}`).toBeLessThanOrEqual(card.x + card.width);
    }
  };

  test("a version whose record does not read: the usage and the cleanup each say the backend's whole reason, and not that the request was wrong", async ({ page }) => {
    const why = "数据版本 41 的记录（versions/41.json）读不出来，分不出哪些文件还有用，所以什么都没有删；当前数据照常能用。有备份的话，请把这个文件恢复回来";
    const card = region(page, "存储");
    const said = card.getByRole("alert");
    const clean = card.getByRole("button", { name: /^清理可清理的部分/ });
    await page.route("**/api/storage_cleanup", refuse(422, "data_root_incomplete", why));
    await page.goto("#/data");
    // The usage reads, its preview of the cleanup does not.
    await expect(said).toHaveText(`没有清理${why}`);
    await expect(clean).toBeDisabled();
    await whole(page, said);
    await page.route("**/api/storage_usage", refuse(422, "data_root_incomplete", why));
    await page.reload();
    await expect(said).toHaveText(`没有统计${why}`);
    await expect(clean).toHaveCount(0);
    await expect(card).not.toContainText("请求不合法");
    await whole(page, said);
  });

  test("a cleanup while the data is updated, or of a folder that is a link: the backend's whole reason, and nothing said to be removed", async ({ page }) => {
    const card = region(page, "存储");
    const said = card.getByRole("alert");
    const clean = card.getByRole("button", { name: /^清理可清理的部分/ });
    const busy = "正在更新数据，等它结束后再清理；没有删除任何文件";
    const linked = `/media/用户/${"一个名字很长而且中间没有空格的数据文件夹".repeat(3)}/${"a".repeat(90)} 是指向别处的链接，这样的数据文件夹只能读，不能清理`;
    let answer = refuse(409, "store_busy", busy);
    await page.route("**/api/storage_cleanup", async (route) => {
      if (!(route.request().postDataJSON() as { dry_run: boolean }).dry_run) return answer(route);
      const res = await route.fetch();
      const real = (await res.json()) as { before: object };
      await route.fulfill({ response: res, json: { ...real, before: { ...real.before, free: 3 * 1024 ** 2 } } });
    });
    await page.goto("#/data");
    await clean.click();
    await expect(said).toHaveText(`没有清理${busy}`);
    await expect(card.getByRole("status")).toHaveCount(0);
    await whole(page, said);
    answer = refuse(422, "outside_data_root", linked);
    await clean.click();
    await expect(said).toHaveText(`没有清理${linked}`);
    await expect(card.getByRole("status")).toHaveCount(0);
    await whole(page, said);
  });

  test("settings that do not read or are not saved are said to be so, each beside what else was refused, and no version can then be pinned", async ({ page }) => {
    const closed = "没有权限打开 /home/用户/数据/settings.json，请检查这个文件的权限";
    const saving = "另一个程序正在保存设置，请再试一次；设置没有改动";
    const card = region(page, "存储");
    const versions = region(page, "版本历史");
    const limit = card.getByLabel("回测存档上限");
    await page.route("**/api/settings_show", refuse(422, "no_access", closed));
    // Said to be pinned, all the same.
    await changed(page, "data_status", (b) => ({ version_list: (b.version_list as object[]).map((v) => ({ ...v, pinned: true })) }));
    await page.goto("#/data");
    await expect(versions.getByRole("alert")).toHaveText(`设置读不出来${closed}`);
    // Nor which of the two versions answers: the data problems are asked for, as nothing else would say that some wait.
    await expect(region(page, "数据问题").locator(".empty")).toBeVisible();
    // How versions are kept is not known then: nothing is said of it, and there is no button for it.
    await expect(versions.getByRole("button", { name: "导出" }).first()).toBeVisible();
    await expect(versions).not.toContainText("固定");
    await expect(card).toContainText("保留的存档不会被自动删除。");
    await expect(card).not.toContainText("固定");
    await expect(limit).toHaveCount(0);
    await page.unroute("**/api/settings_show");
    await page.route("**/api/settings_update", refuse(409, "store_busy", saving));
    await page.route("**/api/storage_cleanup", async (route) => {
      if (!(route.request().postDataJSON() as { dry_run: boolean }).dry_run) return refuse(409, "store_busy", "〔后端〕正在更新数据")(route);
      const res = await route.fetch();
      const real = (await res.json()) as { before: object };
      await route.fulfill({ response: res, json: { ...real, before: { ...real.before, free: 3 * 1024 ** 2 } } });
    });
    await page.reload();
    const was = await limit.inputValue();
    await limit.fill("7.5");
    await limit.press("Enter");
    // Not the data is busy: another program saves the settings.
    await expect(card.getByRole("alert")).toHaveText(`没有保存设置${saving}`);
    await expect(limit).toHaveValue(was);
    await card.getByRole("button", { name: /^清理可清理的部分/ }).click();
    await expect(card.getByRole("alert")).toHaveText([`没有保存设置${saving}`, "没有清理〔后端〕正在更新数据"]);
  });

  test("data that does not open: every part of the page says so, none that the request was wrong", async ({ page }) => {
    const why = "这里有数据，但是 manifest.json 不见了，打不开：请先从备份恢复 manifest.json";
    for (const op of ["data_status", "data_calendar", "data_issues", "data_versions", "storage_usage", "storage_cleanup"]) await page.route(`**/api/${op}`, refuse(422, "data_root_incomplete", why));
    await page.goto("#/data");
    const main = page.getByRole("main");
    for (const [name, head] of [["数据状态", "数据打不开"], ["版本历史", "数据打不开"], ["存储", "没有统计"], ["导入时的改动", "数据打不开"], ["数据范围", "数据打不开"], ["存储位置", "数据打不开"]] as const)
      await expect(region(page, name).getByRole("alert").first(), name).toHaveText(`${head}${why}`);
    await expect(main).not.toContainText("请求不合法");
  });

  test("存储位置 without the usage: the disk's free space alone, no dot before it", async ({ page }) => {
    const facts = region(page, "存储位置").locator(".card-head .small.muted");
    await page.goto("#/data");
    await expect(facts).toHaveText(rust ? /^共 .+，下载的原始数据也算在内 · 所在磁盘还有 .+ 可用$/ : /^数据、版本和回测存档共 .+ · 缓存 .+ · 所在磁盘还有 .+ 可用$/);
    await page.route("**/api/storage_usage", refuse(422, "data_root_incomplete", "〔后端〕读不出来"));
    await page.reload();
    await expect(facts).toHaveText(/^所在磁盘还有 .+ 可用$/);
  });
});

test("存储位置: the trading calendar's span and how many days; a failed status read is said, and 更改位置… is greyed but in the App, which may leave such data; 重新运行首次启动向导 opens the setup", async ({ page, request }) => {
  const cal = (await (await request.post("api/data_calendar", { data: {} })).json()) as { first: string; last: string; dates: string[] };
  await page.goto("#/data");
  const card = region(page, "存储位置");
  await expect(card).toContainText(`交易日历 ${cal.first} 至 ${cal.last}，共 ${cal.dates.length.toLocaleString("en-US")} 个交易日`);
  await expect(card).toContainText(rust ? /共 [\d.]+ (KB|MB|GB)，下载的原始数据也算在内/ : /数据、版本和回测存档共 [\d.]+ (KB|MB|GB) · 缓存/);
  await expect(card.getByRole("button", { name: "更改位置…" })).toBeEnabled();
  await card.getByRole("link", { name: "重新运行首次启动向导 ›" }).click();
  await expect(page).toHaveURL(/#\/setup$/);
  await page.route("**/api/data_status", fail(500));
  await page.goto("#/data");
  await page.reload();
  await expect(card.getByRole("alert")).toBeVisible();
  await expect(card.getByRole("button", { name: "更改位置…" })).toBeEnabled({ enabled: rust });
});

test("更新到今天: shown only when the backend says an update is due; one that cannot start is said beside it, and nothing starts", async ({ page }) => {
  const bar = page.getByRole("region", { name: "数据状态" });
  await changed(page, "data_status", () => ({ update_due: false }));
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
