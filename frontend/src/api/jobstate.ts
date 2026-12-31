// What a background job's state means for the page: whether it is still going (progress and "取消" show) and
// whether a new one can be started (the start button is enabled again once the job has ended in any way).
import type { JobInfo } from "./types.gen";

export interface JobView {
  /** Queued or running: show progress and cancel. */
  active: boolean;
  /** Nothing in progress: the start button can be used. */
  canStart: boolean;
  /** Ended by the user's cancel. */
  cancelled: boolean;
}

/** The job has ended, in any way. */
export const finished = (j: JobInfo | null | undefined) => !!j && (j.state === "succeeded" || j.state === "failed" || j.state === "cancelled");

/** The kinds that keep what was fetched when they are stopped, and carry on from there. */
export const CARRIES_ON = ["data_build", "data_backfill", "data_extend", "data_fill"];

/** The job of these that is at work, else the one whose turn is next; null when all have ended. By their places in the
 * queue: an update goes before jobs started earlier, so neither the numbers nor the list's order says it. */
export const current = (jobs: JobInfo[]): JobInfo | null =>
  jobs.filter((j) => !finished(j)).reduce<JobInfo | null>((a, j) => (!a || (j.position ?? 0) < (a.position ?? 0) ? j : a), null);

/** Whether a data update goes before the job, which stops for it and goes on by itself once it is done: the history, the
 * widening and the filling of gaps of the App, whose jobs name their data folder. In the Python version the update cannot start meanwhile. */
export const givesWay = (j: Pick<JobInfo, "kind" | "home">) => j.home != null && ["data_backfill", "data_extend", "data_fill"].includes(j.kind);

/** Whether the job works on the data folder in use (setup_status' home). A job stays with its folder when another one is
 * chosen. One that names none (the Python version's) is of the folder in use; one that names one is not while the
 * folder in use has not been read (null). */
export const isHere = (j: Pick<JobInfo, "home">, here: string | null) => j.home == null || j.home === here;

/** The last one of its kind that was started, over or not; not by the order of the list. */
export const newest = (jobs: readonly JobInfo[], kind: JobInfo["kind"]): JobInfo | null =>
  jobs.filter((j) => j.kind === kind).reduce<JobInfo | null>((a, j) => (!a || j.id > a.id ? j : a), null);

/** The new data folder, once a move that is not over yet uses it: its jobs name it from then on, and the page may not have
 * read which folder is in use since. */
export const movedTo = (jobs: readonly JobInfo[]): string | null => jobs.find((j) => j.kind === "data_relocate" && !finished(j) && j.home != null && j.request.to === j.home)?.home ?? null;

/** How long after an update the jobs end that end with it. */
const TOGETHER = 2000;

/** The newest update of the folder in use, once it has ended, and what stopped for it and did not go on: another program
 * took the login, so they fail right after the update, whose own error says no more than that. What went on fails later, if
 * at all. Nothing once the user has carried it on (a newer job does the same) or updated again; past: the jobs that had
 * ended before WeQuant was opened, of which nothing is said any more. */
export function stoppedFor(jobs: JobInfo[], here: string | null, past: ReadonlySet<number>): { update: JobInfo; stopped: JobInfo[] } | null {
  const updates = jobs.filter((j) => j.kind === "data_update" && isHere(j, here));
  const update = updates.reduce<JobInfo | null>((a, j) => (!a || j.id > a.id ? j : a), null);
  if (!update?.ended_at || past.has(update.id)) return null;
  const end = Date.parse(update.ended_at);
  const stopped = jobs.filter((j) => {
    if (!givesWay(j) || j.state !== "failed" || !j.ended_at) return false;
    const after = Date.parse(j.ended_at) - end;
    return after >= 0 && after <= TOGETHER && !jobs.some((k) => k.kind === j.kind && k.home === j.home && k.id > j.id);
  });
  return stopped.length > 0 ? { update, stopped } : null;
}

export function jobView(job: Pick<JobInfo, "state"> | null | undefined): JobView {
  const active = !!job && (job.state === "queued" || job.state === "running");
  return { active, canStart: !active, cancelled: job?.state === "cancelled" };
}
