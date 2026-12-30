// What a run is called: the name the user gave it, or the page as it started it; else its strategy's.
import type { RunRow, SavedRef } from "../api/types.gen";

export const UNSAVED = "未保存的策略";
/** The most characters a run's name has. */
export const NAME_MOST = 80;
/** How many saved strategies are listed before the rest is counted. */
const LISTED = 2;

export type Named = Pick<RunRow, "saved_as"> & { name?: string | null };

/** The saved strategies with a run's content: every one, since nothing records which of them started it (none is
 * guessed); past two, the rest counted. 未保存的策略 when none of them is saved (or kept) any more. */
export function strategyOf(saved: SavedRef[], names: Map<string, string>): string {
  const all = [...new Set(saved.map((s) => s.id))].flatMap((id) => (names.has(id) ? [names.get(id)!] : []));
  if (!all.length) return UNSAVED;
  if (all.length === 1) return all[0]!;
  const shown = all.slice(0, LISTED).join("、");
  return all.length > LISTED ? `${shown} 等 ${all.length} 个（内容相同）` : `${shown}（内容相同）`;
}

/** The Python version's runs have no name. */
export const runName = (run: Named, names: Map<string, string>): string => run.name || strategyOf(run.saved_as, names);

/** The strategy, to stand beside a run's own name; "" where the name says it. */
export function besideName(run: Named, names: Map<string, string>): string {
  const strategy = strategyOf(run.saved_as, names);
  return run.name && run.name !== strategy ? strategy : "";
}

const cut = (text: string, most: number): string => {
  const all = [...text.replace(/\s+/g, " ").trim()];
  return all.length > most ? `${all.slice(0, most - 1).join("")}…` : all.join("");
};

/** The name of a run of the draft: the draft's. */
export const draftRunName = (draft: string): string | null => cut(draft, NAME_MOST) || null;

/** The name of a run of one of the groups tried: the strategy's, and the values, which are never cut for it. */
export function groupRunName(strategy: string, values: string[]): string {
  const said = cut(values.join("，"), NAME_MOST);
  const room = NAME_MOST - [...said].length - 1;
  return strategy.trim() && room > 3 ? `${cut(strategy, room)}：${said}` : said;
}
