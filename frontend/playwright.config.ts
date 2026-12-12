// End-to-end tests against a running `wequant serve` on a demo home; `npm run e2e` (scripts/e2e.mjs) starts and stops
// everything and passes the URL in WQ_WEB_URL. The browser is the machine's Chrome (channel "chrome"): no download.
// Every request a test makes carries the token the serves were started with (WEQUANT_TOKEN), so tests that call the
// API directly need not read it; e2e/token.spec.ts turns that off to check that the page finds the token itself.
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "e2e",
  timeout: 60_000,
  expect: { timeout: 15_000 },
  fullyParallel: false,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: process.env.WQ_WEB_URL ?? "http://127.0.0.1:4173",
    channel: "chrome",
    headless: true,
    // On CI a failed test keeps its trace (actions, DOM snapshots, network) in test-results, which CI uploads.
    trace: process.env.CI ? "retain-on-failure" : "off",
    deviceScaleFactor: 1,
    viewport: { width: 1440, height: 1000 },
    extraHTTPHeaders: process.env.WEQUANT_TOKEN ? { "X-WeQuant-Token": process.env.WEQUANT_TOKEN } : {},
  },
});
