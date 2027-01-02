// The desktop app's updates (src/update/), in the browser with a fake app in place of the real one: an init script
// gives the page window.__TAURI_INTERNALS__ as @tauri-apps/api reaches it, answering update_check,
// update_download and update_install as the test says (window.__wqFake) and sending the download's progress as the wq:update event. The operations still
// go to `wequant serve` over HTTP (the page is on http://127.0.0.1, not the app's own origin); the jobs come from a
// route where a test needs one running. The real commands are src-tauri/src/updates.rs, whose check and install the
// desktop workflow's update test runs.
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";


const NOTES = "修好了回测页的一个问题\n选股页可以按行业筛选";
const RELEASE = { version: "0.2.0", notes: NOTES, date: "2026-12-20T08:00:00Z" };
const FOUND = { ok: { current: "0.1.0", os: "linux", update: RELEASE } };
const LATEST = { ok: { current: "0.1.0", os: "linux", update: null } };
const OFFLINE = { fail: { code: "network", message: "error sending request for url (https://github.com/…/latest.json)" } };
type Answer = typeof FOUND | typeof LATEST | typeof OFFLINE;

interface Fake {
  answer: Answer;
  checks: number;
  downloads: string[];
  installs: string[];
  /** The download goes on until the test clears this. */
  slow: boolean;
  /** Sends the download's progress to the page. */
  progress(payload: object): void;
}

/** The fake app, before the page's scripts; its first answer to update_check. */
async function fakeApp(page: Page, answer: Answer) {
  await page.addInitScript((first) => {
    type Callback = (event: { event: string; id: number; payload: unknown }) => void;
    const callbacks = new Map<number, Callback>();
    const listeners: { event: string; handler: number; id: number }[] = [];
    let next = 1;
    const fake = { answer: first as { ok?: unknown; fail?: unknown }, checks: 0, downloads: [] as string[], installs: [] as string[], slow: false, progress: (_: object) => undefined as void };
    const w = window as unknown as Record<string, unknown>;
    w.__wqFake = fake;
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
    w.__TAURI_INTERNALS__ = {
      transformCallback: (callback: Callback) => {
        const id = next++;
        callbacks.set(id, callback);
        return id;
      },
      unregisterCallback: (id: number) => callbacks.delete(id),
      invoke: async (command: string, args: Record<string, unknown>) => {
        if (command === "update_check") {
          fake.checks += 1;
          if (fake.answer.fail) throw fake.answer.fail;
          return fake.answer.ok;
        }
        if (command === "update_download") {
          const version = args.version as string;
          fake.downloads.push(version);
          fake.progress = (payload) => {
            for (const l of listeners.filter((x) => x.event === "wq:update")) {
              callbacks.get(l.handler)?.({ event: l.event, id: l.id, payload: { version, ...payload } });
            }
          };
          fake.progress({ downloaded: 1024, total: 2048, again: false });
          while (fake.slow) await new Promise((ok) => setTimeout(ok, 50));
          return null;
        }
        if (command === "update_install") {
          fake.installs.push(args.version as string);
          return new Promise(() => undefined); // the app restarts once it is installed
        }
        if (command === "plugin:event|listen") {
          const id = next++;
          listeners.push({ event: args.event as string, handler: args.handler as number, id });
          return id;
        }
        if (command === "plugin:event|unlisten") return null;
        throw `the fake app has no command ${command}`;
      },
    };
  }, answer);
}

const fake = (page: Page) =>
  page.evaluate(() => {
    const { progress: _, ...said } = (window as unknown as { __wqFake: Fake }).__wqFake;
    return said;
  });
const progressNow = (page: Page, payload: { downloaded: number; total: number | null; again: boolean }) =>
  page.evaluate((p) => (window as unknown as { __wqFake: Fake }).__wqFake.progress(p), payload);
const answerNext = (page: Page, answer: Answer) =>
  page.evaluate((a) => {
    (window as unknown as { __wqFake: Fake }).__wqFake.answer = a;
  }, answer);
const slowDownload = (page: Page, slow: boolean) =>
  page.evaluate((s) => {
    (window as unknown as { __wqFake: Fake }).__wqFake.slow = s;
  }, slow);
const bar = (page: Page) => page.getByRole("region", { name: "新版本" });

/** The questions the page asked with window.confirm (the app's message box), each answered as `yes` says then. */
function questions(page: Page) {
  const asked = { said: [] as string[], yes: false };
  page.on("dialog", (d) => {
    asked.said.push(d.message());
    void (asked.yes ? d.accept() : d.dismiss());
  });
  return asked;
}

/** jobs_list with one backtest running, until the returned function ends it. */
async function backtestRunning(page: Page) {
  let running = true;
  const now = new Date().toISOString();
  const job = {
    id: 9001, kind: "backtest", state: "running", request: {}, data_version: null, data_version_name: null, position: null,
    fraction: 0.4, stage: "", params: {}, text: "", eta_seconds: null, error: null, created_at: now, started_at: now, ended_at: null, seq: 3,
  };
  await page.route("**/api/jobs_list", (route) =>
    route.fulfill({ json: { limit: 1, jobs: running ? [job] : [{ ...job, state: "succeeded", fraction: 1, ended_at: now }] } }),
  );
  return () => {
    running = false;
  };
}

test("新版本: at start a newer version shows at the foot of the page with its number and notes; 以后再说 hides it", async ({ page }) => {
  await fakeApp(page, FOUND);
  await page.goto("#/");
  await expect(bar(page)).toContainText("WeQuant 有新版本：0.2.0");
  await expect(bar(page)).toContainText("当前版本 0.1.0");
  await expect(bar(page).getByLabel("更新说明")).toHaveText(NOTES);
  expect((await fake(page)).checks).toBe(1);
  await bar(page).getByRole("button", { name: "以后再说" }).click();
  await expect(bar(page)).toHaveCount(0);
});

test("新版本: a check of its own that fails says nothing; 检查更新 in 关于 answers each time: why it failed, up to date, a newer version", async ({ page }) => {
  await fakeApp(page, OFFLINE);
  await page.goto("#/");
  await expect.poll(async () => (await fake(page)).checks).toBe(1);
  await expect(page.locator(".app-foot")).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("检查失败");
  await page.getByRole("button", { name: /^关于 WeQuant/ }).click();
  const about = page.getByRole("dialog", { name: "关于 WeQuant 微框" });
  const check = about.getByRole("button", { name: "检查更新" });
  await check.click();
  await expect(about.getByRole("alert")).toContainText("检查失败：连不上更新服务器，请检查网络后再试。");
  await expect(about.getByRole("alert")).toContainText("详情：error sending request");
  await answerNext(page, LATEST);
  await check.click();
  await expect(about.getByRole("status")).toHaveText("已是最新版本 0.1.0");
  await expect(about.getByRole("alert")).toHaveCount(0);
  await answerNext(page, FOUND);
  await check.click();
  await expect(about.getByRole("status")).toHaveText("有新版本 0.2.0");
  await expect(about.getByRole("button", { name: "安装 0.2.0…" })).toBeVisible();
  expect((await fake(page)).checks).toBe(4);
  // The version found shows at the foot of the page too, behind the dialog.
  await about.getByRole("button", { name: "关闭" }).last().click();
  await expect(bar(page)).toContainText("WeQuant 有新版本：0.2.0");
});

test("新版本: 安装 downloads first, showing how far it is; it asks once that is done, and yes installs", async ({ page }) => {
  const asked = questions(page);
  asked.yes = true;
  await fakeApp(page, FOUND);
  await page.goto("#/");
  await expect(bar(page)).toBeVisible();
  await slowDownload(page, true);
  await bar(page).getByRole("button", { name: "安装新版本…" }).click();
  await expect(bar(page).getByRole("status")).toHaveText("正在下载 WeQuant 0.2.0：50%下载时可以照常使用；下载好后会先问你，再安装。");
  await progressNow(page, { downloaded: 0, total: null, again: true });
  await expect(bar(page).getByRole("status")).toContainText("刚才的下载地址出了问题，正在换一个地址重新下载 WeQuant 0.2.0…");
  await progressNow(page, { downloaded: 512, total: 2048, again: true });
  await expect(bar(page).getByRole("status")).toContainText("正在换一个地址重新下载 WeQuant 0.2.0：25%");
  expect(asked.said).toEqual([]);
  expect((await fake(page)).installs).toEqual([]);
  await slowDownload(page, false);
  await expect(bar(page).getByRole("status")).toHaveText("正在安装 WeQuant 0.2.0，装好后会自动重新打开。");
  expect(asked.said).toHaveLength(1);
  expect((await fake(page)).downloads).toEqual(["0.2.0"]);
  expect((await fake(page)).installs).toEqual(["0.2.0"]);
});

test("新版本: installing asks first; no installs nothing", async ({ page }) => {
  const asked = questions(page);
  await fakeApp(page, FOUND);
  await page.goto("#/");
  await bar(page).getByRole("button", { name: "安装新版本…" }).click();
  await expect.poll(() => asked.said).toEqual(["WeQuant 0.2.0 已经下载好。现在安装吗？\n\n安装时 WeQuant 会关闭，装好后自动重新打开。系统可能会要求输入你的登录密码。"]);
  await expect(bar(page).getByRole("button", { name: "安装新版本…" })).toBeVisible();
  expect((await fake(page)).installs).toEqual([]);
});

test("新版本: while a job runs nothing is installed or asked; once it has ended the page asks again, and yes installs", async ({ page }) => {
  const asked = questions(page);
  const end = await backtestRunning(page);
  await fakeApp(page, FOUND);
  await page.goto("#/");
  await bar(page).getByRole("button", { name: "安装新版本…" }).click();
  await expect(bar(page).getByRole("status")).toHaveText("新版本已经下载好。有 1 个后台任务在运行（回测），等它们结束后再安装，安装前会先问你。");
  await expect(bar(page).getByRole("button", { name: "不等了" })).toBeVisible();
  await page.waitForTimeout(6000); // longer than one look at the jobs (every 5 s)
  expect(asked.said).toEqual([]);
  expect((await fake(page)).installs).toEqual([]);
  asked.yes = true;
  end();
  await expect.poll(() => asked.said, { timeout: 15_000 }).toEqual([
    "后台任务已经结束。现在安装 WeQuant 0.2.0 吗？\n\n安装时 WeQuant 会关闭，装好后自动重新打开。系统可能会要求输入你的登录密码。",
  ]);
  await expect.poll(async () => (await fake(page)).installs).toEqual(["0.2.0"]);
  expect((await fake(page)).downloads).toEqual(["0.2.0"]);
});

test.describe("jobs that cannot be listed", () => {
  // The failures are on purpose; Chrome logs each.
  test.use({ allowConsole: [/status of (422|500)/] });

  test("新版本: whether a job runs is then not known, whatever the failure: nothing is asked or installed, and it says so", async ({ page }) => {
    const asked = questions(page);
    asked.yes = true;
    let code = "not_ported";
    await page.route("**/api/jobs_list", (route) => {
      const detail = [{ code, message: "failed on purpose in the test", loc: [], path: null, position: null, hint: null }];
      return route.fulfill({ status: code === "internal" ? 500 : 422, json: { name: code === "internal" ? "INTERNAL" : "USAGE", exit: 2, message: "failed on purpose in the test", detail, complete: true } });
    });
    await fakeApp(page, FOUND);
    for (code of ["not_ported", "internal"]) {
      await page.goto("#/");
      await page.reload();
      await bar(page).getByRole("button", { name: "安装新版本…" }).click();
      await expect(bar(page).getByRole("alert"), code).toContainText("没能确认有没有后台任务在运行，为了不打断任务没有安装。");
      expect(asked.said, code).toEqual([]);
      expect((await fake(page)).installs, code).toEqual([]);
    }
  });
});

test("新版本: 不等了 stops waiting for the job: nothing is asked when it ends", async ({ page }) => {
  const asked = questions(page);
  const end = await backtestRunning(page);
  await fakeApp(page, FOUND);
  await page.goto("#/");
  await bar(page).getByRole("button", { name: "安装新版本…" }).click();
  await bar(page).getByRole("button", { name: "不等了" }).click();
  await expect(bar(page).getByRole("button", { name: "安装新版本…" })).toBeVisible();
  end();
  await page.waitForTimeout(6000);
  expect(asked.said).toEqual([]);
  expect((await fake(page)).installs).toEqual([]);
});

test("新版本: while the app stays open it checks again a day after the last check (a clock the test moves)", async ({ page }) => {
  await page.clock.install();
  await fakeApp(page, LATEST);
  await page.goto("#/");
  await expect.poll(async () => (await fake(page)).checks).toBe(1);
  await answerNext(page, FOUND);
  await page.clock.fastForward("23:00:00");
  expect((await fake(page)).checks).toBe(1);
  await expect(bar(page)).toHaveCount(0);
  await page.clock.fastForward("01:00:00");
  await expect.poll(async () => (await fake(page)).checks).toBe(2);
  await expect(bar(page)).toContainText("WeQuant 有新版本：0.2.0");
});
