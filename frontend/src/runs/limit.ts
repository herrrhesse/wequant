// By how much the desktop app's run archive is over its limit, and whether the next clean-up brings it below. Only a
// comparison of the numbers storage_usage returned.
import type { StorageUsage } from "../api/types.gen";

/** fits: what goes brings it to the limit; still: it goes, and the archive stays over it; none: there is nothing that
 * goes by itself, all of it is kept or does not read. */
export interface OverLimit {
  bytes: number;
  then: "fits" | "still" | "none";
}

/** null: within the limit, or nothing is cleaned up for now (runs_kept says why). */
export function overLimit(u: Pick<StorageUsage, "runs" | "runs_limit" | "free_runs" | "runs_kept">): OverLimit | null {
  const bytes = u.runs - u.runs_limit;
  if (bytes <= 0 || u.runs_kept) return null;
  return { bytes, then: u.free_runs === 0 ? "none" : u.free_runs < bytes ? "still" : "fits" };
}
