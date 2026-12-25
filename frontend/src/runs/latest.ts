// The newest backtests as 我的策略 and 回测 read them (runs_list, in one answer), and what a strategy without one among
// them is said to be: not run yet only if they are all there are.
import type { RunsPage } from "../api/types.gen";
import { unreadableRuns } from "./records.ts";

/** The most runs_list gives at once. */
export const NEWEST_RUNS = { limit: 500 };

/** More runs are kept than were read. */
export const olderLeft = (runs: RunsPage): boolean => runs.total > runs.rows.length;

/** Of a strategy that none of the runs read is of; one that does not read could be its. */
export const noRunOf = (runs: RunsPage): string =>
  olderLeft(runs) ? `最近 ${runs.rows.length} 次回测里没有这个策略` : unreadableRuns(runs).length > 0 ? "能读出来的记录里没有这个策略" : "这个策略还没有回测过";
