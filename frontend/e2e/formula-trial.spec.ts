// 试算 in a formula's large box: the bars and the values it lists, against the stock's own daily closes, and what it says
// when the backend does not try a formula. The strategy page asks for its preview too (screen), which nothing here needs.
import type { APIRequestContext, Locator, Page } from "@playwright/test";
import { expect, rust, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const N = 5;
const MA = `M:=MA(C,${N});\nXG:C>M;`;

interface Close {
  raw: number;
  /** Back-adjusted. */
  close: number;
}

/** A stock traded on each of the last days whose adjusted prices are not its raw ones, and its closes day by day. */
async function traded(request: APIRequestContext): Promise<{ code: string; closes: Map<string, Close> }> {
  const ask = async (op: string, data: object) => (await request.post(`api/${op}`, { data })).json();
  const { rows } = (await ask("data_securities", { query: "60", limit: 20 })) as { rows: { code: string }[] };
  const { dates } = (await ask("data_calendar", {})) as { dates: string[] };
  for (const { code } of rows) {
    const bars = (await ask("data_bars", { codes: [code], start: dates[0], end: dates.at(-1), fields: ["close", "adj_close"] })) as { rows: { date: string; status: string; values: { close: number; adj_close: number } }[] };
    const days = bars.rows.filter((b) => b.status === "traded");
    const adjusted = days.some((b) => Math.abs(b.values.adj_close - b.values.close) > 0.01);
    if (adjusted && dates.slice(-120).every((d) => days.some((b) => b.date === d))) return { code, closes: new Map(days.map((b) => [b.date, { raw: b.values.close, close: b.values.adj_close }])) };
  }
  throw new Error("no stock of the demo home has adjusted prices and traded on each of the last 120 days");
}

/** The large box of a new condition's formula, with the stock chosen for the trial. */
async function open(page: Page, text: string, code: string): Promise<Locator> {
  await page.goto("#/strategy?new=1");
  await page.getByRole("button", { name: "＋ 添加条件", exact: true }).click();
  await page.getByRole("button", { name: /自定义公式/ }).click();
  const row = page.locator(".cond").filter({ has: page.getByLabel("公式", { exact: true }) });
  await row.getByLabel("公式", { exact: true }).fill(text);
  await row.getByRole("button", { name: "展开编辑、帮助和试算" }).click();
  const box = page.getByRole("dialog");
  await choose(box, code);
  return box;
}

async function choose(box: Locator, code: string) {
  const stock = box.getByRole("searchbox", { name: "试算的股票" });
  await stock.fill(code);
  await expect(box.getByRole("listbox", { name: "试算的股票" }).getByRole("option").first()).toContainText(code);
  await stock.press("Enter");
}

interface Row extends Close {
  date: string;
  m: number | null;
  xg: string;
}

const press = (box: Locator) => box.getByRole("button", { name: "试算", exact: true }).click();

/** Ask for the trial and read its table. */
async function tried(box: Locator, count: number): Promise<Row[]> {
  await press(box);
  return listed(box, count);
}

/** The trial's table, once count rows are there. */
async function listed(box: Locator, count: number): Promise<Row[]> {
  const table = box.getByRole("table", { name: "试算结果" });
  await expect(table.locator("tbody tr")).toHaveCount(count);
  await expect(box.getByRole("alert")).toHaveCount(0);
  const [head, ...rows] = await table.evaluate((t) => [...(t as HTMLTableElement).rows].map((r) => [...r.cells].map((c) => c.textContent ?? "")));
  const at = (name: string) => {
    expect(head).toContain(name);
    return head!.indexOf(name);
  };
  const [close, raw, m, xg] = ["C（后复权）", "收盘（不复权）", "M", "XG"].map(at) as [number, number, number, number];
  return rows.map((r) => ({ date: r[0]!, close: Number(r[close]), raw: Number(r[raw]), m: r[m] === "—" ? null : Number(r[m]), xg: r[xg]! }));
}

/** The last rows' M is the mean of the last N closes of the table itself, and XG says whether the close is above it. */
function right(rows: Row[]) {
  for (let i = rows.length - 10; i < rows.length; i++) {
    const mean = rows.slice(i - N + 1, i + 1).reduce((sum, r) => sum + r.close, 0) / N;
    expect(Math.abs(rows[i]!.m! - mean), rows[i]!.date).toBeLessThan(0.001);
    if (Math.abs(rows[i]!.close - mean) > 0.001) expect(rows[i]!.xg, rows[i]!.date).toBe(rows[i]!.close > mean ? "1" : "0");
  }
}

/** The rows are of these days, each with the stock's own closes (shown with up to 4 decimals). */
function same(rows: Row[], days: string[], closes: Map<string, Close>) {
  const short = (v: number) => Number(v.toFixed(4));
  expect(rows.map((r) => [r.date, r.raw, r.close])).toEqual(days.map((d) => [d, short(closes.get(d)!.raw), short(closes.get(d)!.close)]));
}

const monday = (day: string) => {
  const t = new Date(`${day}T00:00:00Z`);
  return new Date(t.getTime() - ((t.getUTCDay() + 6) % 7) * 86400000).toISOString().slice(0, 10);
};

test("试算 of a formula on 日线 and 周线: a row a traded day, then a row a week on its last traded day, each with its close and the formula's values", doesNotNeed("screen"), async ({ page, request }) => {
  const { code, closes } = await traded(request);
  const box = await open(page, MA, code);
  const days = [...closes.keys()];
  const daily = await tried(box, days.length);
  same(daily, days, closes);
  right(daily);

  // Until 试算 is pressed again, what is shown is still the days, and says so.
  const said = box.getByRole("region", { name: "试算" });
  const dates = box.getByRole("table", { name: "试算结果" }).getByRole("columnheader").first();
  await box.getByRole("group", { name: "周期" }).getByRole("button", { name: "周线" }).click();
  await expect(box.getByRole("button", { name: "周线", pressed: true })).toBeVisible();
  await expect(said).toContainText(" · 日线 · 数据版本 ");
  await expect(dates).toHaveText("日期");
  const ends = days.filter((d, i) => i === days.length - 1 || monday(d) !== monday(days[i + 1]!));
  await press(box);
  await expect(said).toContainText(" · 周线 · 数据版本 ");
  await expect(dates).toHaveText("周最后交易日");
  // A last week that has not ended is said, not listed. Whether it has is the backend's to know: a holiday may follow.
  const going = await said.getByText(`本周还没结束（目前到 ${days.at(-1)}），没有列出来`).count();
  const weekly = await listed(box, ends.length - going);
  same(weekly, ends.slice(0, ends.length - going), closes);
  right(weekly);
});

test("试算: a result stays until it is asked again, and says what was changed since: the formula, 周期, the stock, the dates", doesNotNeed("screen"), async ({ page, request }) => {
  const { code, closes } = await traded(request);
  const box = await open(page, MA, code);
  const said = box.getByRole("region", { name: "试算" });
  const note = said.getByRole("note");
  const text = box.getByLabel("公式（展开）");
  const heads = said.getByRole("table", { name: "试算结果" }).getByRole("columnheader");
  const old = async (what: string) => {
    await expect(note).toHaveText(`${what}改过了：下面还是改之前的结果，请重新试算。`);
    await expect(said).toContainText(`${code} · 日线 · 数据版本 `);
    await expect(heads.filter({ hasText: /^M$/ })).toHaveCount(1);
  };
  await expect(note).toHaveCount(0);
  await tried(box, closes.size);
  await expect(note).toHaveCount(0);
  await text.fill("新的:C>REF(C,1);");
  await old("公式");
  // Taken back, the result is of what is asked again.
  await text.fill(MA);
  await expect(note).toHaveCount(0);
  const other = code === "600010.SH" ? "600020.SH" : "600010.SH";
  await choose(box, other);
  await old("股票");
  await text.fill("新的:C>REF(C,1);");
  await box.getByRole("group", { name: "周期" }).getByRole("button", { name: "周线" }).click();
  await box.getByLabel("试算开始日").fill([...closes.keys()].at(-60)!);
  await old("公式、周期、股票、日期");
  await press(box);
  await expect(said).toContainText(`${other} · 周线 · 数据版本 `);
  await expect(note).toHaveCount(0);
  await expect(heads.filter({ hasText: /^新的$/ })).toHaveCount(1);
  await expect(heads.filter({ hasText: /^M$/ })).toHaveCount(0);
  await box.getByLabel("试算结束日").fill([...closes.keys()].at(-11)!);
  await expect(note).toHaveText("日期改过了：下面还是改之前的结果，请重新试算。");
});

test("试算 on 日线 from a day on: only the days from it, with the values of the whole history", doesNotNeed("screen"), async ({ page, request }) => {
  test.skip(!rust, "the Python version fails on a daily trial with dates");
  const { code, closes } = await traded(request);
  const box = await open(page, MA, code);
  const days = [...closes.keys()];
  const all = await tried(box, days.length);
  const from = days.at(-30)!;
  await box.getByLabel("试算开始日").fill(from);
  const part = await tried(box, 30);
  expect(part[0]!.date).toBe(from);
  expect(part).toEqual(all.slice(-30));
  await box.getByLabel("试算结束日").fill(days.at(-11)!);
  expect(await tried(box, 20)).toEqual(all.slice(-30, -10));
});

test.describe("试算 refused", () => {
  test.use({ allowConsole: [/status of 422/] });

  test("a formula that ranks among every stock: 没有试算, with the desktop app's own reason and way on, and no table", doesNotNeed("screen"), async ({ page, request }) => {
    test.skip(!rust, "the Python version tries it");
    const { code } = await traded(request);
    const box = await open(page, "XG:CS_RANK(C)>0.5;", code);
    await expect(box.getByRole("status", { name: "公式检查结果" })).toHaveText("条件公式，输出 XG");
    await press(box);
    const said = box.getByRole("region", { name: "试算" }).getByRole("alert");
    await expect(said).toHaveText("没有试算这个公式要和全市场的股票比排名，桌面版的试算还不支持：请先去掉公式里比排名的函数，或者用 Python 版（wequant）试算");
    await expect(box.getByRole("table", { name: "试算结果" })).toHaveCount(0);
    // The ranking taken out, it is tried, and nothing of the refusal is left.
    await box.getByLabel("公式（展开）").fill(MA);
    await expect(box.getByRole("note")).toHaveText(["公式改过了：下面还是改之前的结果，请重新试算。"]);
    await press(box);
    await expect(box.getByRole("table", { name: "试算结果" })).toBeVisible();
    await expect(said).toHaveCount(0);
  });
});
