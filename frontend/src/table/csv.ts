// The tables of a page as CSV files: every row with the full numbers, under the page's own headings. Excel opens them
// as they are (saveText puts the BOM in front).
import { fileName } from "../api/fileName.ts";

export type Cell = string | number | boolean | null | undefined;
export interface Table {
  head: string[];
  rows: Cell[][];
}

/** A value the page shows times a hundred (a percentage, a score): the same here, without the tail 0.07 * 100 has. */
export const hundred = (v: number | null | undefined): number | null => (typeof v === "number" && Number.isFinite(v) ? Number((v * 100).toPrecision(15)) : null);

function cell(v: Cell): string {
  if (v === null || v === undefined) return "";
  if (typeof v === "number") return Number.isFinite(v) ? String(v) : "";
  if (typeof v === "boolean") return v ? "是" : "";
  // Text Excel would take for a formula, such as the name of a factor in a strategy from elsewhere, stays text.
  const text = /^[=+\-@\t\r]/.test(v) ? `'${v}` : v;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

export const csv = ({ head, rows }: Table): string => [head, ...rows].map((r) => `${r.map(cell).join(",")}\r\n`).join("");

/** The file's name: what is in it and of when, after the strategy. */
export const csvName = (...parts: (string | null | undefined)[]): string => `${fileName(parts.filter(Boolean).join("-")) || "表格"}.csv`;
