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

/** The kinds that download from BaoStock, which takes one connection at a time. */
export const DOWNLOADS = ["data_build", "data_update", "data_backfill", "data_extend"];

/** The kinds that keep what was fetched when they are stopped, and carry on from there. */
export const CARRIES_ON = ["data_build", "data_backfill", "data_extend"];

/** Whether the job works on the data folder in use (setup_status' home). A job stays with its folder when another one is
 * chosen. One that names none (the Python version's) is of the folder in use; one that names one is not while the
 * folder in use has not been read (null). */
export const isHere = (j: Pick<JobInfo, "home">, here: string | null) => j.home == null || j.home === here;

export function jobView(job: Pick<JobInfo, "state"> | null | undefined): JobView {
  const active = !!job && (job.state === "queued" || job.state === "running");
  return { active, canStart: !active, cancelled: job?.state === "cancelled" };
}
