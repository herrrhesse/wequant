// The ready-made condition beside 剔除退市整理期. A stock delisted for its price, market value or volume has no such
// period, so that option does not keep it out; asking for a close of at least 1 yuan keeps out those whose price fell.
import type { ConditionSpec, StrategySpec } from "../api/types.gen";
import { isGroup, namesIn, uniqueName } from "./model.ts";

const FLOOR = 1;
export const PRICE_FLOOR = `收盘价不低于 ${FLOOR} 元`;

/** Whether a condition every stock must pass already asks for as much: one outside groups, or in a group that wants
 * all of its conditions. Its name does not count, as the user may have changed it. */
export function hasPriceFloor(spec: StrategySpec): boolean {
  const asks = ({ enabled, expr }: ConditionSpec) =>
    enabled !== false && Array.isArray(expr) && (expr[0] === "GE" || expr[0] === "GT") && expr[1] === "close" && typeof expr[2] === "number" && expr[2] >= FLOOR;
  return (spec.filters ?? []).some((f) => (isGroup(f) ? f.enabled !== false && (f.mode ?? "all") === "all" && f.conditions.some(asks) : asks(f)));
}

export function addPriceFloor(spec: StrategySpec): void {
  spec.filters = [...(spec.filters ?? []), { name: uniqueName(PRICE_FLOOR, namesIn(spec)), expr: ["GE", "close", FLOOR] }];
}
