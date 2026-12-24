// What the strategy pages say when the system does not let a strategy's files be read or written (no permission, open in
// another program): what did not happen, the backend's reason, and the notes on such a strategy. The refusals are
// wq-service's own answers (no_access), given from a route: Python has no such answer.
import type { APIRequestContext, Locator, Page, Route } from "@playwright/test";
import { expect, test, withApi } from "./fixtures";
import { doesNotNeed } from "./notNeeded";
import { refusal } from "./replayJobs";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

const STAMP = Date.now();
const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };
const code = `{\n  "factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}],\n  "top_n": 6\n}`;

const FILE = "/data/strategies/s-0/meta.json";
const REASON = `没有权限打开 ${FILE}，请检查这个文件的权限`;
const refuse = (route: Route) => {
  const message = `cannot read ${FILE}: Permission denied (os error 13)`;
  const detail = [{ code: "no_access", message, loc: ["id"], path: [], position: null, hint: REASON }];
  return route.fulfill({ status: 422, json: { exit: 2, name: "USAGE", message: `id: ${message}`, detail, complete: true } });
};

async function saved(request: APIRequestContext, name: string, what: object): Promise<string> {
  return (await (await request.post("api/strategy_save", { data: { ...what, name: `${name}-${STAMP}` } })).json()).id;
}
/** What the editor asks for beside what these tests are about: the preview, and in the form the indicators. */
const editorOf = (mode: "form" | "code") => (mode === "form" ? doesNotNeed("expr_indicators", "screen") : doesNotNeed("screen"));
/** The one problem said there: its heading and its reason. */
async function says(where: Page | Locator, heading: string, reason = REASON) {
  const problem = where.locator(".problem");
  await expect(problem.locator("strong")).toHaveText(heading);
  await expect(problem.getByRole("listitem")).toHaveText(reason);
}

test.describe("a refusal says what did not happen, with the backend's reason", () => {
  // The refusals, logged by Chrome. An error the page itself does not catch still fails the test.
  test.use({ allowConsole: [/status of 422/] });

  for (const [mode, what] of [["form", { strategy: spec }], ["code", { code }]] as const) {
    test(`saving a ${mode} strategy: 没有保存 in place of an earlier 已保存, the change stays, and saving again works`, editorOf(mode), async ({ page, request }) => {
      const id = await saved(request, `e2e-refused-${mode}`, what);
      await page.goto(`#/strategy?id=${id}`);
      const bar = page.getByRole("region", { name: "策略状态" });
      const save = bar.getByRole("button", { name: "保存", exact: true });
      const name = page.getByLabel("策略名称");
      await name.fill(`e2e-一次-${STAMP}`);
      await save.click();
      await expect(bar.getByRole("status")).toHaveText("内容没有变化，没有新增修改历史。");
      await page.route("**/api/strategy_save", refuse);
      await name.fill(`e2e-两次-${STAMP}`);
      await save.click();
      await says(bar, "没有保存");
      await expect(bar.getByRole("status")).toHaveCount(0);
      await expect(name).toHaveValue(`e2e-两次-${STAMP}`);
      await expect(page).toHaveURL(new RegExp(`id=${id}$`));
      await bar.getByRole("button", { name: "另存为" }).click();
      await says(bar, "没有保存");
      await expect(page).toHaveURL(new RegExp(`id=${id}$`));
      await page.unroute("**/api/strategy_save");
      await save.click();
      await expect(bar.getByRole("status")).toHaveText("内容没有变化，没有新增修改历史。");
      await expect(bar.locator(".problem")).toHaveCount(0);
      expect((await (await request.post("api/strategy_show", { data: { id } })).json()).name).toBe(`e2e-两次-${STAMP}`);
    });
  }

  test("我的策略: 没有导出, 没有导入 (reading the file, then importing it), 策略列表读不出来; 选股 says the last too", async ({ page, request }) => {
    const name = `e2e-refused-export-${STAMP}`;
    await saved(request, "e2e-refused-export", { strategy: spec });
    await page.goto("#/strategy?view=list");
    const list = page.getByRole("region", { name: "我的策略" });
    await page.route("**/api/strategy_export", refuse);
    await list.locator(".strategy-item", { hasText: name }).getByRole("button", { name: "导出" }).click();
    await says(page, "没有导出");

    const file = { name: "一个.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify({ name: `e2e-in-${STAMP}`, strategy: { ...spec, top_n: 7 } })) };
    const dialog = page.getByRole("dialog", { name: "导入策略" });
    await page.route("**/api/strategy_import_preview", refuse);
    await list.locator("input[type=file]").setInputFiles(file);
    await expect(dialog).toBeVisible();
    await says(page, "没有导入");
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await page.unroute("**/api/strategy_import_preview");
    await page.route("**/api/strategy_import", refuse);
    await list.locator("input[type=file]").setInputFiles(file);
    await dialog.getByRole("button", { name: "导入选中的 1 个" }).click();
    await says(page, "没有导入");
    await page.keyboard.press("Escape");

    await page.route("**/api/strategy_list", refuse);
    await page.reload();
    await says(page, "策略列表读不出来");
    await page.goto("#/picks");
    await says(page, "策略列表读不出来");
  });
});

test.describe("the data is locked for a moment, as while it is put in another folder: what was typed and chosen stays, and saving again works", () => {
  test.use({ allowConsole: [/status of 409/] });
  const LOCKED = "正在切换到新的数据文件夹，这一步没有做，也没有保存。请过几秒再试";
  /** The operation refused once. */
  const once = (page: Page, op: string) => page.route(`**/api/${op}`, (route) => route.fulfill({ status: 409, json: refusal(5, "LOCKED", "store_busy", LOCKED) }), { times: 1 });

  test("a stock pool", async ({ page, request }) => {
    const { rows } = await (await request.post("api/data_securities", { data: { query: "6000", limit: 2 } })).json();
    const codes = rows.map((r: { code: string }) => r.code) as string[];
    const pool = await (await request.post("api/pools_save", { data: { name: `e2e-locked-pool-${STAMP}`, codes } })).json();
    const id = await saved(request, "e2e-locked-pool", { strategy: spec });
    await page.goto(`#/strategy?id=${id}`);
    await page.locator("[data-step=index]").getByRole("button", { name: "自定义名单" }).click();
    await page.locator(".pool-picker select").selectOption(pool.id);
    await page.locator(".pool-picker").getByRole("button", { name: "编辑", exact: true }).click();
    const d = page.getByRole("dialog", { name: "编辑股票池" });
    const list = d.getByRole("table", { name: "股票池名单" }).locator("tbody tr");
    await d.getByLabel("股票池名称").fill(`e2e-locked-改过-${STAMP}`);
    await list.first().click();
    await d.getByRole("button", { name: "删除选中" }).click();
    await once(page, "pools_save");
    await d.getByRole("button", { name: "保存" }).click();
    await says(d, "没有保存", LOCKED);
    await expect(d.getByLabel("股票池名称")).toHaveValue(`e2e-locked-改过-${STAMP}`);
    await expect(list).toHaveCount(1);
    await d.getByRole("button", { name: "保存" }).click();
    await expect(d).toBeHidden();
    const now = await (await request.post("api/pools_show", { data: { id: pool.id } })).json();
    expect([now.name, now.stocks.map((s: { code: string }) => s.code)]).toEqual([`e2e-locked-改过-${STAMP}`, codes.slice(1)]);
  });

  test("strategies from a file", async ({ page }) => {
    const items = [7, 8].map((top_n) => ({ name: `e2e-locked-in-${top_n}-${STAMP}`, strategy: { ...spec, top_n } }));
    await page.goto("#/strategy?view=list");
    const list = page.getByRole("region", { name: "我的策略" });
    await list.locator("input[type=file]").setInputFiles({ name: "两个.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(items)) });
    const d = page.getByRole("dialog", { name: "导入策略" });
    const chosen = d.getByRole("table", { name: "文件里的策略" }).getByRole("checkbox");
    await chosen.first().uncheck();
    await d.getByLabel("第 2 个策略的名字").fill(`e2e-locked-改名-${STAMP}`);
    await once(page, "strategy_import");
    await d.getByRole("button", { name: "导入选中的 1 个" }).click();
    await says(d, "没有导入", LOCKED);
    await expect(chosen.first()).not.toBeChecked();
    await expect(chosen.last()).toBeChecked();
    await expect(d.getByLabel("第 2 个策略的名字")).toHaveValue(`e2e-locked-改名-${STAMP}`);
    await d.getByRole("button", { name: "导入选中的 1 个" }).click();
    await expect(d).toBeHidden();
    await expect(list.locator(".strategy-item", { hasText: `e2e-locked-改名-${STAMP}` })).toBeVisible();
    await expect(list.locator(".strategy-item", { hasText: items[0]!.name })).toHaveCount(0);
  });

  test("a variant tried on 选股", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
    const id = await saved(request, "e2e-locked-variant", { strategy: spec });
    await page.goto(`#/picks?id=${id}`);
    await page.getByRole("button", { name: "临时调整" }).click();
    const weight = page.getByLabel("20 日涨跌幅 权重");
    await weight.fill("4");
    await once(page, "strategy_save");
    await page.getByRole("button", { name: "另存为新策略" }).click();
    await expect(page.locator(".problem").filter({ hasText: LOCKED }).locator("strong")).toHaveText("没有保存");
    await expect(weight).toHaveValue("4");
    await page.getByRole("button", { name: "另存为新策略" }).click();
    await expect(page.getByLabel("策略名称")).toHaveValue(`e2e-locked-variant-${STAMP}（变体）`);
  });
});

// Two notes on reading a saved version: one about that version, one about the strategy, whatever its draft is.
const REBUILT = "策略索引已重建：meta.json 和 1 个版本文件不一致，已按版本文件读取";
const UNREAD = "策略索引现在读不了：meta.json 现在读不了（没有权限）";
const unread = { code: "meta_unreadable", text: "meta.json cannot be read now", params: { reason: "没有权限" } };
const rebuilt = { code: "meta_rebuilt", text: "meta.json disagreed with the version files", params: { versions: 1 } };

/** The labels with the App's meta_unreadable, its sentence short. */
async function appLabels(page: Page) {
  await page.route("**/api/labels", async (route) => {
    const labels = await (await route.fetch()).json();
    const own = { code: "meta_unreadable", label: "策略索引现在读不了", template: "meta.json 现在读不了（{reason}）", params: ["reason"], optional: {}, repeat: null };
    labels.warnings = [...(labels.warnings as { code: string }[]).filter((w) => w.code !== own.code), own];
    await route.fulfill({ json: labels });
  });
}

/** The strategy as strategy_show gives it while its meta.json cannot be read, its id in place of its name, until
 * readable() lets it be read; hold() keeps the answers after that back until release(). */
async function unreadable(page: Page, id: string) {
  await appLabels(page);
  let read = false;
  let held: Promise<void> = Promise.resolve();
  let release = () => {};
  await page.route("**/api/strategy_show", async (route) => {
    if (route.request().postDataJSON().id !== id) return route.continue();
    const shown = await (await route.fetch()).json();
    if (!read) return route.fulfill({ json: { ...shown, name: id, warnings: [rebuilt, unread] } });
    await held;
    await route.fulfill({ json: shown });
  });
  await page.goto(`#/strategy?id=${id}`);
  await expect(page.getByLabel("策略名称")).toHaveValue(id);
  return {
    readable: () => void (read = true),
    hold: () => void (held = new Promise((done) => (release = done))),
    release: () => release(),
  };
}
const saveButton = (page: Page) => page.getByRole("region", { name: "策略状态" }).getByRole("button", { name: "保存", exact: true });
const state = (page: Page) => page.locator(".strat-bar .state");
/** The strategy's name and how many versions it has, as saved. */
async function now(request: APIRequestContext, id: string) {
  const s = await (await request.post("api/strategy_show", { data: { id } })).json();
  return [s.name, s.n];
}

for (const [mode, what] of [["form", { strategy: spec }], ["code", { code }]] as const) {
  test.describe(`a ${mode} strategy whose meta.json cannot be read when it is opened`, () => {
    const edit = async (page: Page, hold = "6") => {
      if (mode === "form") {
        await page.getByLabel("持有", { exact: true }).fill(hold);
        await page.keyboard.press("Tab");
      } else {
        await page.getByRole("textbox", { name: "策略代码" }).focus();
        await page.keyboard.press("Control+End");
        await page.keyboard.type(" ");
      }
      await expect(state(page)).toHaveText("草稿：有未保存的修改");
    };

    test("the note on it, title and sentence, stays while it is edited, until it reads again; saving keeps its name, not the id shown for it", editorOf(mode), async ({ page, request }) => {
      const id = await saved(request, `e2e-unread-${mode}`, what);
      const strategy = await unreadable(page, id);
      const said = page.getByRole("list", { name: "提示" }).getByRole("listitem");
      await expect(said).toHaveText([REBUILT, UNREAD]);
      await expect(said.locator("strong")).toHaveText(["策略索引已重建：", "策略索引现在读不了："]);
      await edit(page);
      await expect(said).toHaveText([UNREAD]);
      strategy.readable();
      await saveButton(page).click();
      await expect(state(page)).toHaveText("已保存");
      await expect(said).toHaveCount(0);
      await expect(page.getByLabel("策略名称")).toHaveValue(`e2e-unread-${mode}-${STAMP}`);
      expect(await now(request, id)).toEqual([`e2e-unread-${mode}-${STAMP}`, 2]);
    });

    test("a name typed meanwhile is the one saved; what is typed while it reads again stays, name and settings, and is saved next", editorOf(mode), async ({ page, request }) => {
      const id = await saved(request, `e2e-typed-${mode}`, what);
      const strategy = await unreadable(page, id);
      const name = page.getByLabel("策略名称");
      await edit(page);
      await name.fill(`e2e-输入-${mode}-${STAMP}`);
      strategy.readable();
      strategy.hold();
      await saveButton(page).click();
      await expect.poll(() => now(request, id)).toEqual([`e2e-输入-${mode}-${STAMP}`, 2]);
      await name.fill(`e2e-再改-${mode}-${STAMP}`);
      await edit(page, "8");
      strategy.release();
      await expect(page.getByRole("list", { name: "提示" })).toHaveCount(0);
      await expect(name).toHaveValue(`e2e-再改-${mode}-${STAMP}`);
      await expect(state(page)).toHaveText("草稿：有未保存的修改");
      await saveButton(page).click();
      await expect.poll(() => now(request, id)).toEqual([`e2e-再改-${mode}-${STAMP}`, 3]);
    });

    test("另存为 while the name becomes readable: what is typed meanwhile goes with the copy, still 新策略（副本）", editorOf(mode), async ({ page, request }) => {
      const id = await saved(request, `e2e-copying-${mode}`, what);
      const strategy = await unreadable(page, id);
      let release = () => {};
      const held = new Promise<void>((done) => (release = done));
      await page.route("**/api/strategy_save", async (route) => {
        const response = await route.fetch();
        await held;
        await route.fulfill({ response });
      });
      await page.getByRole("button", { name: "另存为" }).click();
      await edit(page, "8");
      strategy.readable();
      release();
      await expect(page).not.toHaveURL(new RegExp(id));
      await expect(page.getByLabel("策略名称")).toHaveValue("新策略（副本）");
      await expect(state(page)).toHaveText("草稿：有未保存的修改");
      expect(await now(request, id)).toEqual([`e2e-copying-${mode}-${STAMP}`, 1]);
    });

    test("另存为 names the copy 新策略（副本）, not after the id, and leaves the strategy as it was", editorOf(mode), async ({ page, request }) => {
      const id = await saved(request, `e2e-copied-${mode}`, what);
      await unreadable(page, id);
      await page.getByRole("button", { name: "另存为" }).click();
      await expect(page.getByLabel("策略名称")).toHaveValue("新策略（副本）");
      await expect(page).not.toHaveURL(new RegExp(id));
      const copy = new URL(page.url()).hash.replace(/^.*id=/, "");
      expect(await now(request, copy)).toEqual(["新策略（副本）", 1]);
      expect(await now(request, id)).toEqual([`e2e-copied-${mode}-${STAMP}`, 1]);
    });
  });
}

test("选股: a variant of a strategy whose name cannot be read is saved as 新策略（变体）, not after its id", doesNotNeed("expr_indicators", "screen"), async ({ page, request }) => {
  const id = await saved(request, "e2e-variant", { strategy: spec });
  await unreadable(page, id);
  await page.goto(`#/picks?id=${id}`);
  await page.getByRole("button", { name: "临时调整" }).click();
  await page.getByLabel("20 日涨跌幅 权重").fill("4");
  await page.getByRole("button", { name: "另存为新策略" }).click();
  await expect(page.getByLabel("策略名称")).toHaveValue("新策略（变体）");
});

test("选股: a note shows its title before its sentence", async ({ page, request }) => {
  const id = await saved(request, "e2e-unread-picks", { strategy: spec });
  await appLabels(page);
  await page.route("**/api/screen", async (route) => {
    const picks = await (await route.fetch()).json();
    await route.fulfill({ json: { ...picks, warnings: [unread] } });
  });
  await page.goto(`#/picks?id=${id}`);
  await expect(page.locator(".notes-line .warnbox")).toHaveText([UNREAD]);
});

test.describe("a request refused elsewhere is said on the page too, and is no error of the page's own", () => {
  test.use({ allowConsole: [/status of 422/] });

  test("开始回测", async ({ page, request }) => {
    const id = await saved(request, "e2e-refused-run", { strategy: spec });
    await page.route("**/api/jobs_start", refuse);
    await page.goto(`#/backtest?use=${id}`);
    await page.getByRole("button", { name: "开始回测" }).click();
    await expect(page.locator(".problem").getByRole("listitem")).toHaveText(REASON);
    await expect(page.getByRole("button", { name: "开始回测" })).toBeEnabled();
  });

  test("a stock pool: saving it, then deleting it; the dialog stays open", async ({ page, request }) => {
    const { rows } = await (await request.post("api/data_securities", { data: { query: "6000", limit: 2 } })).json();
    const pool = await (await request.post("api/pools_save", { data: { name: `e2e-refused-pool-${STAMP}`, codes: rows.map((r: { code: string }) => r.code) } })).json();
    const id = await saved(request, "e2e-refused-pool", { strategy: spec });
    await page.goto(`#/strategy?id=${id}`);
    await page.locator("[data-step=index]").getByRole("button", { name: "自定义名单" }).click();
    await page.locator(".pool-picker select").selectOption(pool.id);
    await page.locator(".pool-picker").getByRole("button", { name: "编辑", exact: true }).click();
    const d = page.getByRole("dialog", { name: "编辑股票池" });
    const problem = d.locator(".problem").getByRole("listitem");
    // An earlier failure in the dialog gives way to the later one.
    const unread = "这份清单读不出来";
    const text = d.getByLabel("粘贴股票清单");
    await d.getByRole("button", { name: "粘贴一批" }).click();
    await text.fill("600000");
    // What was pasted stays, to be tried again as it is.
    const paste = async () => {
      await expect(text).toHaveValue("600000");
      await d.getByRole("button", { name: "加入名单" }).click();
      await expect(problem).toHaveText(unread);
    };
    await page.route("**/api/pools_parse", (route) => route.fulfill({ status: 422, json: { exit: 2, name: "USAGE", message: "x", detail: [{ code: "bad_text", message: "x", loc: ["text"], path: [], position: null, hint: unread }], complete: true } }));
    await page.route("**/api/pools_save", refuse);
    await paste();
    await d.getByRole("button", { name: "保存" }).click();
    await expect(problem).toHaveText(REASON);
    await page.unroute("**/api/pools_save");
    await page.route("**/api/pools_delete", (route) => route.fulfill({ status: 422, json: { exit: 2, name: "USAGE", message: "x", detail: [{ code: "no_access", message: "x", loc: ["id"], path: [], position: null, hint: "这个股票池删不掉" }], complete: true } }));
    page.on("dialog", (ask) => void ask.accept());
    await paste();
    await d.getByRole("button", { name: "删除这个股票池" }).click();
    await expect(problem).toHaveText("这个股票池删不掉");
    await expect(d).toBeVisible();
    // Reading a list may take a while: it says so, and a stock added meanwhile stays.
    await page.unroute("**/api/pools_parse");
    let answer = () => {};
    const asked = new Promise<void>((go) => (answer = go));
    await page.route("**/api/pools_parse", async (route) => {
      await asked;
      await route.fulfill({ json: { stocks: [{ code: "600519.SH", name: "贵州茅台" }], unparsed: [] } });
    });
    const rowsNow = d.getByRole("table", { name: "股票池名单" }).locator("tbody tr");
    const before = await rowsNow.count();
    await d.getByRole("button", { name: "加入名单" }).click();
    const reading = d.getByText("正在识别名单…需要时会先向 BaoStock 读一次证券列表，要几秒钟。");
    await expect(reading).toBeVisible();
    await expect(d.getByRole("button", { name: "加入名单" })).toBeDisabled();
    await rowsNow.first().click();
    await d.getByRole("button", { name: "删除选中" }).click();
    await expect(rowsNow).toHaveCount(before - 1);
    answer();
    await expect(rowsNow).toHaveCount(before);
    await expect(d.locator("tbody")).toContainText("600519.SH");
    await expect(reading).toHaveCount(0);
    await expect(text).toHaveCount(0);
    await page.unroute("**/api/pools_delete");
    await d.getByRole("button", { name: "删除这个股票池" }).click();
    await expect(d).toBeHidden();
  });
});
