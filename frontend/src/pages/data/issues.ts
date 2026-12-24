// The rows an import or update dropped, changed or flagged (data_issues), errors first and what else is to be seen next.
// Which kinds are errors is the labels' (issue_kinds' level).
import type { IssueCount, IssueKindLabel, IssueRow } from "../../api/types.gen";
import { noMembers } from "./memberLists.ts";

/** The kinds among these counts that are errors, each with its rows. A kind the labels do not have counts as one, as it
 * does where the backend chooses a reliable version. None while the labels are not read: every kind would be one. */
export function errorKinds(counts: readonly IssueCount[], kinds: readonly IssueKindLabel[] | undefined): Map<string, number> {
  const errors = new Map<string, number>();
  if (!kinds) return errors;
  const known = new Map(kinds.map((k) => [k.code, k.level]));
  for (const c of counts) if (!known.has(c.kind) || known.get(c.kind) === "error") errors.set(c.kind, (errors.get(c.kind) ?? 0) + c.rows);
  return errors;
}

const KEY = ["table", "code", "date", "kind"] as const;
/** The backend's order. */
function byKey(a: IssueRow, b: IssueRow): number {
  for (const k of KEY) if (a[k] !== b[k]) return a[k] < b[k] ? -1 : 1;
  return 0;
}

/** The errors, at most `limit` of them, then as many of the kinds in `next`, those first that leave an index without
 * stocks, then the others of the first rows. byKind: the first rows of each kind of the two, asked for one kind at a time,
 * as the first rows of all may hold none of them; a kind not in it has those of `first`. */
export function errorsFirst(first: readonly IssueRow[], errors: ReadonlySet<string>, next: ReadonlySet<string>, byKind: ReadonlyMap<string, readonly IssueRow[]>, limit: number): { row: IssueRow; error: boolean }[] {
  const of = (kinds: ReadonlySet<string>) =>
    [...kinds]
      .flatMap((kind) => byKind.get(kind) ?? first.filter((r) => r.kind === kind))
      .sort((a, b) => Number(noMembers(b)) - Number(noMembers(a)) || byKey(a, b))
      .slice(0, limit);
  return [
    ...of(errors).map((row) => ({ row, error: true })),
    ...[...of(next), ...first.filter((r) => !errors.has(r.kind) && !next.has(r.kind))].map((row) => ({ row, error: false })),
  ];
}
