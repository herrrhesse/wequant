// The numbers of a strategy that 试几组参数 can try (the backend's backtest_sweep): where each is in the request, what the
// strategy page calls it, and its value as shown there. The numbers within the formulas are the backend's to find
// (strategy_numbers). The values go to it in its own units; the page turns units and names, nothing else.
import type { BacktestRequest, ConditionSpec, FactorSpec, StrategyNumber, StrategySpec, Warning } from "../api/types.gen";
import { sellOf } from "./formula.ts";
import { maDays } from "./market.ts";
import { autoName, factorMetric, isAuto, isGroup, metricName, namesIn, readCondition, uniqueName, UNIT_TEXT, writeCondition, type Row } from "./model.ts";

/** As a refusal's loc names a place in the request: ["strategy", "sell", "stop_loss"]. */
export type At = (string | number)[];

export interface Variable {
  key: string;
  at: At;
  /** What the strategy page calls it, with its unit: "持有（只）", "止损（%）". */
  name: string;
  /** Of a number within a formula: as the backend found it. */
  found?: StrategyNumber;
  /** Of those, where the user's name of the condition or factor has the number in it ("在 120 日均线之上"): that name with
   * another one. */
  named?: (shown: number) => string;
  /** Of those, the days of what the form built: its name says enough without the formula. */
  days?: boolean;
  /** Its value now, as shown; null: not set. */
  now: number | null;
  whole: boolean;
  /** Can be left unset, which null says. */
  optional: boolean;
  /** Set now, or always there: offered before the others. */
  used: boolean;
  toBackend: (shown: number) => number;
  toShown: (value: number) => number;
  /** With a value as shown, in words: "持有 5 只", "止损 8%". within: the strategy with the value in it, whose condition is
   * named by the form after all its numbers. */
  say: (shown: number | null, within: StrategySpec) => string;
}

/** The most groups the backend tries at once. */
export const MOST_GROUPS = 30;

const clean = (v: number) => Number(v.toPrecision(12));
const PERIODS = { day: "交易日", week: "周", month: "月" } as const;

type Named = { whole?: boolean; optional?: boolean; used?: boolean; pct?: boolean; say?: Variable["say"] };

const UNSET = "不设";
/** The name as it is, for one with words of the user's in it. */
const after = (name: string) => (v: number | null) => `${name} ${v ?? UNSET}`;
/** A name of this page's, its explanation left out and its unit after the value. */
function spoken(name: string): Variable["say"] {
  const [, what = name, unit = ""] = /^([^：（]*)(?:：[^（]*)?(?:（(.+)）)?$/.exec(name) ?? [];
  if (unit === "万分之几") return (v) => `${what}万分之 ${v}`;
  const counted = unit === "交易日" || unit === "月" ? `个${unit}` : unit;
  return (v) => `${what} ${v === null ? UNSET : `${v}${counted === "%" ? "%" : counted && ` ${counted}`}`}`;
}

function plain(at: At, name: string, value: number | null | undefined, { whole = true, optional = false, used, pct = false, say = spoken(name) }: Named = {}): Variable {
  const scale = pct ? 0.01 : 1;
  const toShown = (v: number) => clean(v / scale);
  const now = value ?? null;
  return { key: at.join("."), at, name, now: now === null ? null : toShown(now), whole: whole && !pct, optional, used: used ?? now !== null, toBackend: (v) => clean(v * scale), toShown, say };
}

type Built = Exclude<Row, { custom: true }>;
const SIDE = { gt: "大于", lt: "小于", topn: "的前几只", toppct: "的前百分之几" } as const;

/** The number a condition of the form compares with; none of another one. */
function ofCondition(at: At, c: ConditionSpec): Variable[] {
  const row = readCondition(c.expr);
  if (row.custom) return [];
  const inner = c.expr as [string, unknown, number];
  const read = (v: number) => Number((readCondition([inner[0], inner[1], v] as ConditionSpec["expr"]) as Built).value);
  const auto = isAuto(c.name, autoName(row));
  const unit = row.mode === "topn" ? "只" : row.mode === "toppct" ? "%" : UNIT_TEXT[row.unit];
  const what = auto ? `${metricName(row.metric)}${row.mode === "topn" || row.mode === "toppct" ? (row.dir === "high" ? "最高" : "最低") : ""}${SIDE[row.mode]}` : c.name;
  const own: Variable = {
    key: at.join("."),
    at: [...at, "expr", 2],
    name: unit ? `${what}（${unit}）` : what,
    now: Number(row.value),
    whole: row.mode === "topn",
    optional: false,
    used: true,
    toBackend: (v) => (writeCondition({ ...row, value: String(v) }) as unknown as [string, unknown, number])[2],
    toShown: read,
    say: (v, spec) => (auto ? nameIn(spec, at) : `${c.name} ${v}${unit}`),
  };
  return [own];
}

const nameIn = (spec: StrategySpec, at: At) => (valueAt(spec, at.slice(1)) as { name: string }).name;

type Owner = { name?: string; expr?: unknown };

/** What the backend found in the formulas in use. In what the form built, only the days are left
 * for the user to try: its threshold is known already, and the others belong to the way it is written (fixed). */
function ofFormulas(spec: StrategySpec, numbers: StrategyNumber[], known: Set<string>): Variable[] {
  const found = numbers.flatMap((n) => {
    const { at } = n;
    const [, part, i] = at;
    const cut = at.indexOf("expr");
    const owner = (cut < 0 ? {} : valueAt(spec, at.slice(1, cut))) as Owner | undefined;
    if (!owner || n.fixed || known.has(at.join("."))) return [];
    const is = (whose: string, form: string | null = null, days = form !== null) => [{ n, whose, days, auto: form !== null && isAuto(owner.name ?? "", form) }];
    if (cut < 0) return is("权重公式");
    if (part === "market") return maDays(owner.expr) ? is("大盘均线", null, true) : is("大盘条件");
    if (part === "factors") return is(`因子“${owner.name}”`, ofFactor(owner as FactorSpec));
    const form = ofForm(owner as ConditionSpec);
    return is(part === "sell" && form === null ? (i === "sell_when" ? "卖出公式" : "不卖公式") : `条件“${owner.name}”`, form);
  });
  return found.map(({ n, whose, days, auto }) => {
    const alike = found.filter((x) => x.whose === whose && x.n.written === n.written && !x.days);
    const name = days ? `${whose}的天数` : `${whose}里的${alike.length > 1 ? `第 ${alike.findIndex((x) => x.n === n) + 1} 个` : ""} ${n.written}`;
    const owner = n.at.slice(0, n.at.indexOf("expr"));
    const named = auto || days || alike.length > 1 || owner.length < 2 ? undefined : withNumber((valueAt(spec, owner.slice(1)) as Owner).name ?? "", n.written);
    const say: Variable["say"] = (v, spec) => (auto ? nameIn(spec, owner) : named ? named(v!) : days ? `${name} ${v}` : `${name} 改为 ${v}`);
    return { ...plain(n.at, name, n.value, { whole: n.whole, say }), found: n, named, days };
  });
}

/** A name with another number in the place of this one, which it has once by itself; undefined: it has not. */
function withNumber(name: string, written: string): Variable["named"] {
  const parts = name.split(/(\d+(?:\.\d+)?)/);
  const at = parts.indexOf(written);
  return at < 0 || parts.indexOf(written, at + 1) >= 0 ? undefined : (v) => parts.map((p, i) => (i === at ? String(v) : p)).join("");
}

/** What can be tried for this strategy, what it uses first. numbers: those the backend finds within its formulas. */
export function variables(spec: StrategySpec, execution: BacktestRequest["execution"], numbers: StrategyNumber[] = []): Variable[] {
  const s = (k: string, ...rest: At): At => ["strategy", k, ...rest];
  const sell = sellOf(spec);
  const conditions: Variable[] = [];
  const add = (at: At, c: ConditionSpec | null | undefined) => c && c.enabled !== false && conditions.push(...ofCondition(at, c));
  (spec.filters ?? []).forEach((f, i) => (!isGroup(f) ? add(s("filters", i), f) : f.enabled !== false && f.conditions.forEach((c, j) => add(s("filters", i, "conditions", j), c))));
  add(s("sell", "sell_when"), sell.sell_when);
  add(s("sell", "keep_when"), sell.keep_when);
  const factors = (spec.factors ?? []).map((f, i) => ({ f, i })).filter(({ f }) => f.enabled !== false);
  const all = [
    plain(s("top_n"), "持有（只）", spec.top_n, { optional: true, used: true }),
    plain(s("every"), `调仓间隔（${PERIODS[spec.period ?? "week"]}）`, spec.every ?? 1),
    ...conditions,
    ...ofFormulas(spec, numbers, new Set(conditions.map((v) => v.at.join(".")))),
    plain(s("sell", "stop_loss"), "止损：较持仓成本下跌（%）", sell.stop_loss, { pct: true, optional: true }),
    plain(s("sell", "take_profit"), "止盈：较持仓成本上涨（%）", sell.take_profit, { pct: true, optional: true }),
    plain(s("sell", "trailing_stop"), "移动止损：较最高收盘价回落（%）", sell.trailing_stop, { pct: true, optional: true }),
    plain(s("sell", "max_hold_days"), "持满卖出（交易日）", sell.max_hold_days, { optional: true }),
    plain(s("sell", "min_hold_days"), "最短持有（交易日）", sell.min_hold_days, { optional: true }),
    plain(s("sell", "cooldown_days"), "卖出后几个交易日不买回", sell.cooldown_days ?? 0, { used: !!sell.cooldown_days }),
    plain(s("hold_rank"), "已持有的在前几名就继续持有", spec.hold_rank, { optional: true }),
    plain(s("backups"), "备选（只）", spec.backups ?? 0, { used: !!spec.backups }),
    plain(s("max_weight"), "单股上限（%）", spec.max_weight, { pct: true, optional: true }),
    plain(s("band"), "偏离阈值（%）", spec.band, { pct: true, optional: true }),
    plain(s("pool", "min_list_days"), "上市至少几个交易日", spec.pool?.min_list_days, { optional: true }),
    // The only factor's weight changes nothing.
    ...(factors.length > 1 ? factors.map(({ f, i }) => plain(s("factors", i, "weight"), `因子“${f.name}”的权重`, f.weight ?? 1, { whole: false, say: after(`因子“${f.name}”的权重`) })) : []),
    plain(["execution", "slippage_bps"], "滑点（万分之几）", execution?.slippage_bps ?? 0, { whole: false }),
  ];
  return [...all.filter((v) => v.used), ...all.filter((v) => !v.used)];
}

/** A value as typed and shown: "20", "不设". */
export const valueText = (shown: number | null): string => (shown === null ? UNSET : String(shown));

export interface Typed {
  values: (number | null)[];
  /** What is wrong with the text, for the user; null: nothing. */
  wrong: string | null;
}

/** The values typed for a number, as shown: "5, 10, 不设". */
export function readValues(text: string, of: Pick<Variable, "whole" | "optional">): Typed {
  const words = text.split(/[\s,，、;；]+/).filter(Boolean);
  const values: (number | null)[] = [];
  for (const word of words) {
    const v = word === UNSET ? null : Number(word.replace(/[%％]$/, ""));
    if (v === null && !of.optional) return { values, wrong: `这一项不能写“${UNSET}”` };
    if (v !== null && !Number.isFinite(v)) return { values, wrong: `“${word}”不是数字` };
    if (v !== null && of.whole && !Number.isInteger(v)) return { values, wrong: `“${word}”要填整数` };
    if (values.includes(v)) return { values, wrong: `“${word}”填了两次` };
    values.push(v);
  }
  return { values, wrong: values.length < 2 ? "至少填两个值才能比较" : null };
}

/** From one number to another by steps, both ends in: "5, 10, 15"; "" where that is not a range. No longer than what
 * can be tried at once and a few more, so that the page can say it is too many. */
export function range(from: number | null, to: number | null, step: number | null): string {
  if (from === null || to === null || step === null || step <= 0 || to < from) return "";
  const n = Math.min(Math.floor((to - from) / step + 1e-9) + 1, 100);
  return Array.from({ length: n }, (_, i) => clean(from + i * step)).join(", ");
}

function valueAt(root: unknown, at: At): unknown {
  return at.reduce<unknown>((x, k) => (x === null || x === undefined ? x : (x as Record<string | number, unknown>)[k]), root);
}

/** A group's strategy as the form would have written it: a condition or a factor named after its numbers, by the form or
 * by the user, is named after the new ones. The numbers are the backend's; before: the strategy they were tried on;
 * shown: the group's values. */
export function renamed(spec: StrategySpec, before: StrategySpec, vars: Pick<Variable, "at" | "named">[], shown: (number | null)[]): StrategySpec {
  const next = structuredClone(spec);
  for (const [i, { at, named }] of vars.entries()) {
    const cut = at.indexOf("expr");
    const where = at.slice(1, cut);
    const [old, now] = (cut < 0 ? [] : [valueAt(before, where), valueAt(next, where)]) as (ConditionSpec | undefined)[];
    const auto = at[1] === "factors" ? ofFactor : ofForm;
    const [was, form] = [old && auto(old), now && auto(now)];
    const is = named ? named(shown[i]!) : old && was && isAuto(old.name, was) ? form : null;
    if (!now || !is) continue;
    const others = namesIn(next);
    others.delete(now.name);
    now.name = uniqueName(is, others);
  }
  return next;
}

/** The name the form gives; null for what it did not build. */
function ofForm(c: ConditionSpec): string | null {
  const row = readCondition(c.expr);
  return row.custom ? null : autoName(row);
}
function ofFactor(f: FactorSpec): string | null {
  const m = factorMetric(f);
  return m && metricName(m);
}

/** A group in words, as a backtest of it is named: each value, and what two of them say together once. */
export const groupWords = (vars: Variable[], shown: (number | null)[], spec: StrategySpec): string[] => [...new Set(vars.map((v, i) => v.say(shown[i]!, spec)))];

/** The text a number of a formula stands in, to tell it from the others; null where the name says enough. */
export const within = (v: Variable): StrategyNumber | null => (v.found && !v.days ? v.found : null);
export const lineOf = (n: StrategyNumber): string => `${n.before}${n.written}${n.after}`;

/** Whether a group's values are the strategy's own of now. */
export const isNow = (values: (number | null)[], vars: Variable[]) => vars.every((v, i) => (values[i] === null ? v.now === null : v.now !== null && v.toShown(values[i]!) === v.now));

/** What every group warns of, to be said once. same: with the same numbers in each; else no group's stand for all. */
export function shared(groups: Warning[][]): { w: Warning; same: boolean }[] {
  const text = (w: Warning) => JSON.stringify([w.code, w.params]);
  return (groups[0] ?? [])
    .filter((w) => groups.every((g) => g.some((x) => x.code === w.code)))
    .map((w) => ({ w, same: groups.every((g) => g.some((x) => text(x) === text(w))) }));
}
