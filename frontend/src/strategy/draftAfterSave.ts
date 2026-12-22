// The strategy page's draft once a save worked. The page stays editable while a save runs, so the draft may be more than
// what was saved.
import type { StrategySpec } from "../api/types.gen";
import type { PageDraft } from "./pageDraft";

interface Named {
  id: string | null;
  name: string;
}

/** What the draft becomes: null when it is what was saved. What was typed while the save ran, settings, text or name,
 * stays, as the draft of the strategy that opens next (to), under that one's name unless a name was typed.
 * from: the strategy the save was asked in, with the name its field shows when none is typed. The draft of any other
 * strategy stays as it is. */
export function draftAfterSave(draft: PageDraft | null, from: Named, saved: { strategy: StrategySpec } | { code: string }, to: Named): PageDraft | null {
  if (!draft || draft.id !== from.id) return draft;
  const same = "code" in saved ? draft.code === saved.code : draft.code === undefined && JSON.stringify(draft.spec) === JSON.stringify(saved.strategy);
  if (same && draft.name === from.name) return null;
  return { ...draft, id: to.id, name: draft.name === from.name ? to.name : draft.name };
}
