// What a run's result does not say by its figures alone: that nothing was bought, that most orders failed, or that the
// money lay idle for long at the start. Read from the run's own counts and daily rows.
import type { RunDetail } from "../api/types.gen";

/** Trading days without a holding at the start of a run that are worth a word: a rebalance a month needs as many. */
const LONG = 30;

export type RunNote =
  | { kind: "none_picked" }
  | { kind: "no_orders" }
  | { kind: "nothing_filled"; orders: number; reason: string; count: number }
  | { kind: "most_rejected"; orders: number; rejected: number; reason: string; count: number }
  | { kind: "late_start"; from: string; days: number };

type Read = Pick<RunDetail, "orders" | "daily" | "warnings">;

/** The first that holds: each explains the ones after it. */
export function runNote({ orders, daily, warnings }: Read): RunNote | null {
  if (warnings.some((w) => w.code === "no_picks")) return { kind: "none_picked" };
  if (daily.length === 0) return null;
  if (orders.total === 0) return daily.every((d) => d.positions === 0) ? { kind: "no_orders" } : null;
  const [reason, count] = Object.entries(orders.rejected_by_reason).sort((a, b) => b[1] - a[1])[0] ?? ["", 0];
  if (orders.rejected === orders.total) return { kind: "nothing_filled", orders: orders.total, reason, count };
  if (orders.rejected * 2 > orders.total) return { kind: "most_rejected", orders: orders.total, rejected: orders.rejected, reason, count };
  const first = daily.findIndex((d) => d.positions > 0);
  return first > LONG ? { kind: "late_start", from: daily[first]!.date, days: first } : null;
}
