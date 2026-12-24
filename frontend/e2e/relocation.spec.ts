// 更改位置 in the desktop app: what is said of the folder chosen, the move or copy as it goes, and what came of it. The
// page is the App's: the operations go over HTTP to the backend, those on the folders and the jobs to the test, so it
// holds against both versions; the folder dialog is the test's too. Every sentence on a folder is place.test.ts's.
import type { Page } from "@playwright/test";
import type { FolderCheck, LeftFile, Relocated } from "../src/api/types.gen";
import { asApp } from "./asApp";
import { noVersions } from "./backend";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { refusal } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const GB = 1024 ** 3;
const OLD = "D:\\WeQuant";
const NEW = "E:\\股票";
const INNER = `${NEW}\\wequant-data`;

interface Job {
  id: number;
  kind: string;
  home: string;
  state: "queued" | "running" | "succeeded" | "failed" | "cancelled";
  request: Record<string, unknown>;
  fraction: number;
  stage: string;
  params: object;
  error: object | null;
  cancellable?: boolean;
  position?: number | null;
}
const job = (id: number, kind: string, more: Partial<Job> = {}): Job => ({ id, kind, home: OLD, state: "running", request: {}, fraction: 0.3, stage: "start", params: {}, error: null, ...more });

/** The backend as a test has it, and what was asked of it. */
class World {
  home = OLD;
  source = "config";
  broken = false;
  folders: Record<string, Partial<FolderCheck>> = { [OLD]: { kind: "app_data", data_bytes: 3 * GB }, [NEW]: { kind: "empty" } };
  jobs: Job[] = [];
  result: Partial<Relocated> = {};
  /** What the folder dialog answers. */
  pick = NEW;
  started: { kind: string; request: { to?: string; mode?: string } }[] = [];
  used: string[] = [];
  cancelled: number[] = [];
  /** How often setup_status was asked since hold. */
  asked = 0;
  private wait: Promise<void> = Promise.resolve();
  private seq = 1;

  constructor(private page: Page) {}

  async open(hash = "#/data") {
    const { page } = this;
    const answer = (op: string, json: (request: Record<string, unknown>) => object) => page.route(`**/api/${op}`, (r) => r.fulfill({ json: json(r.request().postDataJSON() ?? {}) }));
    const info = (j: Job) => ({ data_version: null, data_version_name: null, position: null, text: "", created_at: "2026-12-14T10:00:00", started_at: "2026-12-14T10:00:01", ended_at: null, seq: ++this.seq, ...j });
    const byId = ({ id }: Record<string, unknown>) => this.jobs.find((j) => j.id === id)!;
    await noVersions(page);
    await page.route("**/api/setup_status", async (r) => {
      this.asked += 1;
      await this.wait;
      await r.fulfill({ json: { home: this.home, home_source: this.source, has_data: true, needs_setup: false, setup: {} } });
    });
    await answer("folder_check", ({ path }) => ({ kind: "missing", why: null, free_bytes: 120 * GB, data_bytes: null, has_dirs: false, ...this.folders[path as string], path }));
    await answer("jobs_list", () => ({ jobs: this.jobs.map(info) }));
    await answer("jobs_show", (r) => info(byId(r)));
    await answer("jobs_start", (r) => {
      this.started.push(r as World["started"][number]);
      this.jobs.unshift(job(100 + this.jobs.length, r.kind as string, { request: r.request as Job["request"], stage: "relocate_check", fraction: 0 }));
      return info(this.jobs[0]!);
    });
    await answer("jobs_cancel", (r) => {
      this.cancelled.push(r.id as number);
      return info(Object.assign(byId(r), { state: "cancelled" }));
    });
    await answer("jobs_result", (r) => {
      const { to, mode } = byId(r).request;
      return { home: to, previous: OLD, mode, files: 1204, bytes: 3 * GB, renamed: false, seconds: 9, left_behind: [], ...this.result };
    });
    await answer("data_use_home", ({ path }) => {
      this.used.push(path as string);
      const previous = this.home;
      this.home = path as string;
      this.broken = false;
      return { home: path!, previous };
    });
    await page.route("**/api/storage_usage", async (r) => r.fulfill({ json: { ...(await (await r.fetch()).json()), folder: { files: 1204, bytes: 3 * GB } } }));
    await page.route("**/api/data_status", async (r) =>
      this.broken
        ? r.fulfill({ status: 422, json: refusal(2, "USAGE", "data_root_incomplete", "数据打不开了。〔后端〕") })
        : r.fulfill({ json: { ...(await (await r.fetch()).json()), home: this.home, last_trade_date: "2026-12-23", update_due: false } }),
    );
    await asApp(page, () => this.pick);
    await page.goto(hash);
    await expect(bar(page)).toContainText(this.broken ? "数据打不开" : "本地最新交易日");
  }

  async choose(path = NEW) {
    this.pick = path;
    await card(this.page).getByRole("button", { name: "更改位置…" }).click();
    await expect(card(this.page).getByRole("note", { name: "这个文件夹" })).not.toHaveText(/^正在查看/);
  }

  /** setup_status is not answered until what this returns is called. */
  hold(): () => void {
    let go = () => undefined as void;
    this.wait = new Promise((ok) => (go = ok));
    this.asked = 0;
    return go;
  }

  /** The newest job is this far now. */
  set(more: Partial<Job>) {
    Object.assign(this.jobs[0]!, more);
  }

  /** The new place is used from now on, by the job too. */
  switched(more: Partial<Job>) {
    this.home = this.jobs[0]!.request.to as string;
    for (const j of this.jobs) j.home = this.home;
    this.set(more);
  }
}

const card = (page: Page) => page.getByRole("region", { name: "存储位置" });
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const note = (page: Page, name = "这个文件夹") => card(page).getByRole("note", { name });
const go = (page: Page, name: string) => card(page).getByRole("button", { name, exact: true });
const progress = (page: Page, verb: "移动" | "复制") => card(page).getByRole("status", { name: `正在${verb}数据` });
const where = (page: Page) => card(page).locator(".loc-path");

test("a copy, the default: how far it is, stopped until it switches, and then every page has the new folder", async ({ page }) => {
  const world = new World(page);
  await world.open();
  await expect(card(page)).toContainText("共 3.00 GB，下载的原始数据也算在内");
  await world.choose();
  await expect(note(page)).toHaveText("要放过去约 3.00 GB，所在磁盘还有 120.00 GB 可用。");
  await expect(note(page, "什么时候")).toHaveText("期间可以照常看个股、改策略；更新数据要等它做完。");
  await expect(card(page).getByRole("radio", { name: /复制过去/ })).toBeChecked();
  await expect(card(page).getByRole("radio")).toHaveCount(2);
  await go(page, "开始复制").click();
  expect(world.started).toEqual([{ kind: "data_relocate", request: { to: NEW, mode: "copy" } }]);
  world.set({ stage: "relocate_copy", params: { done_mb: 1536, total_mb: 3072 }, fraction: 0.4 });
  await expect(progress(page, "复制")).toContainText("已复制 1536/3072 MB");
  await expect(progress(page, "复制")).toContainText("40%");
  await expect(progress(page, "复制").getByRole("button", { name: "取消" })).toBeEnabled();
  await expect(go(page, "更改位置…")).toBeDisabled();
  world.set({ stage: "relocate_switch", params: {}, fraction: 0.95, cancellable: false });
  await expect(progress(page, "复制")).toHaveText(/^(正在切换到新的数据文件夹，这时保存要等一下|复制完成并核对无误，正在改用新的数据目录) · 95%$/);
  await expect(progress(page, "复制").getByRole("button")).toHaveCount(0);
  world.switched({ state: "succeeded", fraction: 1, cancellable: undefined });
  const done = card(page).getByRole("status");
  await expect(done).toContainText(`数据已复制到 ${NEW}（1,204 个文件，3.00 GB），所有页面已经改用这里的数据。`);
  await expect(done).toContainText(`旧位置 ${OLD} 没有动过，约占 3.00 GB，确认没问题后可以自己删掉。`);
  await expect(where(page)).toHaveText(NEW);
  await expect(go(page, "更改位置…")).toBeEnabled();
});

test("a move uses the new folder before it has deleted the old files: the page has it by then, and says at the end what is left and why", async ({ page }) => {
  const world = new World(page);
  world.result.left_files = [
    { path: `${OLD}\\pools\\.wequant-12.3.tmp`, why: "half_written" },
    { path: `${OLD}\\grid\\close\\2026.bin`, why: "same" },
    { path: `${OLD}\\我的笔记.txt`, why: "not_copied" },
    { path: `${OLD}\\strategies\\s-1\\meta.json`, why: "changed" },
  ] satisfies LeftFile[];
  await world.open();
  await world.choose();
  await card(page).getByRole("radio", { name: /移过去/ }).check();
  await go(page, "开始移动").click();
  await expect(progress(page, "移动")).toBeVisible();
  expect(world.started[0]!.request).toEqual({ to: NEW, mode: "move" });
  // Where the data are takes a while to be read again: the jobs name the new folder already, and it is not another one's.
  const read = world.hold();
  world.switched({ stage: "relocate_remove", fraction: 0.97, cancellable: false });
  await expect(progress(page, "移动")).toContainText("正在删除旧位置的数据");
  await expect.poll(() => world.asked).toBeGreaterThan(0);
  await page.waitForTimeout(300);
  await expect(progress(page, "移动")).toBeVisible();
  await expect(page.getByRole("status", { name: "另一个数据文件夹的任务" })).toHaveCount(0);
  read();
  await expect(where(page)).toHaveText(NEW);
  await expect(progress(page, "移动")).toContainText("正在删除旧位置的数据");
  await expect(progress(page, "移动").getByRole("button")).toHaveCount(0);
  // Its folder is the one in use, not another one.
  await expect(page.getByRole("status", { name: "另一个数据文件夹的任务" })).toHaveCount(0);
  // The end is reached while the user is on another page: what is left is still said on coming back.
  await page.goto("#/strategy?view=list");
  await expect(bar(page)).toContainText("本地最新交易日");
  world.set({ state: "succeeded", fraction: 1, cancellable: undefined });
  await page.waitForTimeout(1200);
  await page.goto("#/data");
  await expect(card(page)).toContainText(`数据已移动到 ${NEW}`);
  const left = card(page).getByRole("group");
  await expect(left.locator("summary")).toHaveText(["旧位置可能还有 2 个文件，新位置里没有，或者和那里的不同：请先看一下再删", "旧位置可能还有 1 个文件，新位置里都有一样的，可以放心删掉", "旧位置可能还有 1 个文件，是没有存完的临时文件，可以放心删掉"]);
  await expect(left.first().getByRole("listitem")).toHaveText([`${OLD}\\我的笔记.txt`, `${OLD}\\strategies\\s-1\\meta.json`]);
  for (const folded of [left.nth(1), left.last()]) await expect(folded.getByRole("listitem")).toHaveCount(0);
  await go(page, "知道了").click();
  await expect(left).toHaveCount(0);
  await expect(card(page)).toContainText(`数据已移动到 ${NEW}`);
});

for (const [mode, name] of [["copy", "复制"], ["move", "移动"]] as const)
  test(`${name}: a strategy being changed keeps what is not saved while every page reads the new folder`, doesNotNeed("screen"), async ({ page }) => {
    const world = new World(page);
    world.jobs = [job(7, "data_relocate", { request: { to: NEW, mode }, stage: "relocate_copy", params: { done_mb: 1, total_mb: 2 } })];
    await world.open("#/strategy?new=1");
    const box = page.getByLabel("策略名称").first();
    await box.fill("还没保存的名字");
    let read = 0;
    page.on("request", (r) => void (read += Number(r.url().endsWith("/api/data_status"))));
    world.switched({ state: "succeeded", fraction: 1 });
    await expect.poll(() => read).toBeGreaterThan(0);
    await page.waitForTimeout(500);
    await expect(box).toHaveValue("还没保存的名字");
    await page.getByRole("link", { name: "数据", exact: true }).click();
    await expect(where(page)).toHaveText(NEW);
  });

test.describe("a save refused", () => {
  test.use({ allowConsole: [/status of 409/] });

  test("a strategy that cannot be saved while the new folder is taken into use: why is said, it stays as it was typed, and is saved the next time", doesNotNeed("screen"), async ({ page }) => {
    const world = new World(page);
    world.jobs = [job(7, "data_relocate", { request: { to: NEW, mode: "copy" }, stage: "relocate_switch", fraction: 0.92, cancellable: false })];
    const strategy = { factors: [{ name: "20 日涨跌幅", expr: ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1], prefer: "high", weight: 1 }] };
    const name = `切换时保存-${Date.now()}`;
    const { id } = await (await page.request.post("api/strategy_save", { data: { strategy, name } })).json();
    await world.open(`#/strategy?id=${id}`);
    const box = page.getByLabel("策略名称").first();
    await box.fill(`${name}，改过`);
    const save = page.getByRole("button", { name: "保存", exact: true });
    const said = page.getByRole("region", { name: "策略状态" }).getByRole("alert");
    // The switch of this WeQuant, and of another one that uses the new folder already.
    for (const why of ["正在切换到新的数据文件夹，这一步没有做，也没有保存。请过几秒再试", "另一个 WeQuant 正在往这个数据文件夹里复制数据：请等它做完再试"]) {
      await page.route("**/api/strategy_save", (r) => r.fulfill({ status: 409, json: refusal(5, "LOCKED", "store_busy", why) }), { times: 1 });
      await save.click();
      await expect(said).toHaveText(`没有保存${why}`);
      await expect(box).toHaveValue(`${name}，改过`);
    }
    world.switched({ state: "succeeded", fraction: 1 });
    await expect(save).toBeEnabled();
    await save.click();
    await expect(said).toHaveCount(0);
    await expect.poll(async () => (await (await page.request.post("api/strategy_show", { data: { id } })).json()).name).toBe(`${name}，改过`);
  });
});

test("files left in the old folder are said on every page after WeQuant is opened again, until the user knows; hundreds of them by their number", async ({ page }) => {
  const world = new World(page);
  world.jobs = [job(9, "data_relocate", { state: "succeeded", request: { to: OLD, mode: "move" }, fraction: 1 })];
  const files = (n: number, why: LeftFile["why"]) => Array.from({ length: n }, (_, i): LeftFile => ({ path: `C:\\旧的\\${why}-${i}.wequant-moved`, why }));
  world.result = { previous: "C:\\旧的", left_files: [...files(312, "same"), ...files(2, "changed"), ...files(1, "half_written")] };
  await world.open("#/strategy?view=list");
  const said = page.getByRole("region", { name: "旧位置还有文件" });
  await expect(said).toContainText(`数据已经移动到 ${OLD}`);
  await expect(said).toContainText("旧位置 C:\\旧的 可能还有 315 个文件，其中 2 个请先看一下再删。");
  await said.getByRole("link", { name: "去数据页看是哪些 ›" }).click();
  const left = card(page).getByRole("group");
  await expect(left.locator("summary")).toContainText(["可能还有 2 个文件", "可能还有 312 个文件", "可能还有 1 个文件"]);
  await expect(said).toHaveCount(0); // the card says it here
  await left.nth(1).locator("summary").click();
  await expect(left.nth(1).getByRole("listitem")).toHaveCount(5);
  await expect(left.nth(1)).toContainText("这里只列了前 5 个。");
  await go(page, "知道了").click();
  await expect(left).toHaveCount(0);
  for (const hash of ["#/data", "#/strategy?view=list"]) {
    await page.goto(hash);
    await page.reload();
    await expect(bar(page)).toContainText("本地最新交易日");
    await page.waitForTimeout(300);
    await expect(said).toHaveCount(0);
    await expect(left).toHaveCount(0);
  }
  // Another move is said again, and its 知道了 there will do too; a copy, or a folder used since, has nothing to say.
  world.jobs = [{ ...world.jobs[0]!, id: 12 }];
  await page.reload();
  await expect(said).toBeVisible();
  world.home = NEW;
  await page.reload();
  await expect(bar(page)).toContainText("本地最新交易日");
  await page.waitForTimeout(300);
  await expect(said).toHaveCount(0);
  world.home = OLD;
  await page.reload();
  await said.getByRole("button", { name: "知道了" }).click();
  await expect(said).toHaveCount(0);
});

test("cancelled, the data are where they were; one that failed says why, as the backend does", async ({ page }) => {
  const world = new World(page);
  await world.open();
  await world.choose();
  await go(page, "开始复制").click();
  await progress(page, "复制").getByRole("button", { name: "取消" }).click();
  await expect(card(page).getByRole("status")).toHaveText(`已取消，数据仍在 ${OLD}，没有动过。`);
  await world.choose();
  await go(page, "开始复制").click();
  await expect(progress(page, "复制")).toBeVisible();
  world.set({ state: "failed", error: refusal(2, "USAGE", "copy_differs", "grid/close/2026.bin 复制过去以后和原来的不同。〔后端〕") });
  await expect(card(page).getByRole("alert")).toHaveText("没有完成，数据仍在原来的位置grid/close/2026.bin 复制过去以后和原来的不同。〔后端〕");
  await expect(where(page)).toHaveText(OLD);
});

test("the folder chosen decides what is offered, and where the data go", async ({ page }) => {
  const world = new World(page);
  world.folders[NEW] = { kind: "other" };
  await world.open();
  const offered = async (path: string, note1: RegExp, buttons: string[]) => {
    await world.choose(path);
    await expect(note(page)).toHaveText(note1);
    await expect(card(page).locator(".loc-confirm").getByRole("button")).toHaveText(["‹ 重新选位置", "取消", ...buttons]);
    await go(page, "取消").click();
  };
  // Other things there: the whole path of the new folder is said before anything starts.
  await offered(NEW, /有别的东西，数据会放进里面新建的 wequant-data 文件夹/, ["开始复制"]);
  await world.choose();
  await expect(card(page).locator(".loc-confirm .b").first()).toHaveText(`把数据放到 ${INNER}`);
  await go(page, "开始复制").click();
  await expect.poll(() => world.started.map((s) => s.request.to)).toEqual([INNER]);
  world.jobs = [];
  world.started = [];
  await page.reload();
  world.folders[INNER] = { kind: "other" };
  await offered(NEW, /都有别的东西/, []);
  world.folders["F:\\别处的"] = { kind: "unused_copy", copy: { from: "G:\\旧数据", of_current: false, whole: false } };
  await offered("F:\\别处的", /没有做完的数据，不能用/, []);
  await offered(`${OLD}\\里面`, /不能在现在的数据文件夹里面/, []);
  // A copy of these data begun before goes on in that folder itself.
  world.folders[NEW] = { kind: "unused_copy", data_bytes: GB, has_dirs: true, copy: { from: OLD, of_current: true, whole: false } };
  await offered(NEW, /^上次往这里复制没有做完。可以接着做/, ["接着复制"]);
  // Data that are whole are used as they are.
  world.folders["F:\\另一份"] = { kind: "app_data", data_bytes: GB, last_day: "2026-11-30" };
  world.jobs = [job(3, "data_backfill")];
  await page.reload();
  await world.choose("F:\\另一份");
  await expect(note(page)).toContainText("（1.00 GB，到 2026-11-30；现在用的到 2026-12-23）");
  await expect(note(page, "没做完的任务")).toBeVisible();
  await go(page, "直接改用").click();
  await expect(where(page)).toHaveText("F:\\另一份");
  expect(world.used).toEqual(["F:\\另一份"]);
  expect(world.started).toEqual([]);
});

test("with other jobs at work it says which it waits for; a disk that seems too small is said by what is chosen", async ({ page }) => {
  const world = new World(page);
  world.jobs = [job(3, "data_backfill")];
  world.folders[NEW] = { kind: "empty", free_bytes: GB };
  await world.open();
  await world.choose();
  await expect(note(page, "什么时候")).toHaveText(/^会等“补齐历史”做完再开始。期间/);
  await expect(note(page, "空间")).toHaveText("所在磁盘只剩 1.00 GB，可能放不下。");
  await card(page).getByRole("radio", { name: /移过去/ }).check();
  await expect(note(page, "空间")).toContainText("在同一块盘上移动不用另外的空间");
  await go(page, "开始移动").click();
  world.set({ state: "queued", stage: "", position: 1 });
  await expect(progress(page, "移动")).toContainText("前面还有任务，做完就开始。");
  await expect(progress(page, "移动").getByRole("button", { name: "取消" })).toBeEnabled();
  world.jobs.pop();
  world.set({ state: "running", stage: "relocate_check", position: null });
  await expect(progress(page, "移动")).toContainText("%");
});

test.describe("data that do not read", () => {
  test.use({ allowConsole: [/status of 422/] });
  test("they are taken along as they are, but where there are none; a whole copy of them can be used in their place", async ({ page }) => {
    const world = new World(page);
    world.broken = true;
    world.folders[OLD] = { kind: "incomplete", why: "数据打不开了。〔后端〕" };
    world.folders["F:\\备份"] = { kind: "unused_copy", copy: { from: OLD, of_current: true, whole: true }, last_day: "2026-12-20" };
    await world.open();
    await world.choose();
    await expect(note(page)).toContainText("现在的数据打不开，会原样放过去，到了新位置也还是打不开。");
    await expect(go(page, "开始复制")).toBeEnabled();
    await go(page, "取消").click();
    // The disk is not there, say.
    world.folders[OLD] = { kind: "missing" };
    let found = () => undefined as void;
    const looked = new Promise<void>((ok) => (found = ok));
    await page.route("**/api/folder_check", async (r) => {
      if (r.request().postDataJSON().path === OLD) await looked;
      await r.fallback();
    });
    await page.reload();
    await go(page, "更改位置…").click();
    // Nothing is offered before that is known.
    await expect(note(page)).toHaveText("正在查看这个文件夹…");
    await page.waitForTimeout(300);
    await expect(note(page)).toHaveText("正在查看这个文件夹…");
    found();
    await expect(note(page)).toContainText("现在的位置上没有数据，不能复制或移动。");
    await expect(card(page).locator(".loc-confirm").getByRole("button")).toHaveText(["‹ 重新选位置", "取消"]);
    await go(page, "取消").click();
    await world.choose("F:\\备份");
    await expect(note(page)).toHaveText(`这里有一份从 ${OLD} 复制来的完整数据（到 2026-12-20）。现在的数据打不开，可以直接改用它。`);
    await go(page, "直接改用").click();
    await expect(where(page)).toHaveText("F:\\备份");
    await expect(bar(page)).toContainText("本地最新交易日");
  });

  test("the folder shown stays while they are read again, and open or not any more; so does what is said of them", async ({ page }) => {
    const world = new World(page);
    world.broken = true;
    let year = 2020;
    world.jobs = [job(4, "data_backfill", { params: { last_year: year } })];
    await world.open();
    await world.choose();
    await page.route("**/api/data_status", async (r) => {
      await new Promise((ok) => setTimeout(ok, 300));
      await r.fallback();
    });
    // Everything the card says from here on, also for a moment.
    await card(page).evaluate((el) => {
      const seen: string[][] = [];
      const look = () => seen.push([el.querySelector(".loc-path")!.textContent!, String(el.querySelector('[aria-label="这个文件夹"]')?.textContent?.includes("打不开"))]);
      new MutationObserver(look).observe(el, { childList: true, characterData: true, subtree: true, attributes: true });
      look();
      Object.assign(window, { seen });
    });
    const said = () => page.evaluate(() => (window as unknown as { seen: string[][] }).seen.splice(0).map((s) => s.join(" ")).filter((s, i, all) => s !== all[i - 1]));
    // Each piece of history saved has every page read the data again.
    for (const [broken, seen] of [
      [true, ["true"]],
      [false, ["true", "false"]],
      [true, ["false", "true"]],
      [true, ["true"]],
      [false, ["true", "false"]],
    ] as const) {
      world.broken = broken;
      const read = page.waitForResponse("**/api/data_status");
      world.set({ params: { last_year: --year } });
      await read;
      if (broken) await expect(note(page)).toContainText("打不开");
      else await expect(note(page)).not.toContainText("打不开");
      await page.waitForTimeout(200);
      await card(page).evaluate((el) => el.toggleAttribute("data-looked")); // the last look
      expect(new Set(await said())).toEqual(new Set(seen.map((s) => `${OLD} ${s}`)));
    }
  });
});

for (const source of ["argument", "environment"])
  test(`the data folder given when WeQuant was started (${source}): it cannot be changed here, and it says why`, async ({ page }) => {
    const world = new World(page);
    world.source = source;
    await world.open();
    await expect(go(page, "更改位置…")).toBeDisabled();
    await expect(note(page, "不能更改位置")).toHaveText("数据位置是启动 WeQuant 时指定的，在这里改不了。");
  });

test("a move that closing WeQuant stopped: 接着做 asks for the same again; 不做了 says once what is left where, and never again", async ({ page }) => {
  const world = new World(page);
  const cut = job(7, "data_relocate", { state: "cancelled", stage: "interrupted", request: { to: NEW, mode: "move" } });
  world.jobs = [cut];
  world.folders[NEW] = { kind: "unused_copy", data_bytes: 1.8 * GB, copy: { from: OLD, of_current: true, whole: false } };
  await world.open();
  const said = note(page, "上次没有做完");
  await expect(said).toContainText(`上次移动没有做完，数据仍在 ${OLD}。已经复制到 ${NEW} 的还留着，约 1.80 GB。`);
  await said.getByRole("button", { name: "接着做" }).click();
  await expect(progress(page, "移动")).toBeVisible();
  await expect(said).toHaveCount(0);
  expect(world.started).toEqual([{ kind: "data_relocate", request: { to: NEW, mode: "move" } }]);
  world.jobs = [cut];
  await page.reload();
  await said.getByRole("button", { name: "不做了" }).click();
  await expect(said).toHaveText(`不会再提醒。已经复制过去的请自己删掉：${NEW}，约 1.80 GB。`);
  await page.reload();
  await expect(where(page)).toHaveText(OLD);
  await page.waitForTimeout(300);
  await expect(said).toHaveCount(0);
  // Another one cut short later is said again; not where the folder has other things by now, or the data are there.
  world.jobs = [{ ...cut, id: 8 }, cut];
  await page.reload();
  await expect(said).toContainText("上次移动没有做完");
  world.folders[NEW] = { kind: "other" };
  await page.reload();
  await expect(where(page)).toHaveText(OLD);
  await page.waitForTimeout(300);
  await expect(said).toHaveCount(0);
});

test("a job that cannot be stopped for the moment, as an update saving what it has: its 取消 cannot be pressed", async ({ page }) => {
  const world = new World(page);
  world.jobs = [job(5, "data_update", { cancellable: false })];
  await world.open();
  const cancel = bar(page).getByRole("button", { name: "取消" });
  await expect(cancel).toBeDisabled();
  world.set({ cancellable: true });
  await expect(cancel).toBeEnabled();
});
