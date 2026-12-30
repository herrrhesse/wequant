// The one sentence where a strategy's 大盘条件 is not met on the day shown, above what it picks or holds. Where it has no
// value the backend's warning of that day says why, and what helps.
import type { MarketReading, Warning } from "../api/types.gen";
import { stateWords } from "../strategy/market";
import { WarningText } from "./WarningText";

/** The warnings MarketNote says. */
export const ofMarketDay = (w: Warning) => w.code.startsWith("market_day_");

/** of: a screen or a run's day; nothing where it has no such condition or the condition is met. */
export function MarketNote({ of, next }: { of: { market: MarketReading | null; warnings?: Warning[] } | null | undefined; next?: string }) {
  const words = stateWords(of?.market, next);
  const warning = of?.warnings?.find(ofMarketDay);
  return words ? (
    <span className="warnbox" role="note" aria-label="大盘条件">
      {warning ? <WarningText w={warning} /> : words}
    </span>
  ) : null;
}
