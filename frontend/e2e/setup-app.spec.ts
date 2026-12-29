// The desktop app's first-run folder step, in the browser with a fake app in place of the real one. An init script turns
// the IPC transport on (the dev window's localStorage switch) and gives the page window.__TAURI_INTERNALS__: the
// operations of the folder step (setup_status, setup_save, folder_check, data_use_home) are answered as the test says
// (window.__wqFake), the system's folder dialog returns the folder the test chose, and every other operation goes on to
// `wequant serve` over HTTP, the build's estimate with the App-only bytes added. op answers as the app's does
// (src-tauri/src/ops.rs): a result as the raw bytes of its JSON text, an ErrorBody as its JSON text. No job starts (jobs_start is
// refused), so nothing reaches BaoStock. The real operations are wq-service's; the screens job of the desktop workflow
// shows the step with them.
//
// WQ_SHOTS=<folder> saves a screenshot of each case there.
import type { Page } from "@playwright/test";
import { join } from "node:path";
import { noVersions } from "./backend";
import { expect, test } from "./fixtures";


const GB = 1024 ** 3;
const HOME = "C:\\Users\\u\\WeQuant";
const PYTHON = "C:\\Users\\u\\.wequant";
const INSIDE = "C:\\Users\\u\\AppData\\Roaming\\io.github.herrrhesse.wequant\\data";
const SMALL = "D:\\WeQuant";
const PYTHON_WHY = "这是 Python 版 WeQuant 的数据文件夹，桌面版读不了。请选一个空文件夹重新建库，或者选桌面版用过的数据文件夹。";
const INSIDE_HINT = "这个文件夹在 WeQuant 自己的目录里，卸载时可能被一起删掉，请换一个位置。";

type Check = { kind: string; why?: string | null; free_bytes?: number | null; data_bytes?: number | null; has_dirs?: boolean; unreadable?: { file: string; hint: string }[]; years?: number; scope?: object; pool_name?: string };
type Refusal = { refuse: { code: string; hint: string } };
interface Setup {
  /** folder_check's answer per path (a missing folder when not listed). */
  folders: Record<string, Check | Refusal>;
  /** What the folder dialog does next: the path chosen, null when closed, or an error message. */
  dialog: { pick: string | null } | { fail: string };
  /** The build estimate's App-only bytes. */
  need: number | null;
  /** Its history_bytes: what the earlier history takes more; none when not given. */
  history?: number;
  /** Its history_seconds: how long that takes; not said when not given. */
  historySeconds?: number;
  /** Stocks downloaded before, as the estimate says; its own number when not given. */
  already?: number;
  /** The same two of the folders where they are others. */
  there?: Record<string, { already: number; need: number }>;
  /** HOME holds data: no first run. */
  data?: boolean;
  /** What the setup had saved when it was left. */
  saved?: object;
  /** The jobs listed, in place of the backend's. */
  jobs?: { id: number }[];
}
interface Seen {
  checks: string[];
  uses: Record<string, unknown>[];
  saves: Record<string, unknown>[];
  starts: Record<string, unknown>[];
  dialogs: number;
  http: string[];
  /** The folder each estimate was asked for. */
  estimates: unknown[];
}

/** The fake app, before the page's scripts: a first run whose data folder is HOME, not made yet. */
async function fakeApp(page: Page, setup: Setup) {
  await noVersions(page);
  await page.addInitScript(
    ({ setup, home }) => {
      localStorage.setItem("wequant.transport", "ipc");
      const seen = { checks: [] as string[], uses: [] as unknown[], saves: [] as unknown[], starts: [] as unknown[], dialogs: 0, http: [] as string[], estimates: [] as unknown[] };
      const w = window as unknown as Record<string, unknown>;
      w.__wqFake = { setup, seen };
      let status = { home, home_source: "default", has_data: !!setup.data, needs_setup: !setup.data, setup: (setup.saved ?? {}) as Record<string, unknown> };
      const refusal = (code: string, hint: string) => ({ exit: 2, name: "USAGE", message: code, detail: [{ code, message: code, hint }], complete: true });
      let token: Promise<string> | null = null;
      /** `wequant serve`'s answer as its text; an error's text is thrown. */
      const http = async (name: string, request: unknown) => {
        seen.http.push(name);
        token ??= fetch("/api/token").then((r) => r.json()).then((t: { token: string }) => t.token);
        const r = await fetch(`/api/${name}`, {
          method: "POST",
          headers: { "content-type": "application/json", "X-WeQuant-Token": await token },
          body: JSON.stringify(request),
        });
        const text = await r.text();
        if (!r.ok) throw text;
        return text;
      };
      const raw = (text: string) => new TextEncoder().encode(text).buffer;
      const ops: Record<string, (request: Record<string, unknown>) => unknown> = {
        setup_status: () => status,
        setup_save: (request) => {
          seen.saves.push(request);
          status = { ...status, setup: { ...status.setup, ...request } };
          return status;
        },
        folder_check: (request) => {
          const path = request.path as string;
          seen.checks.push(path);
          const answer = (w.__wqFake as { setup: Setup }).setup.folders[path] ?? { kind: "missing" };
          if ("refuse" in answer) throw refusal(answer.refuse.code, answer.refuse.hint);
          return { why: null, free_bytes: null, data_bytes: null, has_dirs: false, ...answer, path };
        },
        data_use_home: (request) => {
          seen.uses.push(request);
          const [path, previous] = [request.path as string, status.home];
          const answer = (w.__wqFake as { setup: Setup }).setup.folders[path];
          const has_data = !!answer && "kind" in answer && answer.kind === "app_data";
          status = { ...status, home: path, has_data, needs_setup: !has_data };
          return { home: path, previous };
        },
        data_build_estimate: async (request) => {
          const { home: folder, ...asked } = request; // Python takes no folder
          seen.estimates.push(folder);
          const { setup } = w.__wqFake as { setup: Setup };
          const { need, history, historySeconds, already } = { ...setup, ...setup.there?.[folder as string] };
          return { ...JSON.parse(await http("data_build_estimate", asked)), bytes: need, history_bytes: history ?? null, history_seconds: historySeconds, ...(already === undefined ? {} : { already }) };
        },
        ...(setup.data ? { data_status: async (request: object) => ({ ...JSON.parse(await http("data_status", request)), home: status.home }) } : {}),
        ...(setup.jobs ? { jobs_list: () => ({ jobs: setup.jobs }), jobs_show: ({ id }: { id?: unknown }) => setup.jobs!.find((j) => j.id === id) } : {}),
        jobs_start: (request) => {
          seen.starts.push(request);
          throw refusal("refused", "the fake app starts no jobs");
        },
      };
      w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
      let next = 1;
      w.__TAURI_INTERNALS__ = {
        transformCallback: () => next++,
        unregisterCallback: () => undefined,
        invoke: async (command: string, args: Record<string, unknown>) => {
          if (command === "op") {
            const name = args.name as string;
            const request = (args.request ?? {}) as Record<string, unknown>;
            if (!ops[name]) return raw(await http(name, request));
            try {
              return raw(JSON.stringify(await ops[name](request)));
            } catch (e) {
              throw typeof e === "string" ? e : JSON.stringify(e);
            }
          }
          if (command === "plugin:dialog|open") {
            seen.dialogs += 1;
            const dialog = (w.__wqFake as { setup: Setup }).setup.dialog;
            if ("fail" in dialog) throw dialog.fail;
            return dialog.pick;
          }
          if (command === "op_unwanted") return null;
          if (command === "update_check") return { current: "0.1.0", os: "windows", update: null };
          if (command === "plugin:event|listen") return next++;
          if (command === "plugin:event|unlisten") return null;
          throw `the fake app has no command ${command}`;
        },
      };
    },
    { setup, home: HOME },
  );
}

const seen = (page: Page) => page.evaluate(() => (window as unknown as { __wqFake: { seen: Seen } }).__wqFake.seen);
const dialogNext = (page: Page, dialog: Setup["dialog"]) =>
  page.evaluate((d) => {
    (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup.dialog = d;
  }, dialog);
/** The setup card, or the whole page (a dialog over it). */
const shot = async (page: Page, name: string, whole = false) => {
  const dir = process.env.WQ_SHOTS;
  if (!dir) return;
  const path = join(dir, `${name}.png`);
  await (whole ? page.screenshot({ path }) : page.getByRole("region", { name: "首次启动" }).screenshot({ path }));
};

const FOLDERS: Setup["folders"] = {
  [HOME]: { kind: "missing", free_bytes: 120 * GB },
  [PYTHON]: { kind: "python_data", why: PYTHON_WHY, free_bytes: 120 * GB, has_dirs: true },
  [INSIDE]: { refuse: { code: "inside_app_folder", hint: INSIDE_HINT } },
  [SMALL]: { kind: "empty", free_bytes: 1.5 * GB },
};

async function open(page: Page, setup: Partial<Setup> = {}) {
  await fakeApp(page, { folders: FOLDERS, dialog: { pick: null }, need: 3 * GB, ...setup });
  await page.goto("#/");
  await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
}
const facts = (page: Page) => page.getByLabel("文件夹情况");
const blocked = (page: Page) => page.getByRole("note", { name: "不能继续的原因" });
const nextButton = (page: Page) => page.getByRole("button", { name: "下一步" });

async function choose(page: Page, path: string) {
  await dialogNext(page, { pick: path });
  await page.getByRole("button", { name: "浏览…" }).click();
  await expect(page.getByLabel("数据文件夹")).toHaveText(path);
}

test("App 首次启动: the default folder, not made yet, says it will be made; 下一步 has the backend make it (data_use_home, empty_ok)", async ({ page }) => {
  await open(page);
  await expect(page.getByLabel("数据文件夹")).toHaveText(HOME);
  // Every page is this one until there is data: the menu and the search say so.
  const menu = page.getByRole("navigation", { name: "主导航" });
  await expect(menu.getByRole("link")).toHaveCount(0);
  await expect(menu.getByText("回测", { exact: true })).toHaveAttribute("title", "先把数据准备好");
  await expect(page.getByRole("searchbox", { name: "搜索股票" })).toBeDisabled();
  await expect(facts(page)).toHaveText("所在磁盘还有 120.00 GB 可用。这个文件夹还不存在，下一步时会新建。");
  await expect(page.getByRole("status", { name: "预计耗时" })).toBeVisible();
  await expect(page.getByRole("note", { name: "磁盘空间" })).toHaveCount(0);
  await expect(nextButton(page)).toBeEnabled();
  await shot(page, "1-default-folder-missing");
  await nextButton(page).click();
  await expect.poll(async () => (await seen(page)).starts.length).toBe(1); // the build, in that folder
  const s = await seen(page);
  expect(s.uses).toEqual([{ path: HOME, empty_ok: true }]);
  expect(s.http.filter((op) => op.startsWith("fs_"))).toEqual([]);
});

test("App 首次启动: the user's own data cannot be imported yet, so that is not there to choose, nor spoken of", async ({ page }) => {
  await open(page);
  const setup = page.getByRole("region", { name: "首次启动" });
  await expect(setup.locator(".setup-sources:not(.scope-cards)").getByRole("button")).toHaveText([/^用 BaoStock 新建/, /^使用已有的数据/]);
  await expect(setup).toContainText("可以用 BaoStock 新建，也可以直接用电脑上已有的 WeQuant 数据；");
  await expect(setup).not.toContainText(/导入(?!一份名单)/);
});

for (const step of ["import_folder", "import_check", "import"])
  for (const data of [false, true])
    test(`App 首次启动: left at ${step} by a version that offered it, ${data ? "with" : "without"} data: it starts over at the first step`, async ({ page }) => {
      await fakeApp(page, { folders: data ? { [HOME]: { kind: "app_data" } } : FOLDERS, dialog: { pick: null }, need: 3 * GB, data, saved: { step, source: "import", import_path: "D:\\我的数据", home: HOME } });
      await page.goto("#/setup");
      const steps = page.getByRole("list", { name: "步骤" }).getByRole("button");
      await expect(steps).toHaveText(data ? [/位置和来源/, /准备好了/] : [/位置和来源/, /建最近 3 年/, /补全更早的历史/, /准备好了/]);
      await expect(steps.first()).toHaveAttribute("aria-current", "step");
      await expect(page.getByRole("button", { name: data ? /^使用已有的数据/ : /^用 BaoStock 新建/ })).toHaveAttribute("aria-pressed", "true");
      await expect(page.getByLabel("数据文件夹")).toHaveText(HOME);
      expect((await seen(page)).http).not.toContain("data_own_check");
    });

test("App 首次启动: the Python version's data folder cannot be used: the backend's reason, and no 下一步", async ({ page }) => {
  await open(page);
  await choose(page, PYTHON);
  await expect(blocked(page)).toHaveText(PYTHON_WHY);
  await expect(nextButton(page)).toBeDisabled();
  await shot(page, "2-python-data-folder");
  await page.getByRole("button", { name: /使用已有的数据/ }).click();
  await expect(blocked(page)).toHaveText(PYTHON_WHY);
  await expect(page.getByRole("button", { name: "使用这份数据" })).toBeDisabled();
  expect((await seen(page)).uses).toEqual([]);
});

test("App 首次启动: stocks downloaded before are said with the estimate, and when they are not downloaded again; none, nothing is said", async ({ page }) => {
  await open(page, { already: 120 });
  const estimate = page.getByRole("status", { name: "预计耗时" });
  await expect(estimate).toContainText(/，首次建库预计.+；上次已经下载了 120 只股票，不用重下$/);
  // The other years are asked about again, now with none.
  await page.evaluate(() => {
    (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup.already = 0;
  });
  await page.getByRole("button", { name: "1 年", exact: true }).click();
  await expect(estimate).toContainText("预计");
  await expect(estimate).not.toContainText("已经下载");
});

test("App 首次启动: how long the earlier history takes is said where it is asked for, apart from the build's own time; not known, only that it can be paused", async ({ page }) => {
  await open(page, { historySeconds: 35_280 });
  const history = page.getByRole("checkbox", { name: /^建好后在后台补齐到/ });
  await expect(page.getByRole("status", { name: "预计耗时" })).toContainText(/个交易日，首次建库预计(约|不到)/);
  await expect(history).toHaveAccessibleName(/^建好后在后台补齐到 \d{4} 年（约 10 小时，可以随时暂停）$/);
  for (const [years, seconds, said] of [["1 年", 1200, "（约 20 分钟，可以随时暂停）"], ["5 年", undefined, "年（可以随时暂停）"]] as const) {
    await page.evaluate((value) => {
      (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup.historySeconds = value;
    }, seconds);
    await page.getByRole("button", { name: years, exact: true }).click();
    await expect(history).toHaveAccessibleName(new RegExp(`${said}$`));
  }
});

test("App 首次启动: what a build cut short left counts for the folder chosen alone, not for the one in use", async ({ page }) => {
  const cutShort: Check = { kind: "unfinished_build", free_bytes: 120 * GB, years: 3, scope: { all: true, indexes: [], stocks: [] } };
  await open(page, { folders: { ...FOLDERS, [HOME]: cutShort }, already: 0, need: 6 * GB, there: { [HOME]: { already: 120, need: GB } } });
  const estimate = page.getByRole("status", { name: "预计耗时" });
  const warning = page.getByRole("note", { name: "磁盘空间" });
  await expect(estimate).toContainText("；上次已经下载了 120 只股票，不用重下");
  await choose(page, SMALL);
  await expect(warning).toContainText("所在磁盘只剩 1.50 GB，这次预计要占约 6.00 GB");
  await expect(estimate).toContainText("预计");
  await expect(estimate).not.toContainText("已经下载");
  // A folder that is refused is asked for all the same, and holds nothing up.
  await choose(page, INSIDE);
  await expect(page.getByRole("alert")).toHaveText(INSIDE_HINT);
  await expect(estimate).toContainText("预计");
  await choose(page, HOME);
  await expect(estimate).toContainText("已经下载了 120 只股票");
  // Every estimate, those beside the choices too, was of the folder shown.
  expect([...new Set((await seen(page)).estimates)]).toEqual([HOME, SMALL, INSIDE]);
});

test("App 首次启动: data with a file that does not read is used all the same: 使用已有的数据 says the backend's words for the file and goes on; the other choices, and data without one, say nothing", async ({ page }) => {
  const [damaged, whole] = ["D:\\Data", "D:\\Whole"];
  const hint = "〔后端〕交易日历读不出来：周线、月线的选股现在不能用。更新一次数据会重新写好它。";
  const data = { kind: "app_data", free_bytes: 120 * GB, data_bytes: GB, has_dirs: true };
  await open(page, { folders: { ...FOLDERS, [damaged]: { ...data, unreadable: [{ file: "trading_days.json", hint }] }, [whole]: data } });
  const files = page.getByRole("note", { name: "读不出来的文件" });
  const use = page.getByRole("button", { name: "使用这份数据" });
  await choose(page, damaged);
  // A new build cannot go there anyway: only that is said.
  await expect(blocked(page)).toContainText("这个文件夹里已经有数据");
  await expect(files).toHaveCount(0);
  await page.getByRole("button", { name: /使用已有的数据/ }).click();
  await expect(files.locator("span")).toHaveText([hint]);
  await expect(blocked(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(use).toBeEnabled();
  await shot(page, "6-unreadable-file");
  await choose(page, whole);
  await expect(facts(page)).toContainText("这里已经有一份 WeQuant 数据");
  await expect(files).toHaveCount(0);
  await choose(page, damaged);
  await expect(files).toBeVisible();
  await use.click();
  await expect.poll(async () => (await seen(page)).uses).toEqual([{ path: damaged }]);
});

test("App 首次启动: a folder the uninstaller may delete is refused by the folder check, with what to do; no 下一步", async ({ page }) => {
  await open(page);
  await choose(page, INSIDE);
  await expect(page.getByRole("alert")).toHaveText(INSIDE_HINT);
  await expect(facts(page)).toHaveCount(0);
  await expect(nextButton(page)).toBeDisabled();
  await shot(page, "3-inside-app-folder");
  await choose(page, HOME);
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(nextButton(page)).toBeEnabled();
});

test("App 首次启动: a disk smaller than the build's estimate warns but lets the user go on; enough room, or no estimate, says nothing", async ({ page }) => {
  await open(page, { need: 6 * GB });
  await choose(page, SMALL);
  const warning = page.getByRole("note", { name: "磁盘空间" });
  await expect(warning).toHaveText("所在磁盘只剩 1.50 GB，这次预计要占约 6.00 GB，空间可能不够。可以换一个空间更大的磁盘上的文件夹，或者少建几年。");
  await expect(nextButton(page)).toBeEnabled();
  await shot(page, "4-disk-too-small");
  await choose(page, HOME);
  await expect(facts(page)).toContainText("120.00 GB");
  await expect(warning).toHaveCount(0);
});

test("App 首次启动: with the earlier history filled in after the build, its space counts too; the warning says what helps, and goes when that is done", async ({ page }) => {
  await open(page, { need: GB, history: 9 * GB });
  await choose(page, SMALL);
  const warning = page.getByRole("note", { name: "磁盘空间" });
  const history = page.getByRole("checkbox", { name: /^建好后在后台补齐到/ });
  const room = "空间可能不够。可以换一个空间更大的磁盘上的文件夹，或者";
  await expect(history).toBeChecked();
  await expect(warning).toHaveText(`所在磁盘只剩 1.50 GB，建库加上补齐更早的历史预计要占约 10.00 GB，${room}先不补更早的历史。`);
  await expect(nextButton(page)).toBeEnabled();
  await shot(page, "7-no-room-for-the-history");
  await history.uncheck();
  await expect(warning).toHaveCount(0);
  // No room for the build either; with one year chosen there are no fewer.
  await page.evaluate((need) => {
    (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup.need = need;
  }, 2 * GB);
  await page.getByRole("button", { name: "1 年", exact: true }).click();
  await expect(warning).toHaveText(`所在磁盘只剩 1.50 GB，这次预计要占约 2.00 GB，${room}少选一些股票。`);
  await history.check();
  await expect(warning).toHaveText(`所在磁盘只剩 1.50 GB，建库加上补齐更早的历史预计要占约 11.00 GB，${room}不补更早的历史，并且少选一些股票。`);
});

test("App 首次启动: should the system's folder dialog fail, it says so with 重试, which opens it again; no folder browser in the app", async ({ page }) => {
  await open(page, { dialog: { fail: "dialog plugin unavailable" } });
  await page.getByRole("button", { name: "浏览…" }).click();
  const failed = page.getByRole("alertdialog", { name: "选择数据存放的文件夹" });
  await expect(failed).toContainText("没能打开系统的文件夹对话框");
  await expect(failed).toContainText("详情：dialog plugin unavailable");
  await shot(page, "5-dialog-failed", true);
  await dialogNext(page, { pick: SMALL });
  await failed.getByRole("button", { name: "重试" }).click();
  await expect(failed).toHaveCount(0);
  await expect(page.getByLabel("数据文件夹")).toHaveText(SMALL);
  const s = await seen(page);
  expect(s.dialogs).toBe(2);
  expect(s.http.filter((op) => op.startsWith("fs_"))).toEqual([]);
  await expect(page.getByRole("dialog", { name: "选择数据存放的文件夹" })).toHaveCount(0);
});

// Folders where a first build was cut short.
const OLD = "D:\\旧数据";
const LOST = "D:\\记录坏了";
const LIST = { all: false, indexes: [], stocks: ["600519.SH", "000001.SZ"] };
const UNFINISHED: Setup["folders"] = {
  ...FOLDERS,
  [OLD]: { kind: "unfinished_build", free_bytes: 120 * GB, has_dirs: true, years: 1, scope: LIST, pool_name: "自选" },
  [LOST]: { kind: "unfinished_build", free_bytes: 120 * GB, has_dirs: true },
};
const resumes = (page: Page) => page.getByRole("note", { name: "上次的建库" });
const years = (page: Page, n: number) => page.getByRole("group", { name: "建最近几年" }).getByRole("button", { name: `${n} 年`, exact: true });
const stocks = (page: Page, name: RegExp) => page.getByRole("group", { name: "下载哪些股票" }).getByRole("button", { name });

test("App 首次启动: a folder where a build was cut short goes on as it was asked for; other years are said to download again, and the user's choice stays", async ({ page }) => {
  await open(page, { folders: UNFINISHED });
  await expect(years(page, 3)).toHaveAttribute("aria-pressed", "true");
  await choose(page, OLD);
  await expect(facts(page)).toHaveText("所在磁盘还有 120.00 GB 可用。下一步时改用这个文件夹。");
  await expect(resumes(page)).toHaveText("上次建库没有做完，会接着下载，已经下载的不会重下。");
  await expect(blocked(page)).toHaveCount(0);
  await expect(years(page, 1)).toHaveAttribute("aria-pressed", "true");
  await expect(stocks(page, /^自定义名单/)).toHaveAttribute("aria-pressed", "true");
  await shot(page, "8-unfinished-build");
  await nextButton(page).click();
  const asked = { kind: "data_build", request: { years: 1, scope: LIST, pool_name: "自选" } };
  await expect.poll(async () => (await seen(page)).starts).toEqual([asked]);
  expect((await seen(page)).uses).toEqual([{ path: OLD, empty_ok: true }]);
  // The user's own choice is not taken back, also when the folder is looked at again.
  await years(page, 5).click();
  await expect(resumes(page)).toHaveText("上次建库没有做完，建的是最近 1 年。改了年数，行情要重新下载。");
  await stocks(page, /^沪深全部/).click();
  await page.evaluate((path) => {
    const { folders } = (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup;
    folders[path] = { ...(folders[path] as Check), free_bytes: 119 * 1024 ** 3 };
    window.dispatchEvent(new Event("visibilitychange")); // the user comes back to the window
  }, OLD);
  await expect(facts(page)).toContainText("119.00 GB");
  await expect(years(page, 5)).toHaveAttribute("aria-pressed", "true");
  await expect(stocks(page, /^沪深全部/)).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: /^使用已有的数据/ }).click();
  await expect(blocked(page)).toHaveText("这里上次建库没有做完，还没有能用的数据：请选“用 BaoStock 新建”接着建，或者换一个文件夹。");
  await expect(page.getByRole("button", { name: "使用这份数据" })).toBeDisabled();
  await page.getByRole("button", { name: /^用 BaoStock 新建/ }).click();
  await expect(years(page, 5)).toHaveAttribute("aria-pressed", "true");
  await expect(stocks(page, /^沪深全部/)).toHaveAttribute("aria-pressed", "true");
  // Chosen anew after another folder, it is as it was asked for again.
  await choose(page, HOME);
  await expect(resumes(page)).toHaveCount(0);
  await expect(years(page, 5)).toHaveAttribute("aria-pressed", "true");
  await choose(page, OLD);
  await expect(years(page, 1)).toHaveAttribute("aria-pressed", "true");
  await expect(stocks(page, /^自定义名单/)).toHaveAttribute("aria-pressed", "true");
});

test.describe("App 自定义名单", () => {
  test.use({ allowConsole: [/status of (409|503)/] });

  test("App 首次启动: a list that cannot be read now stays as it was pasted, with the reason; while it is read the setup says so, and what is chosen meanwhile stays", async ({ page }) => {
    await open(page);
    await stocks(page, /^自定义名单/).click();
    const text = page.getByLabel("粘贴股票清单");
    const add = page.getByRole("button", { name: "加入名单" });
    const refuse = (status: number, exit: number, name: string, code: string, hint: string) => ({ status, json: { exit, name, message: "x", detail: [{ code, message: "x", loc: [], path: [], position: null, hint }], complete: true } });
    await text.fill("600519 平安银行");
    for (const [answer, head] of [
      [refuse(503, 4, "UNREACHABLE", "source_unreachable", "连不上 BaoStock，请检查网络。〔后端〕"), "外部数据源暂时连不上"],
      [refuse(409, 5, "LOCKED", "store_busy", "正在下载数据，等它做完，再来加名单。〔后端〕"), "名单没有加入"],
    ] as const) {
      await page.route("**/api/pools_parse", (route) => route.fulfill(answer));
      await add.click();
      await expect(page.getByRole("alert").locator("strong")).toHaveText(head);
      await expect(page.getByRole("alert")).toContainText(answer.json.detail[0]!.hint);
      await expect(text).toHaveValue("600519 平安银行");
      await expect(page.getByText("名单共 0 只")).toBeVisible();
      await page.unroute("**/api/pools_parse");
    }
    let answer = () => {};
    const asked = new Promise<void>((go) => (answer = go));
    await page.route("**/api/pools_parse", async (route) => {
      await asked;
      await route.fulfill({ json: { stocks: [{ code: "600519.SH", name: "贵州茅台" }, { code: "000001.SZ", name: "平安银行" }], unparsed: [] } });
    });
    await add.click();
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(page.getByText("正在识别名单…需要时会先向 BaoStock 读一次证券列表，要几秒钟。")).toBeVisible();
    await expect(add).toBeDisabled();
    await page.getByLabel("股票池名称").fill("我的名单");
    await years(page, 5).click();
    answer();
    await expect(page.getByText("名单共 2 只")).toBeVisible();
    await expect(text).toHaveValue("");
    await expect(page.getByLabel("股票池名称")).toHaveValue("我的名单");
    await nextButton(page).click();
    await expect.poll(async () => (await seen(page)).starts).toEqual([{ kind: "data_build", request: { years: 5, scope: { all: false, indexes: [], stocks: ["600519.SH", "000001.SZ"] }, pool_name: "我的名单" } }]);
  });
});

test("App 首次启动: a build cut short whose record does not read: the years and stocks are to be chosen again, and it can go on", async ({ page }) => {
  await open(page, { folders: UNFINISHED });
  await years(page, 5).click();
  await choose(page, LOST);
  await expect(resumes(page)).toHaveText("上次建库没有做完，但是上次选的年数和股票读不出来，请重新选。行情可能要重新下载。");
  await expect(years(page, 5)).toHaveAttribute("aria-pressed", "true");
  await expect(nextButton(page)).toBeEnabled();
});

test.describe("App 更改位置", () => {
  const location = (page: Page) => page.getByRole("region", { name: "存储位置" });
  const pick = async (page: Page, path: string) => {
    await dialogNext(page, { pick: path });
    await location(page).getByRole("button", { name: "更改位置…" }).click();
    await expect(location(page).getByRole("note", { name: "没有建完" })).toBeVisible();
  };
  const fromData = async (page: Page, setup: Partial<Setup> = {}) => {
    await fakeApp(page, { folders: { ...UNFINISHED, [HOME]: { kind: "app_data", free_bytes: 120 * GB, data_bytes: GB } }, dialog: { pick: null }, need: 3 * GB, data: true, ...setup });
    await page.goto("#/data");
  };

  test("a folder where a build was cut short takes no data and cannot be used yet; 接着建 opens the setup on it, and leaving that changes nothing", async ({ page }) => {
    await fromData(page, { already: 0, there: { [OLD]: { already: 120, need: GB } } });
    await pick(page, OLD);
    const note = location(page).getByRole("note", { name: "没有建完" });
    await expect(note).toHaveText("这里上次建库没有做完，还没有能用的数据。可以接着建，现在的数据不会动。");
    await expect(location(page).getByRole("radio")).toHaveCount(0);
    await note.scrollIntoViewIfNeeded();
    await shot(page, "9-change-to-unfinished", true);
    await location(page).getByRole("button", { name: "取消" }).click();
    await expect(note).toHaveCount(0);
    await pick(page, OLD);
    await location(page).getByRole("link", { name: "接着建" }).click();
    await expect(page.getByLabel("数据文件夹")).toHaveText(OLD);
    await expect(resumes(page)).toHaveText("上次建库没有做完，会接着下载，已经下载的不会重下。");
    await expect(years(page, 1)).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("note", { name: "原来的数据" })).toContainText(HOME);
    await expect(page.getByRole("status", { name: "预计耗时" })).toContainText("；上次已经下载了 120 只股票，不用重下");
    await page.getByRole("link", { name: "回到数据页 ›" }).click();
    await expect(location(page).locator(".loc-path")).toHaveText(HOME);
    const { uses, saves, starts } = await seen(page);
    expect({ uses, saves, starts }).toEqual({ uses: [], saves: [], starts: [] });
    // Gone on with, it is the folder in use, and the build is the one asked for there.
    await pick(page, OLD);
    await location(page).getByRole("link", { name: "接着建" }).click();
    await expect(years(page, 1)).toHaveAttribute("aria-pressed", "true");
    await nextButton(page).click();
    await expect.poll(async () => (await seen(page)).starts).toEqual([{ kind: "data_build", request: { years: 1, scope: LIST, pool_name: "自选" } }]);
    expect((await seen(page)).uses).toEqual([{ path: OLD, empty_ok: true }]);
  });

  test("a folder a build still runs in: it says so, and offers no second one", async ({ page }) => {
    const job = { id: 71, kind: "data_build", home: OLD, state: "running", request: {}, position: null, fraction: 0.4, stage: "start", params: {}, text: "", error: null, data_version: null, data_version_name: null, created_at: "2026-12-14T10:00:00", started_at: "2026-12-14T10:00:01", ended_at: null, seq: 1 };
    await fromData(page, { jobs: [job] });
    await pick(page, OLD);
    await expect(location(page).getByRole("note", { name: "没有建完" })).toHaveText("这里正在首次建库，还没有能用的数据。建好以后再来选它，就能直接改用。");
    await expect(location(page).getByRole("link", { name: "接着建" })).toHaveCount(0);
  });
});

test("inside the app there are no data problems to decide on, whatever its settings say: no card, no count, and they are not asked for", async ({ page }) => {
  await fakeApp(page, { folders: { [HOME]: { kind: "app_data" } }, dialog: { pick: null }, need: null, data: true });
  await page.goto("#/data");
  await expect(page.getByRole("region", { name: "数据状态" })).toContainText("本地最新交易日");
  await expect(page.getByRole("region", { name: "导入时的改动" })).toContainText("条");
  // The number of versions that the Python version keeps: here the settings are those of `wequant serve`.
  await expect.poll(async () => (await seen(page)).http).toContain("settings_show");
  await page.waitForTimeout(300);
  // 版本历史 may lead to what a first build found wrong; there is nothing to decide on there
  await expect(page.getByText("数据问题").filter({ hasNotText: "看数据问题" })).toHaveCount(0);
  expect((await seen(page)).http).not.toContain("data_resolve_list");
});
