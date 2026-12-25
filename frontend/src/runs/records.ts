// What the desktop app says of a run's record beyond its numbers: where it is from, whether the rules have changed
// since, why it cannot be checked by running it again, and the files it cannot open as a run. Python answers with none of
// these fields. Only selection of what the backend returned.
import type { RunRow, RunsPage, UnreadableRun } from "../api/types.gen";

/** Why a run is not to be checked by running it again: python, converted from the Python version, whose data is not
 * here; outdated, the rules have changed since; gone, its data version is not kept any more. */
export type NoRerun = "python" | "outdated" | "gone";

/** The first of the reasons that holds, in the backend's order; null: it can be run again. */
export const noRerun = (r: Pick<RunRow, "rerunnable" | "from_python" | "outdated">): NoRerun | null =>
  r.rerunnable ? null : r.from_python ? "python" : r.outdated ? "outdated" : "gone";

export const unreadableRuns = (runs: RunsPage | undefined): UnreadableRun[] => runs?.unreadable ?? [];

/** What stands for the name of a run's data version without one: Python gives none once the version is deleted, the app
 * only where the record never had it. app: null, not known yet which of them answers. */
export const noVersionName = (app: boolean | null): string => (app === null ? "—" : app ? "不知道" : "已清理");
