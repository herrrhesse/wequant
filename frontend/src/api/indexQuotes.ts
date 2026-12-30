// The quotes of the indexes the pages name (沪深300, 中证500), of the last days: 今日 shows them, and a backtest is offered
// only the benchmarks that have some. Data imported from the user's own files has none until its first update.
import { useCall } from "./client";

export const QUOTED: [string, ...string[]] = ["000300.SH", "000905.SH"];

/** missing: the indexes without quotes, null until that is known. */
export function useIndexQuotes() {
  const status = useCall("data_status", {});
  const last = status.data?.last_trade_date ?? null;
  const start = last ? new Date(Date.parse(`${last}T00:00:00Z`) - 100 * 864e5).toISOString().slice(0, 10) : null;
  const bars = useCall("data_index_bars", start ? { codes: QUOTED, start, end: last } : null);
  const missing = bars.data ? QUOTED.filter((c) => !bars.data.rows.some((r) => r.code === c)) : null;
  return { status, last, bars, waiting: start !== null && bars.isPending, missing };
}
