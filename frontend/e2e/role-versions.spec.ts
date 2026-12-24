// 版本历史 in the desktop app, which keeps the versions by their roles. The backend's answers are made up here, as is
// that the app has no number of versions to keep (settings_show), so the tests hold against both versions; every
// sentence for every case is versionWords.test.ts's.
import type { Page } from "@playwright/test";
import type { KeptVersion, KeptVersions, RolledBackFrom, VersionChanged } from "../src/api/types.gen";
import type { Role } from "../src/api/versionRoles";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { type Job, refusal, replay } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const version = (id: number, day: string, roles: Role[], more: Partial<KeptVersion> = {}): KeptVersion => ({
  id, name: `${day.replaceAll("-", "")}.1`, roles, readable: true, hint: null, reliable_by: roles.includes("reliable") ? "auto" : null, first_date: "2006-01-04", last_trade_date: day,
  scope_label: "沪深300 + 中证500", stock_count: 1412, reason_code: null, reason_params: null, reason: "每日更新〔后端〕", created_at: `${day}T10:40:00Z`,
  full_at: roles.includes("candidate") ? "2026-12-25T11:10:00Z" : null, ruled_out: null, ...more,
});
const NOW = version(9, "2026-12-23", ["current"]);
const BEFORE = version(8, "2026-12-22", ["previous"]);
const WATCHED = version(6, "2026-12-18", ["candidate"], { stock_count: 1411 });
const GOOD = version(2, "2026-12-11", ["reliable"], { first_date: "2023-01-03", scope_label: "沪深300", stock_count: 358 });
const listOf = (versions: KeptVersion[], more: Partial<KeptVersions> = {}): KeptVersions => ({ state: "a", versions, rolled_back_from: null, no_candidate: null, ...more });
const NOTHING: VersionChanged = { removed: [], removed_by_next_version: [], next_update_from: "2026-12-24", reliable_after: null, candidate_after: null, built_on_it: [] };

interface Request {
  action: string;
  version: number;
  state: string;
  dry_run: boolean;
}
/** The backend as a test has it: the versions, what a change would do, what it does to these, and what is refused. */
interface Given {
  list: KeptVersions;
  would?: Partial<VersionChanged>;
  change?: (r: Request) => void;
  refuse?: (r: Request) => { status: number; json: object } | undefined;
  status?: { version: KeptVersion; from: RolledBackFrom | null } | "broken";
  /** There are days to update. */
  due?: boolean;
  /** The data status is answered this many ms later: after everything else, so nothing else draws the page again. */
  statusLast?: number;
}
const BROKEN = "这里的数据版本记录读不出来。〔后端〕";

async function app(page: Page, given: Given, jobs: Job[] = []) {
  const asked: Request[] = [];
  await page.route("**/api/settings_show", async (r) => {
    const res = await r.fetch();
    await r.fulfill({ response: res, json: { ...(await res.json()), keep_versions: null } });
  });
  await page.route("**/api/data_versions", (r) => r.fulfill({ json: given.list }));
  await page.route("**/api/data_version_change", (r) => {
    const request = r.request().postDataJSON() as Request;
    asked.push(request);
    const no = given.refuse?.(request);
    if (no) return r.fulfill(no);
    if (!request.dry_run) given.change?.(request);
    return r.fulfill({ json: { ...NOTHING, ...given.would } });
  });
  await page.route("**/api/data_status", async (r) => {
    if (given.statusLast) await new Promise((ok) => setTimeout(ok, given.statusLast));
    if (given.status === "broken") return r.fulfill({ status: 422, json: refusal(2, "USAGE", "data_root_incomplete", BROKEN) });
    const status = await (await r.fetch()).json();
    const { version: v, from } = given.status ?? { version: NOW, from: null };
    return r.fulfill({ json: { ...status, data_version: v.id, data_version_name: v.name, last_trade_date: v.last_trade_date, next_trading_day: "2026-12-21", update_due: given.due ?? !!from, rolled_back_from: from } });
  });
  const home = await homeOf(page);
  await replay(page, jobs, ({ kind }) => ({ id: 80 + jobs.length, kind, home, fraction: 0.1 }));
  return asked;
}
const card = (page: Page) => page.getByRole("region", { name: "版本历史" });
const row = (page: Page, v: KeptVersion) => card(page).getByRole("region", { name: v.name!, exact: true });
const button = (page: Page, v: KeptVersion, name: string) => row(page, v).getByRole("button", { name, exact: true });
const question = (page: Page) => card(page).getByRole("alertdialog");
const said = (page: Page) => card(page).getByRole("status", { name: "已经换好" });
const notice = (page: Page) => page.getByRole("region", { name: "正在使用退回后的数据" });
const homeOf = async (page: Page) => (await (await page.request.post("api/setup_status", { data: {} })).json()).home as string;

test("the versions kept: the one in use on top, then the newest, each with what it is, what it holds and what can be done with it", async ({ page }) => {
  await app(page, { list: listOf([GOOD, WATCHED, BEFORE, NOW]) });
  await page.goto("#/data");
  const rows = card(page).locator(".version-row");
  await expect(rows).toHaveCount(4);
  await expect(rows.locator(".big")).toHaveText([NOW, BEFORE, WATCHED, GOOD].map((v) => v.name!));
  await expect(rows.locator(".tag")).toHaveText(["正在使用", "上一版", "观察中", "可靠版"]);
  await expect(row(page, GOOD)).toContainText("2023-01-03 至 2026-12-11 · 沪深300 · 358 只");
  await expect(row(page, NOW)).toContainText("2006-01-04 至 2026-12-23 · 沪深300 + 中证500 · 1,412 只");
  await expect(row(page, NOW)).toContainText(/每日更新〔后端〕 · 存于 2026-12-\d\d \d\d:\d\d/);
  await expect(row(page, NOW).getByRole("button")).toHaveText(["标为可靠"]);
  await expect(row(page, BEFORE).getByRole("button")).toHaveText(["退回到这一版", "标为可靠", "标为有问题"]);
  await expect(row(page, WATCHED).getByRole("button")).toHaveText(["退回到这一版", "标为可靠", "标为有问题"]);
  await expect(row(page, GOOD).getByRole("button")).toHaveText(["退回到这一版", "一直留着它", "标为有问题"]);
  await expect(card(page)).toContainText("WeQuant 最多留 4 版");
  // Not decided yet, and what the Python version has instead.
  await expect(card(page)).not.toContainText(/导出|导入|固定|候选|还没有可靠版|还没有别的版本/);
  await expect(notice(page)).toHaveCount(0);
});

test("going back is asked first, with what it changes; done, every page reads the older data and says so, and going on to the newer version undoes it without a question", doesNotNeed("screen"), async ({ page }) => {
  const given: Given = {
    list: listOf([GOOD, WATCHED, BEFORE, NOW]),
    would: { removed: [BEFORE], removed_by_next_version: [NOW], next_update_from: "2026-12-21" },
    change: ({ version: id }) => {
      const back = id === WATCHED.id;
      const [used, left] = back ? [WATCHED, NOW] : [NOW, WATCHED];
      const roles = (v: KeptVersion): Role[] => [v === used ? "current" : "previous", ...(v === WATCHED ? (["candidate"] as const) : [])];
      given.list = listOf([GOOD, { ...WATCHED, roles: roles(WATCHED) }, { ...NOW, roles: roles(NOW) }], { state: back ? "b" : "c", rolled_back_from: back ? left.id : null });
      given.status = { version: used, from: back ? { id: left.id, name: left.name, readable: true, kept: false, state: "b" } : null };
    },
  };
  const asked = await app(page, given);
  await page.goto("#/data");
  await button(page, WATCHED, "退回到这一版").click();
  await expect(question(page)).toHaveAccessibleName("退回到 20261218.1？");
  await expect(question(page).getByRole("listitem")).toHaveText([
    "选股、个股和今日页马上改用它。",
    "数据到哪天：2026-12-23 → 2026-12-18",
    "股票：沪深300 + 中证500，1,412 只 → 沪深300 + 中证500，1,411 只",
    "会马上删掉 20261222.1，不能恢复。",
    "想反悔，随时可以回到 20261223.1。下次更新、补历史或扩大范围以后，它会删掉，就回不去了。",
    "下次更新从 2026-12-21 接着补，这几天重新下载。",
  ]);
  const stay = question(page).getByRole("button", { name: "取消", exact: true });
  await expect(stay).toBeFocused();
  await stay.click();
  await expect(question(page)).toHaveCount(0);
  await expect(button(page, WATCHED, "退回到这一版")).toBeFocused();
  const use = { action: "use", version: WATCHED.id, state: "a" };
  expect(asked).toEqual([{ ...use, dry_run: true }]);

  await button(page, WATCHED, "退回到这一版").click();
  await question(page).getByRole("button", { name: "退回到 20261218.1" }).click();
  await expect(said(page)).toHaveText("已退回到 20261218.1，所有页面已经换成它的数据。");
  expect(asked.slice(1)).toEqual([{ ...use, dry_run: true }, { ...use, dry_run: false }]);
  await expect(question(page)).toHaveCount(0);
  await expect(card(page).locator(".version-row .tag")).toHaveText(["正在使用", "观察中", "退回前的那一版", "可靠版"]);
  await expect(button(page, NOW, "回到这一版")).toBeEnabled();
  for (const at of ["#/data", "#/", "#/strategy?view=list"]) {
    await page.goto(at);
    await expect(notice(page).locator("strong")).toHaveText("正在使用退回后的数据 20261218.1，到 2026-12-18");
    await expect(notice(page)).toContainText("选股、个股和今日页都按它计算。下次更新从 2026-12-21 接着补。更新、补历史或扩大范围以后，就回不到 20261223.1 了。");
  }
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText("版本 20261218.1");
  await notice(page).getByRole("button", { name: "回到 20261223.1" }).click();
  await expect(notice(page)).toHaveCount(0);
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText("版本 20261223.1");
  expect(asked.slice(3)).toEqual([{ action: "use", version: NOW.id, state: "b", dry_run: false }]);
});

test("what an update cut short did is not said of the data gone back to; that the next one failed is", doesNotNeed("screen"), async ({ page }) => {
  const LEFT = "已经更新到 2026-12-23，后面还有 3 个交易日没有更新（任务中途停下了），再更新一次会从那里接着";
  const given: Given = {
    list: listOf([GOOD, WATCHED, NOW]),
    due: true,
    change: () => {
      const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
      given.list = listOf([GOOD, used, { ...NOW, roles: ["previous"] }], { state: "b", rolled_back_from: NOW.id });
      given.status = { version: used, from: { id: NOW.id, name: NOW.name, readable: true, kept: false, state: "b" } };
    },
  };
  const jobs: Job[] = [];
  await app(page, given, jobs);
  await page.route("**/api/jobs_result", (r) =>
    r.fulfill({ json: { ok: true, status: "updated", text: LEFT, data_version: 9, data_version_name: NOW.name, previous_version: 8, days: ["2026-12-23"], waiting: null, proposed: 0, unresolved: 0, issues: {}, indexes: {}, problems: [], requests: 9, joined: 0 } }),
  );
  await page.goto("#/data");
  const bar = page.getByRole("region", { name: "数据状态" });
  const update = bar.getByRole("button", { name: "更新到今天" });
  await update.click();
  await expect(bar.getByRole("status", { name: "正在更新" })).toBeVisible();
  Object.assign(jobs[0]!, { state: "succeeded", stage: "done", fraction: 1, ended_at: "2026-12-24T10:00:00Z" });
  await expect(bar.getByText(LEFT, { exact: true })).toBeVisible();
  await button(page, WATCHED, "退回到这一版").click();
  given.statusLast = 1000;
  await question(page).getByRole("button", { name: "退回到 20261218.1" }).click();
  await expect(notice(page)).toBeVisible();
  given.statusLast = 0;
  for (const at of ["", "#/"]) {
    if (at) await page.goto(at);
    await expect(update).toBeEnabled();
    await page.waitForTimeout(300);
    await expect(bar).not.toContainText("个交易日没有更新");
  }
  await update.click();
  await expect(bar.getByRole("status", { name: "正在更新" })).toBeVisible();
  Object.assign(jobs[0]!, { state: "failed", stage: "failed", ended_at: "2026-12-24T10:10:00Z", params: { reason: "连不上 BaoStock" }, error: { exit: 4, name: "UNREACHABLE", message: "x", detail: [], complete: true } });
  await expect(bar.getByRole("status", { name: "上次更新" })).toContainText("更新失败");
  await page.waitForTimeout(300);
  await expect(bar.getByRole("status", { name: "上次更新" })).toContainText("更新失败");
});

test("the newer version is gone back to from its row too, without a question", async ({ page }) => {
  const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
  const left = { ...NOW, roles: ["previous"] as Role[] };
  const given: Given = {
    list: listOf([GOOD, used, left], { state: "b", rolled_back_from: NOW.id }),
    status: { version: used, from: { id: NOW.id, name: NOW.name, readable: true, kept: false, state: "b" } },
    change: () => {
      given.list = listOf([GOOD, { ...WATCHED, roles: ["previous", "candidate"] }, NOW], { state: "c" });
      given.status = undefined;
    },
  };
  const asked = await app(page, given);
  await page.goto("#/data");
  await button(page, left, "回到这一版").click();
  await expect(said(page)).toHaveText("已回到 20261223.1，所有页面已经换成它的数据。");
  expect(asked).toEqual([{ action: "use", version: NOW.id, state: "b", dry_run: false }]);
  await expect(notice(page)).toHaveCount(0);
});

for (const [action, on, name, go, line, done] of [
  ["mark_reliable", NOW, "标为可靠", "标为可靠", "现在的可靠版 20261211.1 会马上删掉，不能恢复。", "已把 20261223.1 标为可靠，会一直留着。"],
  ["mark_bad", GOOD, "标为有问题", "标为有问题", "它不再是可靠版，会马上删掉，不能恢复。", "已把 20261211.1 标为有问题。"],
] as const)
  test(`${name} is asked first, and says that the reliable version is deleted`, async ({ page }) => {
    const given: Given = {
      list: listOf([GOOD, WATCHED, BEFORE, NOW]),
      would: { removed: [GOOD] },
      change: () => {
        given.list = listOf([WATCHED, BEFORE, NOW], { state: "b" });
      },
    };
    const asked = await app(page, given);
    await page.goto("#/data");
    await button(page, on, name).click();
    await expect(question(page).getByRole("listitem").filter({ hasText: line })).toHaveCount(1);
    await question(page).getByRole("button", { name: go }).click();
    await expect(said(page)).toHaveText(done);
    expect(asked).toEqual([true, false].map((dry_run) => ({ action, version: on.id, state: "a", dry_run })));
    await expect(card(page).locator(".version-row")).toHaveCount(3);
    await expect(card(page).getByRole("note", { name: "可靠版" })).toHaveText(/^还没有可靠版：20261218\.1 到 2026-12-2\d 满 7 天。$/);
  });

test("the user's own mark can be cleared: its two buttons are not both 取消, and Escape leaves it", async ({ page }) => {
  const mine: KeptVersion = { ...GOOD, reliable_by: "user" };
  const given: Given = {
    list: listOf([mine, WATCHED, BEFORE, NOW]),
    would: { removed: [mine], reliable_after: WATCHED },
    change: () => {
      given.list = listOf([{ ...WATCHED, roles: ["reliable"], reliable_by: "auto" }, BEFORE, { ...NOW, roles: ["current", "candidate"] }], { state: "b" });
    },
  };
  const asked = await app(page, given);
  await page.goto("#/data");
  await expect(row(page, mine).locator(".tag")).toHaveText(["可靠版 · 你标的"]);
  await button(page, mine, "取消可靠标记").click();
  await expect(question(page).getByRole("button")).toHaveText(["不改了", "取消标记"]);
  await page.keyboard.press("Escape");
  await expect(question(page)).toHaveCount(0);
  await button(page, mine, "取消可靠标记").click();
  await question(page).getByRole("button", { name: "取消标记" }).click();
  await expect(said(page)).toHaveText("已取消标记，20261218.1 现在是可靠版。");
  expect(asked.at(-1)).toEqual({ action: "clear_reliable", version: mine.id, state: "a", dry_run: false });
  await expect(card(page).locator(".version-row .tag")).toHaveText(["正在使用", "观察中", "上一版", "可靠版"]);
});

test("one version alone says that there is none to go back to; why there is no reliable one is said once", async ({ page }) => {
  await app(page, { list: listOf([NOW], { no_candidate: "first_build_errors" }) });
  await page.goto("#/data");
  await expect(row(page, NOW).getByRole("button")).toHaveText(["标为可靠"]);
  await expect(card(page)).toContainText("还没有别的版本可以退回。下次更新以后，会留下现在这一版。");
  await expect(card(page).getByRole("note", { name: "可靠版" })).toHaveText("还没有可靠版，也没有在观察的：第一次建库的数据里有错误。下一次没有新错误的更新会开始观察。看数据问题 ›");
});

test("the only version kept is damaged: the card says what is left to do, and not that an update would leave it", async ({ page }) => {
  await app(page, { list: listOf([{ ...NOW, readable: false, hint: "数据版本 9 缺了一个数据文件。〔后端〕" }]) });
  await page.goto("#/data");
  await expect(card(page).locator("> .note").first()).toHaveText("没有别的版本可以退回：有备份的话，请从备份恢复。");
  await expect(card(page)).not.toContainText("下次更新以后");
});

test("where errors are the reason, the way to them: it opens 导入时的改动 and brings it into view, also when followed again", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 400 }); // too low for both cards
  const left = { ...BEFORE, ruled_out: "error_issue" as const };
  const given: Given = { list: listOf([NOW, left], { no_candidate: "first_build_errors" }) };
  await app(page, given);
  await page.goto("#/data");
  const changes = page.getByRole("region", { name: "导入时的改动" });
  const fold = changes.getByRole("button", { name: /导入时的改动/ });
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  const why = card(page).getByRole("note", { name: "可靠版" }).getByRole("link", { name: "看数据问题 ›" });
  const found = row(page, left).getByRole("link", { name: "看数据问题 ›" });
  await expect(row(page, NOW).getByRole("link")).toHaveCount(0);
  for (const link of [why, found, found]) {
    await link.click();
    await expect(page).toHaveURL(/#\/data\?changes=1$/);
    await expect(fold).toHaveAttribute("aria-expanded", "true");
    // Its head on top: only where the click left the page, it would be further down, if in sight at all.
    await expect.poll(async () => Math.round((await changes.boundingBox())!.y)).toBeLessThan(40);
    await fold.click();
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await page.evaluate(() => window.scrollTo(0, 0));
    await expect(fold).not.toBeInViewport();
  }
});

test("having gone back, the errors found in the version left are not those the page lists: no way to them", async ({ page }) => {
  const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
  const left = { ...NOW, roles: ["previous"] as Role[], ruled_out: "error_issue" as const };
  await app(page, { list: listOf([used, left], { rolled_back_from: left.id }), status: { version: used, from: { id: left.id, name: left.name, readable: true, kept: false, state: "a" } } });
  await page.goto("#/data");
  await expect(row(page, left).locator(".tag")).toHaveText(["退回前的那一版", "发现错误"]);
  await expect(card(page).getByRole("link", { name: "看数据问题 ›" })).toHaveCount(0);
});

test("while a job changes the data no version can be changed, here or above the bar, and it is said why; a backtest and another folder's job are no reason", async ({ page }) => {
  const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
  const left = { ...NOW, roles: ["previous"] as Role[] };
  const home = await homeOf(page);
  const jobs: Job[] = [
    { id: 71, kind: "data_backfill", home },
    { id: 70, kind: "backtest", home },
    { id: 69, kind: "data_update", home: "D:\\旧数据" },
  ];
  await app(
    page,
    {
      list: listOf([GOOD, used, left], { rolled_back_from: NOW.id }),
      status: { version: used, from: { id: NOW.id, name: NOW.name, readable: true, kept: false, state: "a" } },
    },
    jobs,
  );
  await page.goto("#/data");
  const held = card(page).getByRole("status", { name: "现在不能换版本" });
  await expect(held).toHaveText("正在补更早的历史。要换版本，请先暂停它。去暂停 ›");
  for (const b of await card(page).locator(".version-row").getByRole("button").all()) await expect(b).toBeDisabled();
  const back = notice(page).getByRole("button", { name: "回到 20261223.1" });
  await expect(back).toBeDisabled();
  await expect(notice(page)).toContainText("正在补更早的历史。要换版本，请先暂停它。");
  await held.getByRole("link").click();
  await expect(page.getByRole("region", { name: "数据范围" })).toBeInViewport();
  jobs[0]!.state = "cancelled";
  await expect(held).toHaveCount(0);
  await expect(button(page, GOOD, "退回到这一版")).toBeEnabled();
  await expect(back).toBeEnabled();
});

test.describe("refused, or not to be read", () => {
  test.use({ allowConsole: [/status of 4(04|09|22)/] });

  test("the version in use does not read: every page says so and leads to the versions kept, where only going back is left", doesNotNeed("screen"), async ({ page }) => {
    // A file of its data is missing: its record still says what it holds. Of the older one the record itself does not read.
    const broken: KeptVersion = { ...NOW, readable: false, hint: "数据版本 9 缺了一个数据文件。〔后端〕" };
    const lost: KeptVersion = { ...WATCHED, readable: false, hint: "数据版本 6 的记录读不出来。〔后端〕", name: null, first_date: null, last_trade_date: null, scope_label: null, stock_count: null, reason: null, created_at: null };
    const given: Given = {
      list: listOf([GOOD, lost, BEFORE, broken]),
      status: "broken",
      would: { removed_by_next_version: [broken], next_update_from: "2026-12-23" },
      change: () => {
        given.list = listOf([GOOD, lost, { ...BEFORE, roles: ["current"] }, { ...broken, roles: ["previous"] }], { state: "b", rolled_back_from: NOW.id });
        given.status = { version: BEFORE, from: { id: NOW.id, name: NOW.name, readable: false, kept: false, state: "b" } };
      },
    };
    await app(page, given);
    await page.goto("#/");
    const bar = page.getByRole("region", { name: "数据状态" });
    await expect(bar.getByRole("alert")).toContainText(BROKEN);
    await bar.getByRole("link", { name: "退回到留着的一版 ›" }).click();
    await expect.poll(async () => (await card(page).boundingBox())!.y).toBeLessThan(50); // brought to the top of the window
    await expect(row(page, NOW).locator(".tag")).toHaveText(["正在使用", "读不出来"]);
    await expect(row(page, NOW).locator("span.small")).toHaveText([
      "2006-01-04 至 2026-12-23 · 沪深300 + 中证500 · 1,412 只",
      /^每日更新〔后端〕 · 存于 2026-12-23 \d\d:40$/,
      "数据版本 9 缺了一个数据文件。〔后端〕",
      /^也可能只是暂时读不到/,
    ]);
    await expect(card(page).getByRole("region", { name: "版本 6" }).locator("span.small")).toHaveText(["数据版本 6 的记录读不出来。〔后端〕", "如果是文件坏了，下次更新时会另选一版来观察。"]);
    await expect(card(page).locator(".version-row").getByRole("button")).toHaveText(["退回到这一版", "退回到这一版"]);
    await button(page, BEFORE, "退回到这一版").click();
    await expect(question(page).getByRole("listitem")).toHaveText([
      "选股、个股和今日页马上改用它。",
      "数据到哪天：2026-12-23 → 2026-12-22",
      "现在不会删掉任何版本。",
      "20261223.1 读不出来，退回以后回不去。下次更新、补历史或扩大范围以后，它会删掉。",
      "下次更新从 2026-12-23 接着补，这几天重新下载。",
    ]);
    await question(page).getByRole("button", { name: "退回到 20261222.1" }).click();
    await expect(said(page)).toHaveText("已退回到 20261222.1，所有页面已经换成它的数据。");
    await expect(bar).toContainText("版本 20261222.1");
    await expect(bar.getByRole("link", { name: "退回到留着的一版 ›" })).toHaveCount(0);
    await expect(notice(page)).toContainText("原来的 20261223.1 读不出来，回不去。");
    await expect(notice(page).getByRole("button")).toHaveCount(0);
  });

  test("a file of the version in use is damaged, which the data status does not need: every page says which and leads to the versions kept, until another one is used", doesNotNeed("screen"), async ({ page }) => {
    const HINT = "这一版的数据文件 grid/close/2026.d2b7bbc4.bin 不见了，要用到它的地方会出错。〔后端〕";
    const broken: KeptVersion = { ...NOW, readable: false, hint: HINT };
    const given: Given = {
      list: listOf([BEFORE, broken]),
      change: () => {
        given.list = listOf([{ ...BEFORE, roles: ["current"] }, { ...broken, roles: ["previous"] }], { state: "b", rolled_back_from: NOW.id });
        given.status = { version: BEFORE, from: { id: NOW.id, name: NOW.name, readable: false, kept: false, state: "b" } };
      },
    };
    await app(page, given);
    const damaged = page.getByRole("region", { name: "正在使用的数据有问题" });
    for (const at of ["#/strategy?view=list", "#/"]) {
      await page.goto(at);
      await expect(damaged.locator("strong")).toHaveText("正在使用的 20261223.1 有问题");
      await expect(damaged).toContainText(HINT);
    }
    await damaged.getByRole("link", { name: "退回到留着的一版 ›" }).click();
    await expect(row(page, NOW).locator(".tag")).toHaveText(["正在使用", "读不出来"]);
    await button(page, BEFORE, "退回到这一版").click();
    // The older version is said to be in use before the list is there again: the damaged one is not in use any more.
    let listed!: () => void;
    const late = new Promise<void>((r) => (listed = r));
    await page.route("**/api/data_versions", async (r) => {
      await late;
      await r.fallback();
    });
    await question(page).getByRole("button", { name: "退回到 20261222.1" }).click();
    await expect(notice(page)).toBeVisible();
    await expect(damaged).toHaveCount(0);
    listed();
    await expect(row(page, BEFORE).locator(".tag")).toHaveText("正在使用");
    await expect(damaged).toHaveCount(0);
  });

  test("whether a file is damaged is asked once for all pages, and again on coming back to the window: put back, it is said no more", doesNotNeed("screen"), async ({ page }) => {
    const given: Given = { list: listOf([BEFORE, { ...NOW, readable: false, hint: "缺了一个数据文件。〔后端〕" }]) };
    const asked = { versions: 0, issues: 0 };
    let answer!: () => void;
    const first = new Promise<void>((r) => (answer = r));
    await page.clock.install();
    await app(page, given);
    await page.route("**/api/data_versions", async (r) => {
      asked.versions += 1;
      await first;
      await r.fallback();
    });
    page.on("request", (r) => void (asked.issues += Number(r.url().endsWith("/api/data_issues"))));
    const damaged = page.getByRole("region", { name: "正在使用的数据有问题" });
    await page.goto("#/data");
    await expect(page.getByRole("region", { name: "数据状态" })).toContainText("本地最新交易日");
    await expect.poll(() => asked.versions).toBe(1);
    await page.waitForTimeout(300);
    await expect(damaged).toHaveCount(0); // nothing is said before it is known
    answer();
    for (const at of ["#/data", "#/", "#/strategy?view=list", "#/data"]) {
      await page.goto(at);
      await expect(damaged).toBeVisible();
    }
    await page.waitForTimeout(300);
    expect(asked).toEqual({ versions: 1, issues: 1 });
    const back = async () => {
      await page.clock.fastForward("02:00");
      await page.evaluate(() => void window.dispatchEvent(new Event("focus")));
    };
    // Nothing has changed: the other parts of the page are not read again.
    await back();
    await expect.poll(() => asked.versions).toBe(2);
    await page.waitForTimeout(300);
    expect(asked).toEqual({ versions: 2, issues: 1 });
    await expect(damaged).toBeVisible();
    given.list = listOf([BEFORE, NOW]);
    await back();
    await expect(damaged).toHaveCount(0);
    await expect.poll(() => asked.issues).toBe(2);
  });

  test("the version in use does not read and there is no other: no page leads to one", async ({ page }) => {
    await app(page, { list: listOf([{ ...NOW, readable: false }]), status: "broken" });
    const asked = page.waitForResponse("**/api/data_versions");
    await page.goto("#/");
    await asked;
    await expect(page.getByRole("region", { name: "数据状态" }).getByRole("alert")).toContainText(BROKEN);
    await expect(page.getByRole("link", { name: "退回到留着的一版 ›" })).toHaveCount(0);
  });

  test("another WeQuant has the data: said under the version, and nothing is asked", async ({ page }) => {
    const busy = "另一个 WeQuant 正在写这个数据文件夹，请等它做完再试。〔后端〕";
    await app(page, { list: listOf([BEFORE, NOW]), refuse: () => ({ status: 409, json: refusal(5, "LOCKED", "store_busy", busy) }) });
    await page.goto("#/data");
    await button(page, BEFORE, "退回到这一版").click();
    await expect(row(page, BEFORE).getByRole("alert")).toContainText(busy);
    await expect(question(page)).toHaveCount(0);
  });

  for (const [name, code, why] of [
    ["the version cannot be changed so", "change_not_possible", "这一版已经是可靠版了。〔后端〕"],
    ["the version turns out not to read", "data_root_incomplete", "数据版本 8 缺了一个数据文件，不能标为可靠。〔后端〕"],
  ] as const)
    test(`${name}: said under it in the backend's words, as something that was not done, and nothing is asked`, async ({ page }) => {
      await app(page, { list: listOf([BEFORE, NOW]), refuse: () => ({ status: 422, json: refusal(2, "USAGE", code, why) }) });
      await page.goto("#/data");
      await button(page, BEFORE, "标为可靠").click();
      await expect(row(page, BEFORE).getByRole("alert")).toHaveText(`没有改动${why}`);
      await expect(question(page)).toHaveCount(0);
      await expect(button(page, BEFORE, "标为可靠")).toBeEnabled();
    });

  test("the versions are others by now: nothing is done, the list is read again and it is said to look once more", async ({ page }) => {
    const given: Given = {
      list: listOf([GOOD, WATCHED, BEFORE, NOW]),
      refuse: ({ state, dry_run }) => {
        if (dry_run || state === "b") return undefined;
        given.list = listOf([GOOD, WATCHED, { ...NOW, roles: ["previous"] }, version(10, "2026-12-24", ["current"])], { state: "b" });
        return { status: 409, json: refusal(5, "LOCKED", "versions_changed", "x") };
      },
    };
    await app(page, given);
    await page.goto("#/data");
    await button(page, WATCHED, "标为有问题").click();
    await question(page).getByRole("button", { name: "标为有问题" }).click();
    await expect(row(page, WATCHED).getByRole("alert")).toHaveText("版本刚刚变了，请再看一遍。");
    await expect(question(page)).toHaveCount(0);
    await expect(card(page).locator(".version-row .big")).toHaveText(["20261224.1", "20261223.1", "20261218.1", "20261211.1"]);
    await expect(said(page)).toHaveCount(0);
    // Asked again, it goes on from the new list.
    await button(page, WATCHED, "标为有问题").click();
    await expect(question(page)).toBeVisible();
    await expect(card(page).getByText("版本刚刚变了")).toHaveCount(0);
  });

  for (const [name, v, after] of [
    ["", WATCHED, [GOOD, WATCHED, { ...NOW, roles: ["previous"] }, version(10, "2026-12-24", ["current"])]],
    [", whose version is gone", BEFORE, [GOOD, WATCHED, { ...NOW, roles: ["previous"] }, version(10, "2026-12-24", ["current"])]],
  ] as [string, KeptVersion, KeptVersion[]][])
    test(`a question open while an update saves a new version is closed${name}: what it said may not be so any more`, async ({ page }) => {
      const jobs: Job[] = [];
      const given: Given = { list: listOf([GOOD, WATCHED, BEFORE, NOW]), would: { removed: [v] }, due: true };
      const asked = await app(page, given, jobs);
      await page.goto("#/data");
      await button(page, v, "标为有问题").click();
      await expect(question(page)).toBeVisible();
      await page.getByRole("button", { name: "更新到今天" }).click();
      await expect(question(page).getByRole("button", { name: "标为有问题" })).toBeDisabled();
      given.list = listOf(after, { state: "b" });
      jobs[0]!.params = { last_day: "2026-12-24" };
      await expect(card(page).locator(".version-row .big").first()).toHaveText("20261224.1");
      await expect(question(page)).toHaveCount(0);
      await expect(card(page).getByRole("alert")).toHaveText("版本刚刚变了，请再看一遍。");
      await expect(row(page, WATCHED).getByRole("alert")).toHaveCount(v === WATCHED ? 1 : 0);
      expect(asked.map((r) => r.dry_run)).toEqual([true]);
    });

  test("going back to the newer version fails: said in the notice, which stays", async ({ page }) => {
    const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
    const why = "磁盘拒绝了写入。〔后端〕";
    await app(page, {
      list: listOf([used, { ...NOW, roles: ["previous"] }], { rolled_back_from: NOW.id }),
      status: { version: used, from: { id: NOW.id, name: NOW.name, readable: true, kept: true, state: "a" } },
      refuse: () => ({ status: 422, json: refusal(2, "USAGE", "no_access", why) }),
    });
    await page.goto("#/");
    await notice(page).getByRole("button", { name: "回到 20261223.1" }).click();
    await expect(notice(page).getByRole("alert")).toContainText(why);
    await expect(notice(page)).not.toContainText("就回不到");
  });

  test("the notice on going back, with the versions others by now: it says to look once more, and is asked again by what they are now", async ({ page }) => {
    const used = { ...WATCHED, roles: ["current", "candidate"] as Role[] };
    const left = { ...NOW, roles: ["previous"] as Role[] };
    const from = (state: string): RolledBackFrom => ({ id: NOW.id, name: NOW.name, readable: true, kept: true, state });
    const given: Given = {
      list: listOf([used, left], { rolled_back_from: NOW.id }),
      status: { version: used, from: from("a") },
      refuse: ({ state }) => {
        if (state === "b") return undefined;
        // Marked reliable in another window.
        const marked: KeptVersion = { ...used, roles: ["current", "reliable"], reliable_by: "user" };
        given.list = listOf([marked, left], { state: "b", rolled_back_from: NOW.id });
        given.status = { version: marked, from: from("b") };
        return { status: 409, json: refusal(5, "LOCKED", "versions_changed", "x") };
      },
      change: () => {
        given.list = listOf([NOW, { ...used, roles: ["previous", "reliable"] }], { state: "c" });
        given.status = { version: NOW, from: null };
      },
    };
    const asked = await app(page, given);
    await page.goto("#/");
    const again = page.waitForResponse("**/api/data_version_change");
    const go = notice(page).getByRole("button", { name: "回到 20261223.1" });
    await go.click();
    await again;
    await expect(notice(page).getByRole("alert")).toHaveText("版本刚刚变了，请再看一遍。");
    await page.waitForLoadState("networkidle");
    await go.click();
    await expect(notice(page)).toHaveCount(0);
    expect(asked.map((r) => r.state)).toEqual(["a", "b"]);
  });

  test("the versions do not read: the card says why", async ({ page }) => {
    const given: Given = { list: listOf([]) };
    await app(page, given);
    await page.route("**/api/data_versions", (r) => r.fulfill({ status: 422, json: refusal(2, "USAGE", "data_root_incomplete", BROKEN) }));
    await page.goto("#/data");
    await expect(card(page).getByRole("alert")).toContainText(BROKEN);
  });
});

test("the Python version keeps its own card, and is not asked for the versions by their roles", async ({ page }) => {
  let asked = 0;
  await page.route("**/api/data_versions", (r) => {
    asked += 1;
    return r.abort();
  });
  await page.route("**/api/settings_show", async (r) => {
    const res = await r.fetch();
    await r.fulfill({ response: res, json: { ...(await res.json()), keep_versions: 5, pinned_versions: [] } });
  });
  await page.goto("#/data");
  await expect(card(page)).toContainText("自动保留最近 5 个版本");
  await expect(card(page).getByRole("button", { name: "切换到这个版本使用" }).first()).toBeVisible();
  await expect(card(page)).not.toContainText(/观察中|可靠版/);
  expect(asked).toBe(0);
});
