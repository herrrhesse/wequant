// An App of a test's own in which data is built or its history filled in for real, and what those
// tests do in it: `wq fake-baostock` stands in for BaoStock with a made-up market.
import type { Page } from "@playwright/test";
import { cpSync } from "node:fs";
import { join } from "node:path";
import { expect, test as base } from "./fixtures";
import { heldLine, openApp, ownFolder, standIn } from "./ownApp";

interface Apps {
  /** The test's own folder. */
  own: string;
  /** The data folder in use at first: a copy of the demo data. */
  data: string;
  /** A folder that is not there yet. */
  fresh: string;
  /** Opens the App, or opens it again once it is closed. home: the folder in use at first, data when not given. */
  open: (home?: string) => ReturnType<typeof openApp>;
  /** The stand-in ends, and what is open cannot reach it any more. */
  cutOff: () => Promise<unknown>;
  /** Another one in its place, for what is opened from then on, with the same market; until: the last day it has prices
   * of, one of the last five it trades on, today when not given. holdAt: an App waits for that day's prices, and for all
   * it asks next, until what this resolves to is called. */
  another: (until?: string, holdAt?: string) => Promise<() => void>;
  /** What is opened from then on asks the stand-in over a line that can be cut and mended. */
  breakable: () => Promise<{ cut: () => void; mend: () => void }>;
  /** Another one in its place, which answers its n-th request and every one after it with this error code. */
  refusing: (code: string, from: number) => Promise<void>;
}
/** source: whether this wq is told of the stand-in; without, it is told of no server at all. stocks: how many the market
 * has, a third of them in each index: so many that a job can be stopped halfway. */
export const test = base.extend<{ source: boolean; stocks: number; apps: Apps }>({
  source: [true, { option: true }],
  stocks: [800, { option: true }],
  apps: async ({ page, source, stocks }, use, info) => {
    const own = ownFolder(`build-${info.testId}`);
    const [data, fresh] = [join(own, "data"), join(own, "新的数据")];
    cpSync(process.env.WQ_RUST_APP_FRESH ?? "", data, { recursive: true });
    const start = (until?: string) => standIn("--stocks", `${stocks}`, ...(until ? ["--until", until] : []));
    let market = await start();
    let line: Awaited<ReturnType<typeof heldLine>> | null = null;
    const cutOff = async () => {
      await line?.end();
      await market.end();
    };
    const another = async (until?: string, holdAt?: string) => {
      await cutOff();
      market = await start(until);
      line = holdAt ? await heldLine(market.address, "query_daily_history_k_AStock", holdAt) : null;
      return () => line?.go();
    };
    const breakable = async () => (line = await heldLine(market.address));
    const refusing = async (code: string, from: number) => {
      await cutOff();
      line = null;
      market = await standIn("--stocks", `${stocks}`, "--refuse", code, "--from", `${from}`);
    };
    const opened: Awaited<ReturnType<typeof openApp>>[] = [];
    const open = async (home = data) => {
      const app = await openApp(own, { home: opened.length ? undefined : home, source: source ? (line ?? market).address : null });
      opened.push(app);
      return app;
    };
    await use({ own, data, fresh, open, cutOff, another, breakable, refusing });
    await page.goto("about:blank"); // what it still asks for would be refused once the App is closed, and Chrome logs that
    for (const app of opened) await app.close();
    await cutOff();
  },
});

export const next = (page: Page) => page.getByRole("button", { name: "下一步", exact: true });
export const pressed = (page: Page, group: string, name: RegExp) => page.getByRole("group", { name: group }).getByRole("button", { name });
/** 建好后在后台补齐: the history filled in after the build. */
export const history = (page: Page) => page.getByRole("checkbox", { name: /^建好后在后台补齐到/ });
/** How long a build may take on a busy machine. */
export const DONE = { timeout: 90_000 };

/** The setup opened on a folder, as 接着建 opens it: at this address, and anew. */
export async function setupOn(page: Page, url: string, folder: string) {
  await page.goto(`${url}#/setup?folder=${encodeURIComponent(folder)}`);
  await page.reload();
  await expect(page.getByLabel("数据文件夹", { exact: true })).toHaveText(folder);
}
