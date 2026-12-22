// Saved strategies archived (put away, their files kept) and not. Pages read the whole list, archived included, so that a
// link to an archived one, and its backtests, keep its name; only those not archived are offered to choose from.
import type { StrategyInfo, StrategyList } from "../api/types.gen";

/** The request for every saved strategy: one for all pages, so they share the answer. */
export const EVERY = { archived: true } as const;

export const activeOf = (list: StrategyList | undefined): StrategyInfo[] => (list?.rows ?? []).filter((s) => !s.archived);
export const archivedOf = (list: StrategyList | undefined): StrategyInfo[] => (list?.rows ?? []).filter((s) => s.archived);
