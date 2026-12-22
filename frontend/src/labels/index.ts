// Every Chinese label the pages show for a backend code comes from the `labels` operation (read once per visit).
// Until it has answered, a code shows as an empty string, never as the raw code.
import { useMemo } from "react";
import { useCall } from "../api/client";
import type { Labels, PeriodValue, Warning } from "../api/types.gen";
import { t } from "../i18n";
import { fill } from "./fill";

export { fill } from "./fill";

type Table = Exclude<keyof Labels, "warnings" | "version_reasons" | "job_stages" | "update_statuses" | "order_causes" | "periods">;

export interface LabelBook {
  ready: boolean;
  /** The label of a code in a table; "" while labels load or when the code is unknown. */
  of: (table: Table, code: string | null | undefined) => string;
  /** As of, for what a result says: a code the labels do not have (from a newer version, say) shows as itself, never
   * blank. While they load, "". */
  name: (table: Table, code: string | null | undefined) => string;
  /** The help sentence of a code. */
  help: (table: Table, code: string | null | undefined) => string;
  /** A warning as a full sentence, filled from its template and params. */
  warning: (w: Warning) => string;
  /** A warning's short name. */
  warningName: (code: string) => string;
  /** A version reason as a sentence. */
  reason: (code: string, params: Record<string, number | string | null>) => string;
  /** A background job's stage as a sentence. */
  stage: (code: string, params: Record<string, number | string | null>) => string;
  /** A data update's outcome as a sentence. */
  updateStatus: (code: string, params: Record<string, number | string | null>) => string;
  /** An error detail in Chinese: the backend's hint (the broken rule and how to fix it), else the code's label; an
   * operation the desktop app cannot do yet says only that (its hint is for developers). */
  detail: (d: { code: string; hint?: string | null }) => string;
  /** Why an order was placed, as a sentence. */
  cause: (code: string | null | undefined, params: Record<string, number | string | null> | null | undefined) => string;
  /** A period's name: "周线", "月线". */
  periodName: (period: string) => string;
  /** Which week or month a weekly or monthly value came from: "周线（截至 2026-11-06 那周）" (the name alone without an end). */
  period: (v: PeriodValue) => string;
}

export function makeBook(labels: Labels | undefined): LabelBook {
  const index = new Map<string, Map<string, { label: string; help: string }>>();
  if (labels) {
    for (const [table, rows] of Object.entries(labels)) {
      const m = new Map<string, { label: string; help: string }>();
      for (const r of rows as { code: string; label: string; help?: string }[]) m.set(r.code, { label: r.label, help: r.help ?? "" });
      index.set(table, m);
    }
  }
  const warnings = new Map((labels?.warnings ?? []).map((w) => [w.code, w]));
  const scopeNames = new Map((labels?.scopes ?? []).filter((x) => x.kind === "index").map((x) => [x.code, x.label]));
  const reasons = new Map((labels?.version_reasons ?? []).map((r) => [r.code, r]));
  const stages = new Map((labels?.job_stages ?? []).map((r) => [r.code, r]));
  const updates = new Map((labels?.update_statuses ?? []).map((r) => [r.code, r]));
  const causes = new Map((labels?.order_causes ?? []).map((r) => [r.code, r]));
  const periods = new Map((labels?.periods ?? []).map((r) => [r.code, r]));
  return {
    ready: labels !== undefined,
    of: (table, code) => (code ? (index.get(table)?.get(code)?.label ?? "") : ""),
    name: (table, code) => (code ? index.get(table)?.get(code)?.label || (labels ? code : "") : ""),
    help: (table, code) => (code ? (index.get(table)?.get(code)?.help ?? "") : ""),
    warning: (w) => {
      const label = warnings.get(w.code);
      if (!label) return "";
      // An index code in a warning reads as its name (labels.scopes), never as the code.
      const params = Object.fromEntries(Object.entries(w.params).map(([k, v]) => [k, typeof v === "string" ? (scopeNames.get(v) ?? v) : v]));
      return fill(label, params);
    },
    warningName: (code) => warnings.get(code)?.label ?? "",
    reason: (code, params) => {
      const label = reasons.get(code);
      return label ? fill(label, params) : "";
    },
    stage: (code, params) => {
      const label = stages.get(code);
      return label ? fill(label, params) : "";
    },
    updateStatus: (code, params) => {
      const label = updates.get(code);
      return label ? fill(label, params) : "";
    },
    detail: (d) => {
      if (d.code === "not_ported") return t.problem.notPorted;
      const row = index.get("error_codes")?.get(d.code);
      return d.hint || [row?.label, row?.help].filter(Boolean).join("：");
    },
    cause: (code, params) => {
      const label = code ? causes.get(code) : undefined;
      return label ? fill(label, params ?? {}) : "";
    },
    periodName: (period) => periods.get(period)?.label ?? "",
    period: (v) => {
      const label = periods.get(v.period);
      if (!label) return "";
      return v.end ? fill(label, { end: v.end }) : label.label;
    },
  };
}

export function useLabels(): LabelBook {
  const q = useCall("labels", {});
  return useMemo(() => makeBook(q.data), [q.data]);
}

let current: LabelBook = makeBook(undefined);
/** The labels the app last read, for table cells and helpers outside a component body. The App re-renders when the
 * labels arrive, so children read the loaded book. */
export function lb(): LabelBook {
  return current;
}
export function setBook(b: LabelBook) {
  current = b;
}
