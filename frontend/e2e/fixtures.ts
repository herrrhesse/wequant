// The frame of every e2e test. A test fails when the browser console logged an error (F7 rule 6), but for the 422 Chrome
// logs for fs_list: outside the app's window the page asks that of a folder first, as `wequant serve` answers it, and
// then folder_check (src/api/folders.ts).
import { expect, test as base } from "@playwright/test";

/** The operations wq computes (`wq ops`; scripts/e2e.mjs passes them). */
export const PORTED = new Set((process.env.WQ_PORTED ?? "").split(",").filter(Boolean));

export const test = base.extend<{ allowConsole: RegExp[]; consoleErrors: string[]; quietRoutes: void }>({
  // A replayed route can still be waiting for the real answer when a test ends and its page closes: those late
  // handlers are dropped quietly instead of failing the test that has already passed or failed on its own.
  quietRoutes: [
    async ({ page, context }, use) => {
      // A route of no use, there from the start: a context's first route turns Playwright's interception on, and it then
      // passes on no answer to what the page was asking at that moment (fixtures.spec.ts).
      await context.route("**/api/-", (route) => route.fallback());
      await use();
      await page.unrouteAll({ behavior: "ignoreErrors" });
    },
    { auto: true },
  ],
  // Nothing is allowed by default: a page sends nothing the backend refuses. A test that sends an invalid strategy on
  // purpose allows the 422 Chrome logs for it (the page locates it on the controls); the backend-down test allows the
  // 404 of /api.
  allowConsole: [[], { option: true }],
  consoleErrors: [
    async ({ page, allowConsole }, use) => {
      const errors: string[] = [];
      page.on("console", (m) => {
        if (m.type() !== "error" || allowConsole.some((re) => re.test(m.text()))) return;
        if (/status of 422/.test(m.text()) && m.location().url.endsWith("/api/fs_list")) return;
        errors.push(m.text());
      });
      page.on("pageerror", (e) => errors.push(String(e)));
      await use(errors);
      expect(errors, "browser console errors").toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };
