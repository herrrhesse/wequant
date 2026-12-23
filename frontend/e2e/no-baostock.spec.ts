// The browser tests never reach BaoStock, whatever a test forgets to answer itself: the run gives every Python program
// it starts a baostock that only raises (e2e/no-baostock, scripts/e2e.mjs). Builds, updates and the history run in a
// worker, a process of its own that takes nothing changed in the server's memory, so this starts a real build.
import { join } from "node:path";
import { expect, test } from "./fixtures";

const { WQ_EMPTY_URL: serve, WQ_EMPTY_HOME: home, WQ_E2E_SCRATCH: scratch, WQ_NO_BAOSTOCK: kept } = process.env;

test("a build that does reach the backend fails in its worker before any connection to BaoStock", async ({ request }) => {
  test.skip(!kept || !serve || !home || !scratch, "needs the Python serve of npm run e2e, which has no real baostock");
  const ask = async (op: string, data: object) => {
    const r = await request.post(`${serve}api/${op}`, { data });
    expect(r.status(), `${op}: ${await r.text()}`).toBe(200);
    return r.json();
  };
  // In a folder of its own: a failed build leaves files, and the first-run tests need theirs empty.
  await ask("data_use_home", { path: join(scratch!, "no-baostock"), empty_ok: true });
  let id = 0;
  try {
    ({ id } = await ask("jobs_start", { kind: "data_build", request: { years: 1, scope: { all: true } } }));
    let job = { state: "", error: null as { message: string } | null };
    await expect.poll(async () => (job = await ask("jobs_show", { id })).state, { timeout: 20_000 }).toMatch(/^(failed|succeeded|cancelled)$/);
    expect(job.state).toBe("failed");
    expect(job.error?.message).toContain("测试里不许连接 BaoStock");
  } finally {
    if (id) await request.post(`${serve}api/jobs_cancel`, { data: { id } }); // one still running would go on by itself
    await ask("data_use_home", { path: home!, empty_ok: true });
  }
});
