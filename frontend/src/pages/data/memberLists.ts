// The two kinds of changes that are about an index's member list from BaoStock, not about a stock: the list named too few
// or too many stocks (member_count_off), or there was none to use for some days (members_unusable). The user has nothing
// to do about either, but the stocks an index holds on those days are what is picked from and backtested. What a row
// says comes from its detail (docs/app-format.md, 「没有可用的名单」 and the point after it).
import type { IssueCount, IssueRow } from "../../api/types.gen";

const KINDS = ["member_count_off", "members_unusable"];
/** The tables whose rows name an index, or a member of one that is no stock: there is no stock page to go to. */
export const OF_INDEX: ReadonlySet<string> = new Set(["index_members", "index_bars"]);

/** Those of the two kinds among these counts, each with its rows; not one that counts as an error (issues.ts). */
export function listKinds(counts: readonly IssueCount[], errors: ReadonlyMap<string, number>): Map<string, number> {
  const found = new Map<string, number>();
  for (const c of counts) if (KINDS.includes(c.kind) && !errors.has(c.kind)) found.set(c.kind, (found.get(c.kind) ?? 0) + c.rows);
  return found;
}

export function detailOf(row: IssueRow): Record<string, unknown> {
  try {
    const detail: unknown = JSON.parse(row.detail ?? "");
    return detail !== null && typeof detail === "object" ? (detail as Record<string, unknown>) : {};
  } catch {
    return {}; // none, or no JSON
  }
}

/** Whether the index holds no stock at all on a row's days: there was no list before them to go on with. */
export const noMembers = (row: IssueRow): boolean => row.kind === "members_unusable" && detailOf(row).kept === false;

/** What a row of the two kinds says beyond its name; "" for another kind. What its detail does not have is left out: the
 * rows of an older version have less. */
export function listNote(row: IssueRow): string {
  const { members, nominal, check, kept, last } = detailOf(row);
  if (row.kind === "member_count_off") return typeof members === "number" && typeof nominal === "number" ? `实际 ${members} 只，应有 ${nominal} 只` : "";
  if (row.kind !== "members_unusable") return "";
  return [
    typeof last === "string" && last !== row.date && `${row.date} 到 ${last}`,
    check === "empty" ? "名单是空的" : check === "date" && "名单里的更新日期读不出来",
    kept === true ? "沿用上一份名单" : kept === false && "这段时间没有成分股",
  ]
    .filter(Boolean)
    .join("，");
}
