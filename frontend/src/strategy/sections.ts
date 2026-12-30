// The strategy page's six sections, for the line in the bar that stays at the top: which of them the strategy uses, and
// in which something is to be corrected.
import type { StrategySpec } from "../api/types.gen";
import { sellOf } from "./formula.ts";
import type { Loc } from "./locate.ts";
import { isGroup } from "./model.ts";

export const SECTIONS = ["scope", "filters", "factors", "trade", "sell", "market"] as const;
export type SectionId = (typeof SECTIONS)[number];

/** Where each part of a strategy is set on the page; what is not named here is 交易与仓位's. */
const OF: Record<string, SectionId> = { pool: "scope", universe: "scope", filters: "filters", factors: "factors", sell: "sell", market: "market" };

const on = (c: { enabled?: boolean } | null | undefined) => !!c && c.enabled !== false;

/** 范围 and 交易与仓位 always say something; the others are in use once something is set in them. */
function used(spec: StrategySpec, id: SectionId): boolean {
  const s = sellOf(spec);
  if (id === "filters") return (spec.filters ?? []).some((f) => on(f) && (!isGroup(f) || f.conditions.some(on)));
  if (id === "factors") return (spec.factors ?? []).some(on);
  if (id === "sell") return s.mode === "rules" || [s.stop_loss, s.take_profit, s.trailing_stop, s.max_hold_days, s.min_hold_days].some((v) => v != null) || !!s.cooldown_days || on(s.sell_when) || on(s.keep_when);
  return id === "market" ? on(spec.market) : true;
}

export interface SectionState {
  id: SectionId;
  used: boolean;
  wrong: number;
}

/** locs: where the backend found something wrong, inside the strategy. */
export function sectionStates(spec: StrategySpec, locs: Loc[]): SectionState[] {
  const at = locs.map((l) => (l.length ? (OF[String(l[0])] ?? "trade") : null));
  return SECTIONS.map((id) => ({ id, used: used(spec, id), wrong: at.filter((x) => x === id).length }));
}
