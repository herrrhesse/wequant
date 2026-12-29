// 更改位置 in the desktop app, done for real (WQ_BACKEND=rust only): the data page starts it and wq-service copies the
// files, checks them and uses them at the new place. Each test has an App of its own with a copy of the demo data;
// where one is to be stopped halfway, the user's own big file in there gives it the time. relocation.spec.ts poses what
// is not brought about here.
import type { Page } from "@playwright/test";
import { createHash, randomBytes } from "node:crypto";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { asApp } from "./asApp";
import { expect, rust, test as base } from "./fixtures";
import { openApp, ownFolder, standIn } from "./ownApp";

/** Another disk than the tests' own, there on Linux: moving to it copies every file. */
const OTHER_DISK = "/dev/shm";
const otherDisk = () => existsSync(OTHER_DISK) && statSync(OTHER_DISK).dev !== statSync(process.env.WQ_E2E_SCRATCH ?? "").dev;
/** The user's own file in there. It is the last one to be copied. */
const OWN_FILE = join("我的备份", "备份.bin");
const BIG = 96 * 1024 ** 2;

interface Moving {
  /** Where the data is at first, and a folder that is not there yet. */
  data: string;
  to: string;
  /** Opens the App, once more after it was closed, on its data page. */
  open: () => Promise<Awaited<ReturnType<typeof openApp>>>;
  /** Chooses the folder in the dialog, then how the data goes there. */
  start: (to: string, how: "复制过去，旧位置保留" | "移过去") => Promise<void>;
}
const test = base.extend<{ big: boolean; moving: Moving }>({
  big: [false, { option: true }],
  moving: async ({ page, big }, use, info) => {
    const own = ownFolder(`relocate-${info.testId}`);
    const data = join(own, "data");
    cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
    mkdirSync(join(data, "我的备份"));
    writeFileSync(join(data, OWN_FILE), randomBytes(big ? BIG : 1000));
    const market = await standIn(process.env.WQ_RUST_APP_FRESH ?? "", "--days", "2");
    const opened: Awaited<ReturnType<typeof openApp>>[] = [];
    let pick = "";
    await asApp(page, () => pick);
    await use({
      data,
      to: join(own, "新位置", "WeQuant"),
      open: async () => {
        const app = await openApp(own, { home: opened.length ? undefined : data, source: market.address });
        opened.push(app);
        await page.goto(`${app.url}#/data`);
        return app;
      },
      start: async (to, how) => {
        pick = to;
        await card(page).getByRole("button", { name: "更改位置…" }).click();
        await card(page).getByRole("radio", { name: how }).check();
        await card(page).getByRole("button", { name: /^开始(复制|移动)$/ }).click();
      },
    });
    await page.goto("about:blank"); // which would ask on
    for (const app of opened) await app.close();
    await market.end();
    if (info.status === info.expectedStatus) rmSync(own, { recursive: true, force: true }); // up to 200 MB
  },
});

test.skip(!rust, "the App's own data folder, against the Rust version only (WQ_BACKEND=rust)");
// What the data page asks that is not ported yet: Chrome logs its 422.
test.use({ allowConsole: [/status of 422/] });
test.setTimeout(120_000);

const card = (page: Page) => page.getByRole("region", { name: "存储位置" });
const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const where = (page: Page) => card(page).locator(".loc-path");
const said = (page: Page) => card(page).getByRole("status").filter({ hasText: "所有页面已经改用这里的数据" });
const SOON = { timeout: 60_000 };

/** Every file of a folder and what is in it, as one hash each; not the locks, which whoever reads it leaves there. */
const contents = (folder: string) =>
  Object.fromEntries(
    readdirSync(folder, { recursive: true, withFileTypes: true })
      .filter((f) => f.isFile() && !f.name.endsWith(".lock"))
      .map((f) => join(f.parentPath, f.name))
      .sort()
      .map((path) => [path.slice(folder.length + 1), createHash("sha256").update(readFileSync(path)).digest("hex")]),
  );


test("copied: every page has the data at the new place, the old one stays as it was, and an update then saves at the new one", async ({ page, moving: { data, to, open, start } }) => {
  const before = contents(data);
  await open();
  await start(to, "复制过去，旧位置保留");
  await expect(said(page)).toContainText(`数据已复制到 ${to}（${Object.keys(before).length} 个文件，`, SOON);
  await expect(said(page)).toContainText(`旧位置 ${data} 没有动过，约占 `);
  await expect(where(page)).toHaveText(to);
  expect(contents(to)).toEqual(before);
  await page.reload();
  await expect(where(page)).toHaveText(to);
  await bar(page).getByRole("button", { name: "更新到今天" }).click();
  await expect(bar(page)).toContainText("更新完成：新增 2 个交易日", SOON);
  expect(contents(data)).toEqual(before);
  expect(contents(to)).not.toEqual(before);
});

test("data that do not open are copied as they are: the same at the new place, and not open there either", async ({ page, moving: { data, to, open, start } }) => {
  const [version] = readdirSync(join(data, "versions")).filter((name) => name.endsWith(".json"));
  writeFileSync(join(data, "versions", version!), "{ 坏了");
  const before = contents(data);
  await open();
  await expect(bar(page).getByRole("alert")).toContainText("数据打不开");
  await start(to, "复制过去，旧位置保留");
  await expect(said(page)).toContainText(`数据已复制到 ${to}`, SOON);
  await expect(where(page)).toHaveText(to);
  expect(contents(to)).toEqual(before);
  expect(contents(data)).toEqual(before);
  await page.reload();
  await expect(where(page)).toHaveText(to);
  await expect(bar(page).getByRole("alert")).toContainText("数据打不开");
});

test("moved on the same disk: the data is at the new place, and nothing at the old one", async ({ page, moving: { data, to, open, start } }) => {
  const before = contents(data);
  const first = await open();
  await start(to, "移过去");
  await expect(said(page)).toHaveText(`数据已移动到 ${to}，所有页面已经改用这里的数据。`, SOON);
  await expect(where(page)).toHaveText(to);
  expect(contents(to)).toEqual(before);
  expect(existsSync(data)).toBe(false);
  // Opened again, the App finds it there.
  await page.goto("about:blank");
  await first.close();
  await open();
  await expect(where(page)).toHaveText(to);
  await expect(bar(page)).toContainText("本地最新交易日");
});

test("moved to another disk, with a file that the system does not let go: the data is at the new place, and the file is told of on every page until 知道了", async ({ page, moving: { data, open, start } }) => {
  test.skip(!otherDisk() || process.getuid?.() === 0, "needs another disk, and a user whom the system can refuse to delete a file");
  const kept = join(data, "我的备份");
  const other = mkdtempSync(join(OTHER_DISK, "wequant-e2e-"));
  const to = join(other, "WeQuant");
  try {
    const before = contents(data);
    await open();
    const half = join(kept, ".wequant-12.3.tmp"); // what a program that ended while it saved leaves: not copied
    writeFileSync(half, "存到一");
    chmodSync(kept, 0o555);
    await start(to, "移过去");
    await expect(said(page)).toContainText(`数据已移动到 ${to}（${Object.keys(before).length} 个文件，`, SOON);
    await expect(said(page).locator("summary")).toHaveText(["旧位置可能还有 1 个文件，新位置里都有一样的，可以放心删掉", "旧位置可能还有 1 个文件，是没有存完的临时文件，可以放心删掉"]);
    await expect(said(page).locator(".left-files .path")).toHaveText([join(kept, "备份.bin"), half]);
    expect(contents(to)).toEqual(before);
    expect(Object.keys(contents(data)).sort()).toEqual([join("我的备份", ".wequant-12.3.tmp"), join("我的备份", "备份.bin")]);
    await page.goto(`${new URL(page.url()).origin}/#/`);
    const notice = page.getByRole("region", { name: "旧位置还有文件" });
    await expect(notice).toContainText(`旧位置 ${data} 可能还有 2 个文件。`);
    await page.goto(`${new URL(page.url()).origin}/#/data`);
    await card(page).getByRole("button", { name: "知道了" }).click();
    await expect(card(page)).not.toContainText("旧位置可能还有");
    await page.goto(`${new URL(page.url()).origin}/#/`);
    await expect(bar(page)).toContainText("本地最新交易日");
    await expect(notice).toHaveCount(0);
  } finally {
    if (existsSync(kept)) chmodSync(kept, 0o755);
    rmSync(other, { recursive: true, force: true });
  }
});

test.describe("halfway", () => {
  test.use({ big: true });
  test.skip(process.platform === "win32", "wq cannot be made to stand still there");

  /** Starts a copy that the page shows, and has wq stand still once a quarter of the big file is there. */
  const halfway = async (page: Page, app: Awaited<ReturnType<Moving["open"]>>, { to, start }: Moving) => {
    const there = () => statSync(join(to, OWN_FILE), { throwIfNoEntry: false })?.size ?? 0;
    const still = app.slow(there, BIG / 4);
    await start(to, "复制过去，旧位置保留");
    await expect(card(page).getByRole("status", { name: "正在复制数据" })).toContainText(/已复制 \d+\/\d+ MB/, SOON);
    await still;
    expect(there()).toBeLessThan(BIG);
  };

  test("cancelled: the data is where it was, and nothing at the new place", async ({ page, moving }) => {
    const { data, to, open } = moving;
    const before = contents(data);
    const app = await open();
    await halfway(page, app, moving);
    await card(page).getByRole("button", { name: "取消" }).click();
    void app.slow();
    await expect(card(page).getByRole("status").filter({ hasText: "已取消" })).toHaveText(`已取消，数据仍在 ${data}，没有动过。`, SOON);
    await expect(where(page)).toHaveText(data);
    expect(contents(data)).toEqual(before);
    expect(existsSync(to)).toBe(false);
  });

  for (const how of ["closed", "cut off"] as const)
    test(`the App ${how}: opened again, the data is where it was; 接着做 goes on with what was copied`, async ({ page, moving }) => {
      const { data, to, open } = moving;
      const before = contents(data);
      const first = await open();
      await halfway(page, first, moving);
      await page.goto("about:blank");
      await (how === "closed" ? first.close() : first.kill());
      expect(existsSync(to)).toBe(true);
      await open();
      await expect(where(page)).toHaveText(data);
      const cut = card(page).getByRole("note", { name: "上次没有做完" });
      await expect(cut).toContainText(`上次复制没有做完，数据仍在 ${data}。已经复制到 ${to} 的还留着，约 `);
      await cut.getByRole("button", { name: "接着做" }).click();
      await expect(said(page)).toContainText(`数据已复制到 ${to}`, SOON);
      await expect(cut).toHaveCount(0);
      await expect(where(page)).toHaveText(to);
      expect(contents(to)).toEqual(before);
      expect(contents(data)).toEqual(before);
    });
});
