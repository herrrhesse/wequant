// The strategy opened last on 策略 (its id): 策略 opens it again, and 回测 and 选股 choose it where nothing else says
// which one is meant.
import type { StrategyInfo } from "../api/types.gen";

export const LAST = "wequant.strategy.last";

export function readLast(): string | null {
  try {
    return localStorage.getItem(LAST);
  } catch {
    return null;
  }
}

/** Among these, the one opened last, else the first. */
export const lastOr = (active: StrategyInfo[]): string | null => (active.find((s) => s.id === readLast()) ?? active[0])?.id ?? null;
