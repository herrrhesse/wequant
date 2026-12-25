// The saved strategies whose files do not read. The App's strategy_list leaves them out of `rows` and names them in a
// field of its own, absent when there are none (and always from Python), so that no page takes them for deleted.
import type { StrategyList, UnreadableStrategy } from "../api/types.gen";

export const unreadableOf = (list: StrategyList | undefined): UnreadableStrategy[] => list?.unreadable ?? [];

/** Not damaged: a newer WeQuant saved it, and once this one is updated it reads. */
export const byNewer = (u: Pick<UnreadableStrategy, "code">): boolean => u.code === "saved_by_newer";

/** How many of them a newer WeQuant saved, and how many others there are. */
export const countOf = (us: UnreadableStrategy[]): [newer: number, others: number] => {
  const newer = us.filter(byNewer).length;
  return [newer, us.length - newer];
};

/** What such a strategy is called: its id when its name does not read either. */
export const unreadableName = (u: UnreadableStrategy): string => u.name || u.id;

/** Every saved strategy's name by id, those that do not read too: their backtests keep their name. */
export function strategyNames(list: StrategyList | undefined): Map<string, string> {
  return new Map([...unreadableOf(list).map((u) => [u.id, unreadableName(u)] as const), ...(list?.rows ?? []).map((s) => [s.id, s.name] as const)]);
}
