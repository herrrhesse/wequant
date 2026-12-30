// What the pages say of a simulated holding (Holdings of a screen with simulate): why it is sold or kept, and the next
// rebalance day. The picks page and the today page say the same.
import type { HoldingRow, Holdings, StrategySpec } from "../api/types.gen";
import type { useLabels } from "../labels";
import { cnDate } from "../text";
import { ruleWords, sellIsDefault, sellOf } from "./formula";

type Labels = ReturnType<typeof useLabels>;

/** Why it is sold: the rule that marked it (its value against its setting), or the rebalance leaving it out; why a kept
 * one is not sold when a rule fired: the keep formula holding it back; "" for one simply kept. */
export function heldWhy(L: Labels, x: HoldingRow): string {
  if (x.action === "sell") {
    if (x.cause === "rebalance") return "调仓时不再入选";
    if (x.cause === "market") return "大盘条件不满足，全部卖出";
    const r = x.rules.find((c) => c.rule === x.cause);
    return [L.of("sell_rules", x.cause), r ? ruleWords(r) : ""].filter(Boolean).join("：");
  }
  const held = x.rules.find((c) => c.blocked_by === "keep");
  return held ? `${L.of("sell_rules", held.rule)}：${ruleWords(held)}，被${L.of("sell_rules", "keep_formula") || "不卖公式"}挡住` : "";
}

/** "下一个调仓日是10月23日（按工作日估算，节假日可能调整）。"; "" where none is known. */
export function nextRebalance(next: Holdings["next_rebalance"] | undefined): string {
  return next ? `下一个调仓日是${cnDate(next.date)}${next.source === "estimated" ? "（按工作日估算，节假日可能调整）" : ""}。` : "";
}

/** The picks of such a strategy depend on what is held: a sell rule, a 大盘条件 that sells or 持有到第几名 keeps a stock the ranks alone would
 * not, so they are asked for with the simulated holdings. */
export function picksByHoldings(spec: StrategySpec): boolean {
  const { market } = spec;
  return !!spec.hold_rank || !sellIsDefault(sellOf(spec)) || (!!market && market.enabled !== false && market.otherwise === "sell_all");
}
