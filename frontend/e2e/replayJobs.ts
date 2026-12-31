// Background jobs replayed in the browser: a test says which there are and changes them as it goes, so nothing is
// downloaded or computed, and it holds against both versions.
import type { Page } from "@playwright/test";

export interface Job {
  id: number;
  kind: string;
  state?: "queued" | "running" | "succeeded" | "failed" | "cancelled";
  home?: string | null;
  fraction?: number;
  stage?: string;
  params?: Record<string, string | number>;
  text?: string;
  position?: number | null;
  request?: object;
  error?: object | null;
  /** Why it waits for BaoStock or was stopped by it, and what there is all the same: the desktop app's. */
  source?: { kind: string; number: string | null; next_at: string | null; until: string | null; tries: number; missing?: object };
  kept?: { stocks: number | null; of: number | null; first_day: string | null; last_day: string | null };
  ended_at?: string | null;
  /** Started by itself: the desktop app's. */
  auto?: boolean;
}
/** The App passes over news no newer than what it has. */
let seq = 0;
const info = (j?: Job) => ({
  state: "running", request: {}, data_version: null, data_version_name: null, position: null, fraction: 0.4, stage: j?.state === "queued" ? "queued" : "start", params: {}, text: "", error: null,
  created_at: "2026-12-14T10:00:00", started_at: "2026-12-14T10:00:01", ended_at: null, seq: ++seq, ...j,
});
export const refusal = (exit: number, name: string, code: string, hint: string) => ({ exit, name, message: code, detail: [{ code, message: code, loc: [], path: [], position: null, hint }], complete: true });
/** A history or widening that stops for an update or a backtest, or waits for it: the stage, as the backend says it. */
export const givingWay = (what: "补" | "扩大", first: "更新到今天" | "回测" = "更新到今天") => ({ stage: "giving_way", params: { first, what }, text: `先${first}，做完接着${what}` });
export const UNREADABLE = "记录结果的文件坏了或读不了。任务本身已经做完，不用重做；更新或建库的数据以数据页为准";
export const unreadable = { status: 404, json: refusal(3, "NOT_FOUND", "job_result_unreadable", UNREADABLE) };
export const ANOTHER = "另一个 WeQuant 正在运行后台任务，请等它做完，或者到那个窗口里操作";
export const another = { status: 422, json: refusal(2, "USAGE", "no_job_queue", ANOTHER) };

/** Answers the job operations from these jobs, which a test changes as it goes; started: what jobs_start answers. */
export async function replay(page: Page, jobs: Job[], started?: (body: { kind: string; request: object }) => Job) {
  const asked = { cancelled: [] as number[], tried: [] as number[], started: [] as { kind: string; request: object }[] };
  const of = (id: number) => info(jobs.find((j) => j.id === id)!);
  await page.route("**/api/jobs_list", (r) => r.fulfill({ json: { jobs: jobs.map(info) } }));
  await page.route("**/api/jobs_show", (r) => r.fulfill({ json: of(r.request().postDataJSON().id) }));
  await page.route(/\/api\/jobs\/\d+\/events\?/, (r) => {
    const id = Number(/jobs\/(\d+)\//.exec(r.request().url())![1]);
    return r.fulfill({ headers: { "content-type": "text/event-stream" }, body: `event: job\ndata: ${JSON.stringify(of(id))}\n\n` });
  });
  await page.route("**/api/jobs_cancel", (r) => {
    const { id } = r.request().postDataJSON() as { id: number };
    asked.cancelled.push(id);
    Object.assign(jobs.find((j) => j.id === id)!, { state: "cancelled", position: null });
    return r.fulfill({ json: of(id) });
  });
  await page.route("**/api/jobs_try_now", (r) => {
    const { id } = r.request().postDataJSON() as { id: number };
    asked.tried.push(id);
    return r.fulfill({ json: of(id) });
  });
  await page.route("**/api/jobs_start", (r) => {
    const body = r.request().postDataJSON() as { kind: string; request: object };
    asked.started.push(body);
    const job = started!(body);
    jobs.unshift(job);
    return r.fulfill({ json: info(job) });
  });
  return asked;
}
