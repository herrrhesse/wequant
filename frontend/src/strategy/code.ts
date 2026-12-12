// Code mode on the backend (S4.9): the check of the code (statically as it is typed, with a trial on the latest
// trading day on "检查"), the field reference and examples, and the strategy of the last code without errors (what
// the live preview shows while the code has errors).
//
// Until the schema snapshot has S4.9, the shapes are copied here from notes/wequant-backend/s4.9-shapes.md and the
// operations are called by name; once types.gen has them, these give way to the generated ones.
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { call } from "../api/http";
import type { Operation } from "../api/operations.gen";
import type { FunnelStep, SavedRef, StrategySpec } from "../api/types.gen";
import type { CodeMark } from "../components/code/CodeBox";
import type { CodeIssue } from "../components/code/IssueList";

export interface TextPosition {
  line: number;
  col: number;
  end_line: number | null;
  end_col: number | null;
  token: string | null;
}

export type CodeLayer = "syntax" | "structure" | "rules" | "formulas" | "sanity" | "trial";

export interface ApiCodeIssue {
  level: "error" | "warning";
  layer: CodeLayer;
  code: string;
  text: string;
  fix: string | null;
  replacement: string | null;
  loc: (string | number)[];
  path: number[];
  position: TextPosition | null;
  formula_position: TextPosition | null;
  params: Record<string, unknown>;
}

export interface CodeTrial {
  data_version: number;
  date: string;
  funnel: FunnelStep[];
  scored: number;
  chosen: number;
  backups: number;
}

export interface CodeCheckResult {
  ok: boolean;
  strategy_hash: string | null;
  form: StrategySpec | null;
  summary: string | null;
  saved_as: SavedRef[];
  issues: ApiCodeIssue[];
  layers: {
    layer: CodeLayer;
    state: "ok" | "errors" | "warnings" | "skipped";
  }[];
  trial: CodeTrial | null;
}

export interface CodeField {
  path: string;
  key: string;
  label: string;
  type: string;
  required: boolean;
  nullable: boolean;
  default: unknown;
  range: string | null;
  choices: { value: unknown; label: string }[] | null;
  text: string;
  example: string;
  see: string | null;
}

export interface CodeExample {
  id: string;
  title: string;
  text: string;
  code: string;
}

export interface CodeReference {
  fields: CodeField[];
  examples: CodeExample[];
  expressions: string;
}

const CHECK = "strategy_code_check" as Operation;
const REFERENCE = "strategy_code_reference" as Operation;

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

export interface CodeCheck {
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
export function useCodeCheck(code: string): CodeCheck {
  const q = useQuery({
    queryKey: [CHECK, { code, trial: false }] as const,
    queryFn: ({ signal }) => call(CHECK, { code, trial: false } as never, signal) as unknown as unknown as Promise<CodeCheckResult>,
    placeholderData: keepPreviousData,
    staleTime: Infinity,
  });
  const data = q.data ?? null;
  return {
    pending: q.isPending,
    stale: q.isPlaceholderData || q.isFetching,
    data,
    issues: (data?.issues ?? []).map(toIssue),
    error: q.error,
  };
}

/** The whole check of a code ("检查"), a trial on the latest trading day included; null: not asked. */
export function useFullCheck(code: string | null) {
  return useQuery({
    queryKey: [CHECK, { code, trial: true }] as const,
    queryFn: ({ signal }) => call(CHECK, { code, trial: true } as never, signal) as unknown as unknown as Promise<CodeCheckResult>,
    enabled: code !== null,
    staleTime: 0,
  });
}

/** The fields, their Chinese explanations and the whole examples (the code window's help). */
export function useCodeReference() {
  return useQuery({
    queryKey: [REFERENCE, {}] as const,
    queryFn: ({ signal }) => call(REFERENCE, {} as never, signal) as unknown as Promise<CodeReference>,
    staleTime: Infinity,
  });
}

/** The last strategy given (of a code without errors), kept while the code has errors. */
export function useLastGood(spec: StrategySpec | null): StrategySpec | null {
  const [good, setGood] = useState<StrategySpec | null>(spec);
  useEffect(() => {
    if (spec) setGood(spec);
  }, [spec]);
  return spec ?? good;
}
