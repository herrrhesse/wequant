// How a data problem's proposed handling reads: the backend gives codes (take: what to keep; fields: the bar columns
// it decides) and no names for them (labels has none). The names here are for display only, in one place: the
// handling by the backend's documented take values (wequant/data/merge/resolutions.py), the columns by the Chinese
// that formula_vocab already gives each field. A code not named stays as it is: nothing is guessed.
import type { FormulaField } from "../../api/types.gen";

/** What each take value does, as the suggestion says it. */
export const TAKE_WORDS: Record<string, string> = {
  baostock: "采用 BaoStock 的数据",
  seed: "保留本地原有的数据",
  null: "成交额记为空，K 线保留",
  no_bar: "这一天不生成 K 线",
  corrected: "采用核实记录里的值",
  undetermined: "还不能判断，需要更多证据",
};

/** The bar columns by formula_vocab's own words: the start of each field's description (收盘价 of "收盘价，不复权：…"). */
export function fieldNames(fields: readonly Pick<FormulaField, "form" | "description">[]): Map<string, string> {
  const names = new Map<string, string>();
  for (const f of fields) {
    const head = f.description.split(/[，：]/)[0]?.trim();
    if (typeof f.form === "string" && head && !names.has(f.form)) names.set(f.form, head);
  }
  return names;
}

/** The suggestion: what the take does and the columns it decides, by name where there is one, else the code. */
export function suggestion(take: string, fields: readonly string[], names: Map<string, string>): string {
  const what = TAKE_WORDS[take] ?? `采用 ${take}`;
  return fields.length ? `${what}（${fields.map((f) => names.get(f) ?? f).join("、")}）` : what;
}
