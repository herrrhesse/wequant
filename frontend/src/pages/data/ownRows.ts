// What a row about the user's own imported data says beyond its name: the line of the file it came from, or why a stock
// does not go on with BaoStock's data.
import type { IssueRow } from "../../api/types.gen";
import { detailOf } from "./memberLists.ts";

const NOT_JOINED: Record<string, string> = {
  beijing: "北京的股票，BaoStock 没有",
  not_found: "BaoStock 没有这只股票",
  no_factor: "没有复权因子",
  price: "BaoStock 的前收盘价和导入的最后一个收盘价对不上",
};

/** "" for a row of another kind, or one whose detail does not say. */
export function ownNote(row: IssueRow): string {
  const { file, line, text, reason } = detailOf(row);
  if (row.kind === "own_not_joined") return typeof reason === "string" ? (NOT_JOINED[reason] ?? "") : "";
  if (!["own_row_dropped", "own_price_order"].includes(row.kind) || typeof file !== "string" || typeof line !== "number") return "";
  return `${file} 第 ${line} 行${typeof text === "string" ? ` ${text}` : ""}`;
}
