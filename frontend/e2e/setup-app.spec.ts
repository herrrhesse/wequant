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
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const GB = 1024 ** 3;
const HOME = "C:\\Users\\u\\WeQuant";
const PYTHON = "C:\\Users\\u\\.wequant";
const INSIDE = "C:\\Users\\u\\AppData\\Roaming\\io.github.herrrhesse.wequant\\data";
const SMALL = "D:\\WeQuant";
const PYTHON_WHY = "这是 Python 版 WeQuant 的数据文件夹，桌面版读不了。请选一个空文件夹重新建库，或者选桌面版用过的数据文件夹。";
const INSIDE_HINT = "这个文件夹在 WeQuant 自己的目录里，卸载时可能被一起删掉，请换一个位置。";

type Check = { kind: string; why?: string | null; free_bytes?: number | null; data_bytes?: number | null; has_dirs?: boolean; unreadable?: { file: string; hint: string }[] };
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
  /** Stocks downloaded before, as the estimate says; its own number when not given. */
  already?: number;
}
interface Seen {
  checks: string[];
  uses: Record<string, unknown>[];
  saves: Record<string, unknown>[];
  dialogs: number;
  http: string[];
}

/** The fake app, before the page's scripts: a first run whose data folder is HOME, not made yet. */
async function fakeApp(page: Page, setup: Setup) {
  await page.addInitScript(
    ({ setup, home }) => {
      localStorage.setItem("wequant.transport", "ipc");
      const seen = { checks: [] as string[], uses: [] as unknown[], saves: [] as unknown[], dialogs: 0, http: [] as string[] };
      const w = window as unknown as Record<string, unknown>;
      w.__wqFake = { setup, seen };
      let status = { home, home_source: "default", has_data: false, needs_setup: true, setup: {} as Record<string, unknown> };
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
          return { home: request.path, previous: status.home };
        },
        data_build_estimate: async (request) => {
          const { need, history, already } = (w.__wqFake as { setup: Setup }).setup;
          return { ...JSON.parse(await http("data_build_estimate", request)), bytes: need, history_bytes: history ?? null, ...(already === undefined ? {} : { already }) };
        },
        jobs_start: () => {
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
  await expect(facts(page)).toHaveText("所在磁盘还有 120.00 GB 可用。这个文件夹还不存在，下一步时会新建。");
  await expect(page.getByRole("status", { name: "预计耗时" })).toBeVisible();
  await expect(page.getByRole("note", { name: "磁盘空间" })).toHaveCount(0);
  await expect(nextButton(page)).toBeEnabled();
  await shot(page, "1-default-folder-missing");
  await page.getByRole("button", { name: /导入自己的数据/ }).click();
  await nextButton(page).click();
  await expect(page.getByRole("list", { name: "步骤" }).locator('[aria-current="step"]')).toContainText("选择文件夹");
  const s = await seen(page);
  expect(s.uses).toEqual([{ path: HOME, empty_ok: true }]);
  expect(s.saves.at(-1)).toMatchObject({ step: "import_folder", source: "import", home: HOME });
  expect(s.http.filter((op) => op.startsWith("fs_"))).toEqual([]);
});

test("App 首次启动: the Python version's data folder cannot be used: the backend's reason, and no 下一步", doesNotNeed("data_build_estimate"), async ({ page }) => {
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
  await expect(estimate).toContainText(/，预计.+；上次已经下载了 120 只股票，当天按同样的年数继续，不用重下$/);
  // The other years are asked about again, now with none.
  await page.evaluate(() => {
    (window as unknown as { __wqFake: { setup: Setup } }).__wqFake.setup.already = 0;
  });
  await page.getByRole("button", { name: "1 年", exact: true }).click();
  await expect(estimate).toContainText("预计");
  await expect(estimate).not.toContainText("已经下载");
});

test("App 首次启动: data with a file that does not read is used all the same: 使用已有的数据 says the backend's words for the file and goes on; the other choices, and data without one, say nothing", doesNotNeed("data_build_estimate"), async ({ page }) => {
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

test("App 首次启动: should the system's folder dialog fail, it says so with 重试, which opens it again; no folder browser in the app", doesNotNeed("data_build_estimate"), async ({ page }) => {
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
