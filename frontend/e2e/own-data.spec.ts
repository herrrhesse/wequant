// The user's own daily bars in the App, done for real: files chosen in the system's window (the test's), checked,
// imported by wq-service, then picks and a backtest from them. Nothing here asks BaoStock.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { asApp } from "./asApp";
import { asPython } from "./backend";
import { expect, test as base } from "./fixtures";
import { openApp, ownFolder } from "./ownApp";

const [STOCKS, DAYS] = [30, 320];
/** Weekdays from 2024-01-02 on. */
const days = Array.from({ length: DAYS * 2 }, (_, i) => new Date(Date.UTC(2024, 0, 2 + i)))
  .filter((d) => d.getUTCDay() % 6 !== 0)
  .slice(0, DAYS)
  .map((d) => d.toISOString().slice(0, 10));
const code = (i: number) => (i % 2 ? `${600000 + i}.SH` : `${String(i + 1).padStart(6, "0")}.SZ`);
/** A stock's close: each goes up and down in its own time. */
const close = (i: number, day: number) => Number((10 + i / 3 + 2 * Math.sin((day + i * 9) / 25)).toFixed(2));
const HEAD = "code,date,open,high,low,close,volume,amount,factor,st";
const bars = (from: number, to: number) => {
  const rows = [HEAD];
  for (let day = from; day < to; day++)
    for (let i = 0; i < STOCKS; i++) {
      const [last, now] = [close(i, Math.max(0, day - 1)), close(i, day)];
      rows.push([code(i), days[day], last, Math.max(last, now), Math.min(last, now), now, 1_000_000, Math.round(1_000_000 * ((last + now) / 2)), 1, 0].join(","));
    }
  return rows;
};

const test = base.extend<{ own: { url: string; home: string; file: (name: string, rows: string[]) => string } }>({
  own: async ({ page }, use, info) => {
    const own = ownFolder(`own-data-${info.workerIndex}-${info.testId}`);
    const home = join(own, "data");
    mkdirSync(home);
    const { url, close } = await openApp(own, { home, source: null });
    await use({
      url,
      home,
      file: (name, rows) => {
        // 自备 in GBK, as Excel in Chinese writes a CSV file: the only words of these files that are not ASCII.
        const text = `${rows.join("\r\n")}\r\n`.replaceAll("自备", "\xd7\xd4\xb1\xb8");
        writeFileSync(join(own, name), text, "latin1");
        return join(own, name);
      },
    });
    await page.goto("about:blank"); // or it would go on asking an App that is gone
    await close();
    rmSync(own, { recursive: true, force: true });
  },
});

test("own files are checked, imported and used: picks and a backtest from them", async ({ page, own }) => {
  const second = bars(200, DAYS);
  second.push(`${code(0)},2025-01-02,abc,1,1,1,1,1,1,0`);
  const files = [own.file("日线一.csv", bars(0, 200)), own.file("日线二.csv", second), own.file("股票列表.csv", ["code,name,list_date,delist_date", ...Array.from({ length: STOCKS }, (_, i) => `${code(i)},自备${i + 1},2010-01-04,`)])];
  await asApp(page, () => files);
  await page.goto(`${own.url}#/`);
  await page.getByRole("button", { name: /^导入自己的数据/ }).click();
  await page.getByRole("button", { name: "下一步" }).click();
  await page.getByRole("button", { name: "选择文件…" }).click();
  await expect(page.getByRole("status", { name: "选好的文件" })).toHaveText("选好了：日线一.csv、日线二.csv、股票列表.csv");
  await page.getByRole("button", { name: "检查这些数据" }).click();
  const found = page.getByLabel("检查结果", { exact: true });
  await expect(found).toContainText(`${STOCKS} 只股票，${DAYS} 个交易日，`);
  await expect(found).toContainText(`${days[0]} 至 ${days[DAYS - 1]}`);
  await expect(found).toContainText("读不出来的行 1 行，不导入");
  await expect(found).toContainText(/日线二\.csv 第 3602 行 open=abc/);
  await expect(found.getByRole("table", { name: "读到的文件" }).locator("tbody tr")).toHaveText([/^日线一\.csv日线6,000$/, /^日线二\.csv日线3,601$/, /^股票列表\.csv股票列表30$/]);
  await expect(page.getByRole("note", { name: "用这份数据时要知道的" })).toContainText("指数");
  await page.getByRole("button", { name: "开始导入" }).click();
  await expect(page.getByRole("status").filter({ hasText: "导入完成" })).toContainText(`${STOCKS} 只股票、${DAYS} 个交易日（${days[0]} 至 ${days[DAYS - 1]}）`, { timeout: 60_000 });
  await page.getByRole("button", { name: "下一步" }).click();
  await page.getByRole("button", { name: /^模板：/ }).first().click();
  await expect(page.locator(".strat-aside .pv-status")).toHaveText(/已更新/);
  await expect(page.locator(".strat-aside")).toContainText(/自备\d+/);
  await page.getByRole("button", { name: "保存", exact: true }).click();
  await expect(page).toHaveURL(/id=/);
  await page.getByRole("link", { name: "回测", exact: true }).last().click();
  // No index quotes in the files: no benchmark unless there is one to pick.
  await expect(page.getByLabel("基准")).toHaveValue("");
  await expect(page.getByLabel("基准").getByRole("option", { name: "沪深 300（没有行情）" })).toBeDisabled();
  await page.getByRole("button", { name: "开始回测" }).click();
  await expect(page.getByRole("region", { name: "回测结果" })).toContainText(`${days[0]} 至 ${days[DAYS - 1]}`, { timeout: 60_000 });
  // Nothing earlier can be joined to the user's own files: said in place of the button.
  await page.getByRole("link", { name: "数据", exact: true }).click();
  await expect(page.getByRole("note", { name: "补齐历史停在这里" })).toContainText("不能补更早的历史");
  await expect(page.getByRole("button", { name: /^补齐更早的历史/ })).toHaveCount(0);
  await page.getByRole("button", { name: "扩大数据范围…" }).click();
  const choices = page.getByRole("group", { name: "要补进来的股票" });
  await expect(choices.getByRole("button", { name: /^沪深300/ })).toBeDisabled();
  await expect(choices.getByRole("button", { name: /^沪深全部/ })).toBeEnabled();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a file without a column that is needed is not imported: which one, said; mended and checked again it can be", async ({ page, own }) => {
  const without = bars(0, 40).map((row) => row.split(",").filter((_, k) => k !== 7).join(","));
  const path = own.file("日线.csv", without);
  await asApp(page, () => [path]);
  await page.goto(`${own.url}#/`);
  await page.getByRole("button", { name: /^导入自己的数据/ }).click();
  await page.getByRole("button", { name: "下一步" }).click();
  await page.getByRole("button", { name: "选择文件…" }).click();
  await page.getByRole("button", { name: "检查这些数据" }).click();
  const start = page.getByRole("button", { name: "开始导入" });
  await expect(page.getByRole("note", { name: "不能导入的原因" })).toBeVisible();
  await expect(page.getByLabel("检查结果", { exact: true })).toContainText("日线.csv：amount");
  await expect(start).toBeDisabled();
  own.file("日线.csv", bars(0, 40));
  await page.getByRole("button", { name: "重新检查" }).click();
  await expect(start).toBeEnabled();
  await expect(page.getByRole("note", { name: "不能导入的原因" })).toHaveCount(0);
});

test("on the Python version the setup offers no import, names its command, and asks nothing of one left there half-way", async ({ page }) => {
  await asPython(page);
  const asked: string[] = [];
  page.on("request", (r) => void asked.push(new URL(r.url()).pathname));
  await page.request.post("api/setup_save", { data: { step: "import_check", source: "import", import_path: "/data/bars" } });
  await page.goto("#/setup");
  await expect(page.locator(".setup-sources:not(.scope-cards)").getByRole("button")).toHaveText([/^用 BaoStock 新建/, /^使用已有的数据/]);
  await expect(page.getByRole("note", { name: "导入自己的数据" })).toHaveText("想用自己的数据？网页版请用命令行导入：uv run wequant data own-import 文件夹");
  await expect(page.getByRole("region", { name: "首次启动" })).not.toContainText("也可以导入");
  await page.waitForLoadState("networkidle");
  expect(asked.filter((path) => path.includes("data_own"))).toEqual([]);
  await page.request.post("api/setup_save", { data: { clear: true } });
});
