// The desktop app's first-run folder step against wq-service's own setup_status, setup_save, folder_check and
// data_use_home (WQ_BACKEND=rust only; e2e/setup-app.spec.ts shows the step's every case with a scripted backend). A
// fake app in the browser turns the IPC transport on and sends every operation to the first-run bridge (no data root
// named, so wq finds it as the App does: WeQuant in the sandbox's home folder, then the one the settings file names),
// its answer handed on as the app's op hands it (src-tauri/src/ops.rs): a result as the raw bytes of its JSON text, an
// ErrorBody as its JSON text; only the system's folder dialog is faked, returning the folder the test chose. The
// folders are real ones in the sandbox scripts/e2e.mjs makes: the Python demo home, its export to the App format, one
// of the fake App's own folders (--protected), and the default folder, not made yet. Each test starts with no settings
// and no default folder.
import type { Page } from "@playwright/test";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { delimiter, join } from "node:path";
import { expect, rust, test } from "./fixtures";
import { refusal } from "./replayJobs";

test.skip(!rust, "the App's own operations as wq-service answers them: against the Rust version only (WQ_BACKEND=rust)");

const env = (name: string) => process.env[name] ?? "";
const settings = () => env("WQ_RUST_SETTINGS_EMPTY");
const defaultFolder = () => join(env("WQ_RUST_USER_HOME"), "WeQuant");
const saved = () => JSON.parse(readFileSync(settings(), "utf8")) as { home?: string };

// A folder refused, and what the rest of the setup asks that is not ported yet: Chrome logs their 422.
test.use({ baseURL: env("WQ_EMPTY_URL") || undefined, allowConsole: [/status of 422/] });

test.beforeEach(() => {
  rmSync(settings(), { force: true });
  rmSync(defaultFolder(), { recursive: true, force: true });
});

/** The fake app, before the page's scripts: every operation to the bridge, the folder dialog as the test says. */
async function app(page: Page) {
  await page.addInitScript(() => {
    localStorage.setItem("wequant.transport", "ipc");
    const w = window as unknown as Record<string, unknown>;
    const fake = { pick: null as string | null };
    w.__wqFake = fake;
    let token: Promise<string> | null = null;
    const http = async (name: string, request: unknown) => {
      token ??= fetch("/api/token").then((r) => r.json()).then((t: { token: string }) => t.token);
      const r = await fetch(`/api/${name}`, {
        method: "POST",
        headers: { "content-type": "application/json", "X-WeQuant-Token": await token },
        body: JSON.stringify(request),
      });
      const text = await r.text();
      if (!r.ok) throw text;
      return new TextEncoder().encode(text).buffer;
    };
    w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
    let next = 1;
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => next++,
      unregisterCallback: () => undefined,
      invoke: async (command: string, args: Record<string, unknown>) => {
        if (command === "op") return http(args.name as string, args.request ?? {});
        if (command === "plugin:dialog|open") return fake.pick;
        if (command === "update_check") return { current: "0.1.0", os: "linux", update: null };
        if (command === "plugin:event|listen") return next++;
        if (command === "plugin:event|unlisten") return null;
        throw `the fake app has no command ${command}`;
      },
    };
  });
  await page.goto("#/");
  await expect(page.getByRole("heading", { name: "先把本地数据准备好" })).toBeVisible();
}

const facts = (page: Page) => page.getByLabel("文件夹情况");
const blocked = (page: Page) => page.getByRole("note", { name: "不能继续的原因" });
const nextButton = (page: Page) => page.getByRole("button", { name: "下一步" });

async function choose(page: Page, path: string) {
  await page.evaluate((p) => {
    (window as unknown as { __wqFake: { pick: string | null } }).__wqFake.pick = p;
  }, path);
  await page.getByRole("button", { name: "浏览…" }).click();
  await expect(page.getByLabel("数据文件夹")).toHaveText(path);
}

test("App 首次启动 on wq-service: the default folder in the home folder, not made yet; 下一步 makes it and the settings remember it", async ({ page }) => {
  await app(page);
  await expect(page.getByLabel("数据文件夹")).toHaveText(defaultFolder());
  await expect(facts(page)).toContainText("这个文件夹还不存在，下一步时会新建。");
  // The build is not what is tested here (build-rust.spec.ts).
  await page.route("**/api/jobs_start", (r) => r.fulfill({ status: 422, json: refusal(2, "USAGE", "refused", "这条测试不建库。") }));
  await nextButton(page).click();
  await expect(page.getByRole("alert")).toContainText("这条测试不建库。");
  expect(existsSync(defaultFolder())).toBe(true);
  expect(saved().home).toBe(defaultFolder());
});

test("App 首次启动 on wq-service: the Python version's data folder is refused with the backend's reason; no 下一步, nothing saved", async ({ page }) => {
  await app(page);
  await choose(page, env("WQ_DEMO_HOME"));
  await expect(blocked(page)).toContainText("Python 版");
  await expect(nextButton(page)).toBeDisabled();
  expect(existsSync(settings()) ? saved().home : undefined).toBeUndefined();
});

test("App 首次启动 on wq-service: a folder inside one of the App's own (--protected) is refused with what to do; the default folder then goes on", async ({ page }) => {
  const inside = join(env("WQ_RUST_PROTECTED").split(delimiter)[0]!, "data");
  mkdirSync(inside, { recursive: true });
  await app(page);
  await choose(page, inside);
  // The backend's hint when it gives one, else the refusal's code in the labels' words.
  const why = await page.evaluate(async (path) => {
    const app = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__;
    try {
      await app.invoke("op", { name: "folder_check", request: { path } });
      return null;
    } catch (e) {
      return (JSON.parse(e as string) as { detail?: { code: string; hint?: string | null }[] }).detail?.[0] ?? null;
    }
  }, inside);
  expect(why?.code).toBe("inside_app_folder");
  const refused = page.getByRole("alert").filter({ hasText: why?.hint || "在程序自己的目录里" });
  await expect(refused).toBeVisible();
  await expect(nextButton(page)).toBeDisabled();
  await choose(page, defaultFolder());
  await expect(refused).toHaveCount(0);
  await expect(nextButton(page)).toBeEnabled();
});

test("App 首次启动 on wq-service: the App's own data is recognised; 使用这份数据 switches to it and the settings remember it", async ({ page }) => {
  await app(page);
  await page.getByRole("button", { name: /使用已有的数据/ }).click();
  await choose(page, env("WQ_RUST_APP_HOME"));
  await expect(facts(page)).toContainText("这里已经有一份 WeQuant 数据");
  await expect(blocked(page)).toHaveCount(0);
  await page.getByRole("button", { name: "使用这份数据" }).click();
  await expect.poll(() => (existsSync(settings()) ? saved().home : undefined)).toBe(env("WQ_RUST_APP_HOME"));
});

test("App 首次启动 on wq-service: the App's own data with a trading calendar that does not read: said in the backend's words, and used all the same", async ({ page }) => {
  const file = join(env("WQ_RUST_APP_HOME"), "trading_days.json");
  const kept = existsSync(file) ? readFileSync(file) : null;
  try {
    writeFileSync(file, '{"days": [');
    await app(page);
    await page.getByRole("button", { name: /使用已有的数据/ }).click();
    await choose(page, env("WQ_RUST_APP_HOME"));
    await expect(page.getByRole("note", { name: "读不出来的文件" })).toContainText("交易日历（trading_days.json）读不出来");
    await expect(blocked(page)).toHaveCount(0);
    await page.getByRole("button", { name: "使用这份数据" }).click();
    await expect.poll(() => (existsSync(settings()) ? saved().home : undefined)).toBe(env("WQ_RUST_APP_HOME"));
  } finally {
    if (kept) writeFileSync(file, kept);
    else rmSync(file, { force: true });
  }
});

test("App 首次启动 on wq-service: its estimate of the build and of the earlier history is what the disk's room is compared with", async ({ page }) => {
  // The disk is as it is, so its free space is given here: room for the build, and none for the history after it.
  const estimates = new Map<number, { bytes: number; history_bytes: number }>();
  page.on("response", async (r) => {
    if (r.url().endsWith("/api/data_build_estimate") && r.ok()) {
      const e = (await r.json()) as { years: number; scope: { indexes: string[] }; bytes: number; history_bytes: number };
      if (e.scope.indexes.length === 2) estimates.set(e.years, e);
    }
  });
  const MB = 1024 ** 2;
  await page.route("**/api/folder_check", async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...((await res.json()) as object), free_bytes: 400 * MB } });
  });
  await app(page);
  const warning = page.getByRole("note", { name: "磁盘空间" });
  await expect(facts(page)).toContainText("400.0 MB 可用");
  await expect(warning).toContainText("建库加上补齐更早的历史预计要占约");
  await expect(warning).toContainText("或者先不补更早的历史。");
  const { bytes, history_bytes } = estimates.get(3)!;
  expect(bytes).toBeLessThan(400 * MB);
  expect(bytes + history_bytes).toBeGreaterThan(400 * MB);
  const said = /预计要占约 ([\d.]+) (MB|GB)，/.exec((await warning.textContent())!)!;
  const shown = Number(said[1]) * (said[2] === "GB" ? 1024 : 1) * MB;
  expect(Math.abs(shown / (bytes + history_bytes) - 1)).toBeLessThan(0.01);
  await page.getByRole("checkbox", { name: /^建好后在后台补齐到/ }).uncheck();
  await expect(warning).toHaveCount(0);
});
