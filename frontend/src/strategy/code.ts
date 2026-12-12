// Code mode on the backend (S4.9): the check of the code (statically as it is typed, with a trial on the latest
// trading day on "检查"), the field reference and examples, and the strategy of the last code without errors (what
// the live preview shows while the code has errors).
import { keepPreviousData } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { useCall } from "../api/client";
import type { CodeCheck as CodeCheckResult, CodeIssue as ApiCodeIssue, StrategySpec } from "../api/types.gen";
import type { CodeMark } from "../components/code/CodeBox";
import type { CodeIssue } from "../components/code/IssueList";

export type { CodeCheckResult, ApiCodeIssue };
export type { CodeExample, CodeField, CodeTrial } from "../api/types.gen";
export type CodeLayer = ApiCodeIssue["layer"];

/** The backend's issue as the editor shows it. */
export function toIssue(x: ApiCodeIssue): CodeIssue {
  const p = x.position;
  return {
    level: x.level,
    code: x.code,
    text: x.text,
    at: p ? { line: p.line, col: p.col, endLine: p.end_line, endCol: p.end_col } : null,
    inner: x.formula_position ? { line: x.formula_position.line, col: x.formula_position.col } : null,
    fix: x.fix,
    replacement: x.replacement,
    token: p?.token ?? null,
  };
}

/** The issues with a place, as marks in the text. */
export function marksOf(issues: CodeIssue[]): CodeMark[] {
  return issues.flatMap((i) => (i.at ? [{ ...i.at, level: i.level, text: i.text }] : []));
}

export interface CodeCheckView {
  /** No answer for this text yet. */
  pending: boolean;
  /** The answer shown is of an older text. */
  stale: boolean;
  data: CodeCheckResult | null;
  issues: CodeIssue[];
  /** The check itself failed (not a problem in the code). */
  error: Error | null;
}

/** The static check (no trial) of the code, about as fast as typing; the last answer stays until the next. */
export function useCodeCheck(code: string): CodeCheckView {
  const q = useCall("strategy_code_check", { code, trial: false }, { placeholderData: keepPreviousData, staleTime: Infinity });
  const data = q.data ?? null;
  return { pending: q.isPending, stale: q.isPlaceholderData || q.isFetching, data, issues: (data?.issues ?? []).map(toIssue), error: q.error };
}

/** The whole check of a code ("检查"), a trial on the latest trading day included; null: not asked. */
export function useFullCheck(code: string | null) {
  return useCall("strategy_code_check", code === null ? null : { code, trial: true }, { staleTime: 0 });
}

/** The fields, their Chinese explanations and the whole examples (the code window's help). */
export function useCodeReference() {
  return useCall("strategy_code_reference", {}, { staleTime: Infinity });
}

/** The last strategy given (of a code without errors), kept while the code has errors. */
export function useLastGood(spec: StrategySpec | null): StrategySpec | null {
  const [good, setGood] = useState<StrategySpec | null>(spec);
  useEffect(() => {
    if (spec) setGood(spec);
  }, [spec]);
  return spec ?? good;
}
