// Fewer stocks picked than the strategy holds: each keeps its share of the whole, so part of the money stays idle.
import type { StrategySpec } from "../api/types.gen";

export function TooFew({ spec, picked }: { spec: StrategySpec; picked: number }) {
  const most = spec.top_n;
  if (!most || picked === 0 || picked >= most) return null;
  return (
    <span className="warnbox" role="note" aria-label="入选不够">
      要持有 {most} 只，只选出 {picked} 只。仓位按 {most} 份来分，空出来的 {most - picked} 份留作现金。
    </span>
  );
}
