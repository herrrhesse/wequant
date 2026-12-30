// 大盘条件 (a strategy's market section): a condition on an index. 不买新的 looks at it when the strategy rebalances,
// 全部卖出 at every close. What the backend found for a day or a run, in the words of the pages; it decides, they say.
import type { MarketReading, MarketSpec, MarketSummary, StrategySpec } from "../api/types.gen";
import { show } from "../format.ts";
import { formulaExpr, formulaOf, type FormulaPeriod } from "./formula.ts";

type Asked = Pick<MarketReading, "name" | "text" | "period">;

/** null: the strategy has none, and is as one that never had. */
export function setMarket(spec: StrategySpec, m: MarketSpec | null) {
  if (m) spec.market = m;
  else delete spec.market;
}

/** What it starts as: the close above the average of 60 days. */
export const startMarket = (index: MarketSpec["index"]): MarketSpec => ({ index, expr: aboveMa(60), otherwise: "no_buys", enabled: true });

/** "收盘在 n 日均线之上", as the form writes it. */
export const aboveMa = (n: number): MarketSpec["expr"] => formulaExpr(`C > MA(C, ${n})`);

const ABOVE = /^\s*C(?:LOSE)?\s*>\s*MA\(\s*C(?:LOSE)?\s*,\s*(\d{1,4})\s*\)\s*$/i;
const maOf = (text: string): number | null => Number(ABOVE.exec(text)?.[1] ?? 0) || null;

/** The n of a condition that is that sentence, on days; null: another one, shown as its formula. */
export function maDays(expr: unknown): number | null {
  const f = formulaOf(expr);
  return f && (f.period ?? "day") === "day" ? maOf(f.text) : null;
}

const UNITS: Record<FormulaPeriod, string> = { day: "日", week: "周", month: "月" };
const PERIODS: Record<FormulaPeriod, string> = { day: "", week: "（周线）", month: "（月线）" };

function formula(m: Asked): string {
  const line = m.text.replace(/\s+/g, " ").trim();
  return `${line.length > 60 ? `${line.slice(0, 60)}…` : line}${PERIODS[m.period]}`;
}

/** "沪深300收盘在 60 日均线之上". */
export function conditionWords(m: Asked): string {
  const n = maOf(m.text);
  return n ? `${m.name}收盘在 ${n} ${UNITS[m.period]}均线之上` : `${m.name}满足 ${formula(m)}`;
}

const WHY: Record<NonNullable<MarketReading["reason"]>, (name: string) => string> = {
  no_bar: (name) => `这天没有${name}的日线`,
  too_few_bars: (name) => `${name}的日线还不够长`,
  no_value: () => "公式在这天没有结果",
};

/** What a day's says for the holdings and the picks; "" where it is met or the strategy has none. next: the day the
 * strategy trades on for it, in words. */
export function stateWords(m: MarketReading | null | undefined, next = "下一个交易日"): string {
  if (!m || m.holds === true) return "";
  if (m.holds === null) return `大盘条件算不出来：${WHY[m.reason ?? "no_value"](m.name)}。所以不买新的，也不因此卖出。`;
  const n = maOf(m.text);
  const why = `大盘条件不满足：${n ? `${m.name}没有收在 ${n} ${UNITS[m.period]}均线之上` : `${m.name}不满足 ${formula(m)}`}`;
  if (m.action === "sell_all") return `${why}，${next}全部卖出。`;
  if (m.action === "no_buys") return `${why}，${next}不买新的，手里的照常。`;
  return m.otherwise === "no_buys" ? `${why}。这天不是调仓日，到下一个调仓日收盘再看。` : `${why}，所以不买。`;
}

/** Whether a day's picks are empty for it, not for want of stocks. */
export const stopsBuying = (screen: { market?: MarketReading | null }): boolean => screen.market?.action != null;

/** How often a run found it not met. */
export function runWords(m: MarketSummary): string {
  const all = m.otherwise === "sell_all";
  const met = `大盘条件：${conditionWords(m)}，不满足时${all ? "全部卖出" : "不买新的"}。看了 ${show(m.days)} 个${all ? "交易日" : "调仓日"}，${m.not_met ? `${show(m.not_met)} 个不满足` : "都满足"}`;
  return `${met}${m.unknown ? `，${show(m.unknown.days)} 个算不出来（${m.unknown.start} 至 ${m.unknown.end}），那时也没有买` : ""}。`;
}

/** The spans as places among the run's days, for the chart: each to the day after its last, as a day alone has no width
 * and what was found at a close is traded the next day. */
export function bands(dates: string[], spans: { start: string; end: string }[]): [number, number][] {
  return spans.flatMap(({ start, end }) => {
    const from = dates.findIndex((d) => d >= start);
    const to = dates.filter((d) => d <= end).length - 1;
    return from < 0 || to < from ? [] : [[from, Math.min(to + 1, dates.length - 1)] as [number, number]];
  });
}
