// 更新到今天 in the desktop app, done for real (WQ_BACKEND=rust only): the page starts the update, wq-service runs it as
// a job, and `wq fake-baostock` on this computer stands in for BaoStock, with a made-up market that trades on for two
// days after the data's last one. Each test has an App of its own: a copy of the demo data as it was exported, a
// settings file (the jobs' records are beside it) and a bridge. jobs-home.spec.ts replays the answers that this market
// never brings about: rows that do not pass the checks, new index members whose history is not finished.
import type { Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { cpSync, mkdirSync } from "node:fs";
import { createServer, type AddressInfo } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { bridge } from "../scripts/wq-bridge.mjs";
import { expect, rust, test as base } from "./fixtures";

const env = (name: string) => process.env[name] ?? "";

/** The stand-in for BaoStock that goes on from a data folder: its address, and how to end it. */
async function standIn(data: string) {
  const child = spawn(env("WQ_RUST_WQ"), ["fake-baostock", data, "--days", "2"], { stdio: ["pipe", "pipe", "inherit"] });
  const ended = new Promise((done) => child.once("close", done));
  const address = await new Promise<string>((ok, fail) => {
    createInterface({ input: child.stdout }).once("line", ok);
    child.once("close", (code) => fail(new Error(`wq fake-baostock ended (${code})`)));
  });
  return {
    address,
    end: () => {
      child.stdin.end();
      return ended;
    },
  };
}

interface App {
  url: string;
  /** Ends the stand-in: BaoStock cannot be reached any more. */
  cutOff: () => Promise<unknown>;
  /** The same App opened a second time: where it is. */
  second: () => Promise<string>;
}
/** source: whether this wq is told of the stand-in; without, it has no BaoStock at all. */
const test = base.extend<{ source: boolean; app: App }>({
  source: [true, { option: true }],
  app: async ({ source }, use, info) => {
    const own = join(env("WQ_E2E_SCRATCH"), `update-${info.testId}`);
    const data = join(own, "data");
    mkdirSync(own, { recursive: true });
    cpSync(env("WQ_RUST_APP_FRESH"), data, { recursive: true });
    const market = await standIn(data);
    const servers: ReturnType<typeof bridge>[] = [];
    const open = async () => {
      const free = createServer().listen(0, "127.0.0.1");
      await new Promise((ok) => free.once("listening", ok));
      const { port } = free.address() as AddressInfo; // the bridge names it in the hosts it answers
      await new Promise((ok) => free.close(ok));
      const extra = ["--settings", join(own, "settings.json"), ...(source ? ["--baostock", market.address] : [])];
      const server = bridge({ wq: env("WQ_RUST_WQ"), home: data, dist: resolve("dist"), port, extra }).listen(port, "127.0.0.1");
      servers.push(server);
      await new Promise((ok) => server.once("listening", ok));
      return `http://127.0.0.1:${port}/`;
    };
    await use({ url: await open(), cutOff: market.end, second: open });
    for (const server of servers) {
      server.close();
      server.closeAllConnections();
    }
    await market.end();
  },
  baseURL: async ({ app }, use) => use(app.url),
});

test.skip(!rust, "the App's own update, against the Rust version only (WQ_BACKEND=rust)");
// What the data page asks that is not ported yet, and a job another App refuses: Chrome logs their 422.
test.use({ allowConsole: [/status of 422/] });

const bar = (page: Page) => page.getByRole("region", { name: "数据状态" });
const button = (page: Page) => page.getByRole("button", { name: "更新到今天" });
const going = (page: Page) => page.getByRole("status", { name: "正在更新" });
const statusOf = async (page: Page) => (await (await page.request.post("api/data_status", { data: {} })).json()) as { last_trade_date: string; data_version_name: string };

test("the days BaoStock has after the data's last one: the page says how many came, and shows the new version from then on", async ({ page }) => {
  const before = await statusOf(page);
  await page.goto("#/data");
  await expect(bar(page)).toContainText(before.last_trade_date);
  await button(page).click();
  await expect(bar(page)).toContainText(/更新完成：新增 2 个交易日，数据到 \d{4}-\d\d-\d\d/);
  const now = await statusOf(page);
  expect(now.last_trade_date > before.last_trade_date).toBe(true);
  await expect(bar(page).getByText(`更新完成：新增 2 个交易日，数据到 ${now.last_trade_date}`, { exact: true })).toBeVisible();
  await expect(bar(page)).toContainText(`版本 ${now.data_version_name}`);
  await expect(bar(page).getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "版本历史" })).toContainText(now.data_version_name);
  await expect(button(page)).toHaveCount(0); // nothing is due
  await page.reload();
  await expect(bar(page)).toContainText(`版本 ${now.data_version_name}`);
  await expect(button(page)).toHaveCount(0);
});

test("BaoStock cannot be reached: the update can be cancelled while it tries, else it fails and says why; the data stays and it can be started again", async ({ page, app }) => {
  const before = await statusOf(page);
  await app.cutOff();
  await page.goto("#/");
  await button(page).click();
  await expect(going(page)).toBeVisible();
  await bar(page).getByRole("button", { name: "取消" }).click();
  await expect(going(page)).toHaveCount(0);
  await expect(bar(page)).not.toContainText("更新失败");
  await button(page).click();
  await expect(going(page)).toBeVisible();
  const last = bar(page).getByRole("status", { name: "上次更新" });
  await expect(last).toContainText("更新失败", { timeout: 40_000 });
  await last.getByText("查看原因").click();
  await expect(page.getByText("连不上 BaoStock，已下载的保留，请检查网络后继续")).toBeVisible();
  await expect(button(page)).toBeEnabled();
  expect(await statusOf(page)).toEqual(before);
});

test("the App opened a second time: no update starts there while the first one's goes on, and it says who has it", async ({ page, context, app }) => {
  const other = await context.newPage();
  await other.goto(await app.second());
  await expect(button(other)).toBeEnabled();
  await app.cutOff(); // the update then tries for some seconds
  await page.goto("#/");
  await button(page).click();
  await expect(going(page)).toBeVisible();
  await button(other).click();
  await expect(bar(other).getByRole("alert").locator("strong")).toHaveText("没有开始");
  await expect(bar(other).getByRole("alert")).toContainText("另一个 WeQuant 正在运行后台任务");
  await expect(going(other)).toHaveCount(0);
});

test.describe("a build that never connects", () => {
  test.use({ source: false });

  test("the update fails at once and says that this build does not download", async ({ page }) => {
    await page.goto("#/");
    await button(page).click();
    const last = bar(page).getByRole("status", { name: "上次更新" });
    await expect(last).toContainText("更新失败");
    await last.getByText("查看原因").click();
    await expect(page.getByText("这是开发版，不连接 BaoStock，没法下载数据；数据库没有改动")).toBeVisible();
  });
});
