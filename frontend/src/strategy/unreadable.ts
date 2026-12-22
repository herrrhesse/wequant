// The saved strategies whose files do not read. The App's strategy_list leaves them out of `rows` and names them in a
// field of its own, absent when there are none (and always from Python), so that no page takes them for deleted.
import type { StrategyList } from "../api/types.gen";

export interface Unreadable {
  id: string;
  name: string | null;
  code: "hash_mismatch" | "bad_file";
  /** Why, in the backend's words. */
  hint: string;
}

/** Written here until the backend's contract has the field: then types.gen's StrategyList replaces this type. */
type ListWithUnreadable = StrategyList & { unreadable?: Unreadable[] };

export function unreadableOf(list: StrategyList | undefined): Unreadable[] {
  return (list as ListWithUnreadable | undefined)?.unreadable ?? [];
}

/** What such a strategy is called: its id when its name does not read either. */
export const unreadableName = (u: Unreadable): string => u.name || u.id;

/** Every saved strategy's name by id, those that do not read too: their backtests keep their name. */
export function strategyNames(list: StrategyList | undefined): Map<string, string> {
  return new Map([...unreadableOf(list).map((u) => [u.id, unreadableName(u)] as const), ...(list?.rows ?? []).map((s) => [s.id, s.name] as const)]);
}
