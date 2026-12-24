// What the tests' own frame (fixtures.ts) relies on.
import { expect, test, withApi } from "./fixtures";

test.skip(!withApi, "needs wequant serve (npm run e2e starts it)");

test("a test that sets a route while the page is asking still sees every answer", async ({ page }) => {
  await page.goto("#/");
  await page.waitForLoadState("networkidle");
  let answers = 0;
  page.on("response", (r) => void (r.url().includes("?asked=") && answers++));
  for (let round = 1; round <= 10; round++) {
    await page.evaluate(() => {
      let n = 0;
      const timer = setInterval(() => {
        void fetch(`${location.pathname}?asked=${n}`);
        if (++n === 20) clearInterval(timer);
      }, 2);
    });
    await page.waitForTimeout(3 * round);
    await page.route("**/api/none", (route) => route.fallback());
    await expect.poll(() => answers).toBe(20 * round);
    await page.unrouteAll();
  }
});
