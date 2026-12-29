// Why a stock was left out, as 选股's table and the strategy page's 查股票 say it.
import type { MemberResult, Reject, ScreenResult, StrategySpec } from "../api/types.gen";
import { formulaWords, rejectFormulaValues } from "./formula.ts";
import { rejectWords } from "./model.ts";

/** What stopped the stock at its step; each condition of a group with what it read; "" where the backend says no more. */
export function why(x: Reject, spec: StrategySpec | null, r: ScreenResult): string {
  if (x.missing) return "缺数据";
  if (x.members) return x.members.map((m) => `${m.name} ${m.passed ? "✓" : "✗"} ${read(m, m.name, spec, r)}`.trimEnd()).join("；");
  // A scope step's own sentence, as in the judgment chain (e.g. 处于退市整理期（第 3/15 天）).
  return read(x, x.step, spec, r) || (x.note ?? "");
}

/** What the condition of that name read for the stock; "" when the backend gives no number. */
function read(x: Reject | MemberResult, name: string, spec: StrategySpec | null, r: ScreenResult): string {
  // A text formula: its parts (failed first) and numbers on the day, as the backend gives them.
  const fv = formulaWords(rejectFormulaValues(r, name, x.formula_values));
  if (fv.parts.length || fv.numbers.length) return [fv.parts.join(" · "), fv.numbers.length ? `（${fv.numbers.join(" · ")}）` : ""].join("");
  return rejectWords(spec, name, x);
}
