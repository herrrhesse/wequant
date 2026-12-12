// With no backend behind the page, it says so (and never shows sample data).
import { expect, test } from "./fixtures";

// The no-API preview answers /api with its own 404 page (that is "unreachable"); Chrome logs that 404.
test.use({ allowConsole: [/status of 404/] });

test("without a backend the page says how to start it", async ({ page }) => {
  await page.goto(process.env.WQ_NOAPI_URL ?? "http://127.0.0.1:4180/");
  await expect(page.getByRole("alert", { name: "后端未启动" })).toBeVisible();
  await expect(page.getByText("wequant serve").first()).toBeVisible();
});

test("关于 needs no backend: the foot link opens the version and the third-party licenses, read only then", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("THIRD-PARTY-LICENSES")) asked.push(r.url());
  });
  await page.goto(process.env.WQ_NOAPI_URL ?? "http://127.0.0.1:4180/");
  const link = page.getByRole("button", { name: /^关于 WeQuant · 版本 \d+\.\d+\.\d+$/ });
  await expect(link).toBeVisible();
  expect(asked).toEqual([]);

  await link.click();
  const dialog = page.getByRole("dialog", { name: "关于 WeQuant 微框" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("MIT 许可证");
  const licenses = dialog.getByLabel("第三方组件的许可证");
  await expect(licenses).toContainText("# WeQuant: third-party licenses");
  // MPL-2.0 section 3.2: the one MPL-2.0 crate in the executable, its exact version and where its source is.
  await expect(licenses).toContainText(/- option-ext \d+\.\d+\.\d+: https:\/\/crates\.io\/crates\/option-ext\//);
  await expect(licenses).toContainText("| react |");
  expect(asked).toHaveLength(1);
  await expect(page).not.toHaveURL(/about/);

  // Closed with 关闭, Escape, × or a click outside.
  await dialog.getByRole("button", { name: "关闭" }).last().click();
  await expect(dialog).toBeHidden();
  await link.click();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await link.click();
  await dialog.getByRole("button", { name: "关闭" }).first().click();
  await expect(dialog).toBeHidden();
  await link.click();
  await page.mouse.click(5, 5);
  await expect(dialog).toBeHidden();
});
