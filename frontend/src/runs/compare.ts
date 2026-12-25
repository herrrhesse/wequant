// What two runs differ in beyond their numbers (the settings, the sell rules) and what a run is called. Only
// selection and wording of what the backend returned: no number here is computed (D20/F6).
import { MODEL_DEFAULTS } from "../api/contract.gen.ts";
import type { ConditionSpec, ExecutionSpec, RunDetail, SavedRef, SellSpec } from "../api/types.gen";
import { runs } from "../i18n/runs.zh.ts";
import { formulaOf } from "../strategy/formula.ts";
import { noVersionName } from "./records.ts";

/** The backtest settings by the names the 新建回测 form gives them (labels has none for these). */
export const SETTING_NAMES = {
  range: "区间",
  cash: "初始资金",
  benchmark: "基准",
  price: "成交价",
  commission_rate: "佣金率",
  min_commission: "最低佣金（元）",
  slippage_bps: "滑点（基点）",
  delisting: "退市处理",
} as const;
export const PRICE_NAMES = { open: "开盘价", close: "收盘价" } satisfies Record<NonNullable<ExecutionSpec["price"]>, string>;
export const NO_BENCHMARK = "不设基准";

/** A difference between run A and run B, as shown. */
export interface DiffRow {
  name: string;
  a: string;
  b: string;
}

/** A value's name; a value without one (from a newer version, say) as it is, never blank. */
export const named = (names: Readonly<Record<string, string>>, value: unknown): string => names[String(value)] ?? String(value);

/** The words the comparison takes from elsewhere: a labels section's label for a code, an index's name. */
export interface Words {
  of: (section: "sell_modes" | "strategy_fields", code: string) => string;
  index: (code: string) => string;
}

type Settings = Pick<RunDetail, "start" | "end" | "cash" | "benchmark" | "execution">;

/** The settings two runs differ in (range, cash, benchmark, price, commission, slippage, delisting), only those. */
export function settingsDiff(a: Settings, b: Settings, w: Words): DiffRow[] {
  const ex = (r: Settings) => ({ ...(MODEL_DEFAULTS.ExecutionSpec as Record<string, unknown>), ...r.execution }) as Record<string, unknown>;
  const fields: [keyof typeof SETTING_NAMES, (r: Settings) => string][] = [
    ["range", (r) => `${r.start} 至 ${r.end}`],
    ["cash", (r) => `${r.cash.toLocaleString("zh-CN")} 元`],
    ["benchmark", (r) => (r.benchmark ? w.index(r.benchmark) : NO_BENCHMARK)],
    ["price", (r) => named(PRICE_NAMES, ex(r).price)],
    ["commission_rate", (r) => String(ex(r).commission_rate)],
    ["min_commission", (r) => String(ex(r).min_commission)],
    ["slippage_bps", (r) => String(ex(r).slippage_bps)],
    ["delisting", (x) => named(runs.delistingModes, ex(x).delisting)],
  ];
  return fields.flatMap(([key, shown]) => {
    const [x, y] = [shown(a), shown(b)];
    return x === y ? [] : [{ name: SETTING_NAMES[key], a: x, b: y }];
  });
}

type Origin = Pick<RunDetail, "store_version" | "data_version_name" | "from_python" | "outdated">;

/** What two runs differ in though their settings and strategies are alike: the data they read, and whether the rules
 * have changed since one of them. Two versions that read the same (both deleted, say) are told apart by their numbers;
 * a version of the Python version's is another one than the app's of the same name. app: the desktop app's runs. */
export function recordDiff(a: Origin, b: Origin, app: boolean | null): DiffRow[] {
  const rows: DiffRow[] = [];
  const [na, nb] = [a.data_version_name, b.data_version_name];
  if (a.store_version !== b.store_version || !a.from_python !== !b.from_python || (na !== null && nb !== null && na !== nb)) {
    const shown = (r: Origin) => (r.from_python ? `Python 版的${r.data_version_name ? ` ${r.data_version_name}` : ""}` : (r.data_version_name ?? noVersionName(app)));
    const [x, y] = [shown(a), shown(b)];
    const number = (r: Origin) => (x === y ? `（编号 ${r.store_version}）` : "");
    rows.push({ name: "数据版本", a: x + number(a), b: y + number(b) });
  }
  if (!a.outdated !== !b.outdated) rows.push({ name: "算法", a: a.outdated ? "旧规则" : "新规则", b: b.outdated ? "旧规则" : "新规则" });
  return rows;
}

const SELL_FIELDS = ["mode", "stop_loss", "take_profit", "trailing_stop", "max_hold_days", "sell_when", "keep_when", "keep_over_stops", "min_hold_days", "cooldown_days"] as const;
type SellField = (typeof SELL_FIELDS)[number];

const ratio = (v: unknown) => (v == null ? "不设" : `${Number(((v as number) * 100).toPrecision(6))}%`);
const days = (v: unknown) => (v == null || v === 0 ? "不设" : `${v as number} 个交易日`);
const condition = (v: unknown) => {
  const c = v as ConditionSpec | null;
  return c ? `${c.name}${c.enabled === false ? "（未启用）" : ""}` : "不设";
};

/** The sell rules two strategies differ in (strategy_summary does not describe them), only those, by labels' names. */
export function sellDiff(a: SellSpec | null | undefined, b: SellSpec | null | undefined, w: Words): DiffRow[] {
  const full = (s: SellSpec | null | undefined) => ({ ...(MODEL_DEFAULTS.SellSpec as SellSpec), ...(s ?? {}) }) as Record<SellField, unknown>;
  const [x, y] = [full(a), full(b)];
  const shown: Record<SellField, (v: unknown) => string> = {
    mode: (v) => w.of("sell_modes", String(v)),
    stop_loss: ratio,
    take_profit: ratio,
    trailing_stop: ratio,
    max_hold_days: days,
    sell_when: condition,
    keep_when: condition,
    keep_over_stops: (v) => (v ? "是" : "否"),
    min_hold_days: days,
    cooldown_days: days,
  };
  return SELL_FIELDS.flatMap((field) => {
    if (JSON.stringify(x[field]) === JSON.stringify(y[field])) return [];
    let [sa, sb] = [shown[field](x[field]), shown[field](y[field])];
    // Two formulas of one name that say different things: their texts when they have them.
    if (sa === sb) {
      const text = (v: unknown) => formulaOf((v as ConditionSpec | null)?.expr)?.text;
      const [ta, tb] = [text(x[field]), text(y[field])];
      [sa, sb] = ta && tb ? [`${sa}：${ta}`, `${sb}：${tb}`] : [`${sa}（条件不同）`, `${sb}（条件不同）`];
    }
    return [{ name: w.of("strategy_fields", `sell.${field}`), a: sa, b: sb }];
  });
}

/** How many saved strategies a run's name lists before it counts the rest. */
const NAMED = 2;

/** A run by the saved strategies with its content: every one, since nothing records which of them started it (none
 * is guessed); past two, the rest counted. 未保存的策略 when none of them is saved (or kept) any more. */
export function runName(saved: SavedRef[], names: Map<string, string>): string {
  const all = [...new Set(saved.map((s) => s.id))].flatMap((id) => (names.has(id) ? [names.get(id)!] : []));
  if (!all.length) return "未保存的策略";
  if (all.length === 1) return all[0]!;
  const shown = all.slice(0, NAMED).join("、");
  return all.length > NAMED ? `${shown} 等 ${all.length} 个（内容相同）` : `${shown}（内容相同）`;
}
