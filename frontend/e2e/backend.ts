// A page takes the backend for the desktop app's or for the Python version's by its settings (src/api/app.ts). These
// tell it to be one of the two whichever answers, so that what only one of them has is tested against both.
import type { Page } from "@playwright/test";

const told = (page: Page, keep: (real: number | null) => number | null) =>
  page.route("**/api/settings_show", async (route) => {
    const res = await route.fetch();
    const real = (await res.json()) as { keep_versions: number | null };
    await route.fulfill({ response: res, json: { ...real, keep_versions: keep(real.keep_versions) } });
  });

/** The App's pages ask for the versions by their roles, which the Python version does not have: it is given none. */
export const noVersions = (page: Page) =>
  page.route("**/api/data_versions", async (route) => {
    const res = await route.fetch();
    await (res.status() === 404 ? route.fulfill({ json: { state: "s", versions: [], rolled_back_from: null, no_candidate: null } }) : route.fulfill({ response: res }));
  });

export async function asApp(page: Page) {
  await noVersions(page);
  await told(page, () => null);
}
export const asPython = (page: Page) => told(page, (real) => real ?? 5);
