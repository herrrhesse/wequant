// With no backend behind the page, it says so (and never shows sample data).
import { expect, test } from "./fixtures";

// The no-API preview answers /api with its own 404 page (that is "unreachable"); Chrome logs that 404.
test.use({ allowConsole: [/status of 404/] });

test("without a backend the page says how to start it", async ({ page }) => {
  await page.goto(process.env.WQ_NOAPI_URL ?? "http://127.0.0.1:4180/");
  await expect(page.getByRole("alert", { name: "后端未启动" })).toBeVisible();
  await expect(page.getByText("wequant serve").first()).toBeVisible();
});

test("关于 needs no backend: the version and the third-party licenses", async ({ page }) => {
  await page.goto(process.env.WQ_NOAPI_URL ?? "http://127.0.0.1:4180/");
  await page.getByRole("link", { name: /^关于 WeQuant · 版本 \d+\.\d+\.\d+/ }).click();
  await expect(page).toHaveURL(/#\/about$/);
  await expect(page.getByRole("heading", { name: "关于 WeQuant 微框" })).toBeVisible();
  const licenses = page.getByRole("region", { name: "第三方组件的许可证" }).getByLabel("第三方组件的许可证");
  await expect(licenses).toContainText("# WeQuant: third-party licenses");
  // MPL-2.0 section 3.2: the one MPL-2.0 crate in the executable, its exact version and where its source is.
  await expect(licenses).toContainText(/- option-ext \d+\.\d+\.\d+: https:\/\/crates\.io\/crates\/option-ext\//);
  await expect(licenses).toContainText("| react |");
});
