// A change of the settings is unsaved from the moment it is made, whatever check of the settings before it is still to
// answer: 保存 can be pressed at once, and 回测 and 选股 take the draft. The checks' answers are held back here. The last
// test: 选股 says nothing of a new day by the picks of the day before it, still shown.
import { expect, test } from "./fixtures";


const spec = { factors: [{ name: "20 日涨跌幅", expr: { text: "C / REF(C, 20) - 1", period: "day" } }], top_n: 5 };

test("settings just changed are unsaved at once and stay so while the check of the old ones, then theirs, answers; taken back, they are saved at once", async ({ page, request }) => {
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-马上未保存-${Date.now()}` } })).json();
  const asked: { hold: number; answer: () => void }[] = [];
  let answered = 0;
  await page.route("**/api/strategy_validate", async (route) => {
    const { strategy } = route.request().postDataJSON() as { strategy: { top_n: number } };
    await new Promise<void>((answer) => asked.push({ hold: strategy.top_n, answer }));
    await route.fulfill({ response: await route.fetch() });
    answered += 1;
  });
  const bar = page.getByRole("region", { name: "策略状态" });
  const state = bar.locator(".state");
  const save = bar.getByRole("button", { name: "保存", exact: true });
  const run = bar.getByRole("link", { name: "回测" });
  const hold = async (n: string) => {
    await page.getByLabel("持有", { exact: true }).fill(n);
    await page.keyboard.press("Tab");
  };
  // Nothing on the way changes it for a moment either: each state the bar shows is written down.
  const seen = () => page.evaluate(() => (window as unknown as { seen: string[] }).seen.splice(0));
  const unsaved = async () => {
    await expect(state).toHaveText("草稿：有未保存的修改");
    await expect(save).toBeEnabled();
    await expect(run).toHaveAttribute("href", /use=draft/);
  };
  await page.goto(`#/strategy?id=${id}`);
  await expect(state).toHaveText("已保存");
  await expect.poll(() => asked.map((a) => a.hold)).toEqual([5]);
  await state.evaluate((x) => {
    const w = window as unknown as { seen: string[] };
    w.seen = [];
    new MutationObserver(() => w.seen.push(x.textContent ?? "")).observe(x, { childList: true, characterData: true, subtree: true });
  });

  // The first check, of the settings as saved, answers after the change.
  await hold("7");
  await unsaved();
  asked[0]!.answer();
  await expect.poll(() => answered).toBe(1);
  await expect.poll(() => asked.map((a) => a.hold)).toEqual([5, 7]);
  await unsaved();
  asked[1]!.answer();
  await expect.poll(() => answered).toBe(2);
  await page.waitForTimeout(200);
  await unsaved();
  expect(await seen()).toEqual(["草稿：有未保存的修改"]);

  // Taken back: as saved, at once.
  await bar.getByRole("button", { name: "撤销" }).click();
  await expect(state).toHaveText("已保存");
  await expect(save).toBeDisabled();
  await expect(run).toHaveAttribute("href", new RegExp(`use=${id}`));
  await page.waitForTimeout(500);
  for (const a of asked.slice(2)) a.answer();

  // Changed from settings already checked, and saved before their own check answers.
  const picks = page.getByRole("region", { name: /^入选/ }).getByRole("link", { name: /^选股页/ });
  await expect(picks).toHaveAttribute("href", new RegExp(`id=${id}`));
  const before = asked.length;
  await hold("8");
  await unsaved();
  await expect(picks).toHaveAttribute("href", /draft=1/);
  await save.click();
  await expect.poll(async () => (await (await request.post("api/strategy_show", { data: { id } })).json()).strategy.top_n).toBe(8);
  await expect.poll(() => asked.length).toBeGreaterThan(before);
  await page.unrouteAll({ behavior: "ignoreErrors" });
  for (const a of asked.slice(before)) a.answer();
  await expect(state).toHaveText("已保存");
});

test("saved while the check of these very settings is under way, they are saved: what it was answered before the save, which it knows nothing of, is not gone by", async ({ page, request }) => {
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-检查途中保存-${Date.now()}` } })).json();
  const bar = page.getByRole("region", { name: "策略状态" });
  await page.goto(`#/strategy?id=${id}`);
  await expect(bar.locator(".state")).toHaveText("已保存");
  await page.waitForLoadState("networkidle");
  // The check is answered before the save, and that answer comes after it, but before the saved version is read again.
  let checks = 0;
  let come = () => {};
  const came = new Promise<void>((ok) => (come = ok));
  const saved = page.waitForResponse("**/api/strategy_save");
  await page.route("**/api/strategy_validate", async (route) => {
    const response = await route.fetch();
    const first = ++checks === 1;
    if (first) await saved;
    if (first) await page.waitForTimeout(100);
    await route.fulfill({ response }).catch(() => undefined); // the page may have given it up
    if (first) setTimeout(come, 100);
  });
  await page.route("**/api/strategy_show", async (route) => {
    await came;
    await route.fallback();
  });
  await page.getByLabel("持有", { exact: true }).fill("9");
  await page.keyboard.press("Tab");
  await expect.poll(() => checks).toBe(1);
  await bar.getByRole("button", { name: "保存", exact: true }).click();
  await came;
  await page.waitForLoadState("networkidle");
  await expect(bar.locator(".state")).toHaveText("已保存");
  await expect(bar.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
});

test("settings written another way but with the same content are saved, once their check says so", async ({ page, request }) => {
  const name = `e2e-写法不同-${Date.now()}`;
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  // As an earlier version of the page may have left the draft: a default written out.
  await page.addInitScript((d) => localStorage.setItem("wequant.strategy.draft", JSON.stringify(d)), { id, name, spec: { ...spec, factors: [{ ...spec.factors[0], enabled: true, weight: 1 }] } });
  await page.goto(`#/strategy?id=${id}`);
  const bar = page.getByRole("region", { name: "策略状态" });
  await expect(bar.locator(".state")).toHaveText("已保存");
  await expect(bar.getByRole("button", { name: "保存", exact: true })).toBeDisabled();
});

test("回测 pressed right after a change runs the settings as changed, not the strategy as saved", async ({ page, request }) => {
  const name = `e2e-改完就回测-${Date.now()}`;
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  let held = false;
  await page.route("**/api/strategy_validate", async (route) => {
    if (held) return; // never answered
    await route.fallback();
  });
  await page.goto(`#/strategy?id=${id}`);
  const bar = page.getByRole("region", { name: "策略状态" });
  await expect(bar.locator(".state")).toHaveText("已保存");
  await expect(page.getByLabel("持有", { exact: true })).toHaveValue("5");
  await page.waitForLoadState("networkidle");
  held = true;
  await page.getByLabel("持有", { exact: true }).fill("7");
  await page.keyboard.press("Tab");
  await bar.getByRole("link", { name: "回测" }).click();
  const form = page.getByRole("region", { name: "新建回测" });
  await expect(form.getByLabel("策略", { exact: true }).locator("option:checked")).toHaveText(`策略页的草稿：${name}`);
  await page.route("**/api/jobs_start", () => undefined);
  const sent = page.waitForRequest("**/api/jobs_start");
  await form.getByRole("button", { name: "开始回测" }).click();
  const { request: asked } = (await sent).postDataJSON() as { request: { saved?: object; strategy?: { top_n: number } } };
  expect(asked.saved ?? null).toBeNull();
  expect(asked.strategy?.top_n).toBe(7);
});

test("选股页 › pressed right after a change picks by the settings as changed", async ({ page, request }) => {
  const name = `e2e-改完就选股-${Date.now()}`;
  const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name } })).json();
  await page.goto(`#/strategy?id=${id}`);
  const link = page.getByRole("region", { name: "入选名单" }).getByRole("link", { name: /^选股页/ });
  await expect(link).toHaveAttribute("href", new RegExp(`id=${id}`));
  await page.waitForLoadState("networkidle");
  await page.route("**/api/strategy_validate", () => undefined); // never answered
  await page.getByLabel("持有", { exact: true }).fill("7");
  await page.keyboard.press("Tab");
  const sent = page.waitForRequest("**/api/screen");
  await link.click();
  const asked = (await sent).postDataJSON() as { saved?: object; strategy?: { top_n: number } };
  expect(asked.saved ?? null).toBeNull();
  expect(asked.strategy?.top_n).toBe(7);
  await expect(page.getByRole("region", { name: "选股设置" }).getByLabel("策略", { exact: true }).locator("option:checked")).toHaveText(`策略页的草稿：${name}`);
});

for (const [when, answered] of [["before its check answers", false], ["once its check has answered", true]] as const)
  test(`a change is still there, unsaved, when the page is left ${when} and opened again; so it is after a reload`, async ({ page, request }) => {
    const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-离开再回来-${Date.now()}` } })).json();
    await page.goto(`#/strategy?id=${id}`);
    const state = page.getByRole("region", { name: "策略状态" }).locator(".state");
    const holds = page.getByLabel("持有", { exact: true });
    await expect(state).toHaveText("已保存");
    await page.waitForLoadState("networkidle");
    let held = !answered;
    await page.route("**/api/strategy_validate", (route) => (held ? undefined : route.fallback()));
    await holds.fill("7");
    await page.keyboard.press("Tab");
    await expect(state).toHaveText("草稿：有未保存的修改");
    if (answered) await page.waitForLoadState("networkidle");
    const kept = async () => {
      await expect(holds).toHaveValue("7");
      await expect(state).toHaveText("草稿：有未保存的修改");
    };
    const menu = page.getByRole("navigation", { name: "主导航" });
    await menu.getByRole("link", { name: "数据" }).click();
    await expect(holds).toHaveCount(0);
    await menu.getByRole("link", { name: "策略" }).click();
    await kept();
    // The checks answer again: the change stays, and the strategy as saved is as it was.
    held = false;
    await page.reload();
    await kept();
    await page.waitForLoadState("networkidle");
    await kept();
    expect((await (await request.post("api/strategy_show", { data: { id } })).json()).strategy.top_n).toBe(5);
  });

test.describe("选股", () => {
  test.use({ allowConsole: [/status of 404/] }); // a day that is no trading day

  test("another day picked from is not said to be no trading day while its picks are computed; one that is none is, in the backend's words", async ({ page, request }) => {
    const { id } = await (await request.post("api/strategy_save", { data: { strategy: spec, name: `e2e-换一天-${Date.now()}` } })).json();
    const { dates } = (await (await request.post("api/data_calendar", { data: {} })).json()) as { dates: string[] };
    const [before, day] = dates.slice(-2) as [string, string];
    const said = page.getByRole("main").getByText(/不是交易日/);
    const layout = page.locator(".picks-layout");
    await page.goto(`#/picks?id=${id}&date=${before}`);
    await expect(page.locator(".picks-main tbody tr").first()).toBeVisible();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    await page.route("**/api/screen", async (route) => {
      await gate;
      await route.fallback();
    });
    const pick = async (d: string) => {
      await page.getByLabel("决策日").fill(d);
      await page.getByRole("button", { name: "选股", exact: true }).click();
      await expect(page).toHaveURL(new RegExp(`date=${d}`));
    };
    await pick(day);
    await expect(layout).toHaveClass(/pending/);
    await expect(said).toHaveCount(0);
    release();
    await expect(layout).not.toHaveClass(/pending/);
    await expect(said).toHaveCount(0);
    const off = Array.from({ length: 7 }, (_, i) => new Date(Date.parse(day) - (i + 1) * 86_400_000).toISOString().slice(0, 10)).find((d) => !dates.includes(d))!;
    await pick(off);
    await expect(said).toHaveText("这一天不是交易日：请选一个交易日");
    await expect(layout).toHaveCount(0);
  });
});
