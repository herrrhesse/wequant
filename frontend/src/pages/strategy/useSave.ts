// Saving the strategy open in an editor: one path for the form and the code window.
import { useCallMutation } from "../../api/client";
import type { StrategySpec } from "../../api/types.gen";
import { href } from "../../router";
import { draftIs, PAGE_DRAFT } from "../../strategy/pageDraft";
import { nameToCopy, nameToSave } from "../../strategy/savedName";
import { st } from "./text";

/** The strategy opened last (its id): 策略 opens it again. */
export const LAST = "wequant.strategy.last";

/** save: the request's state, whose error the page shows. doSave(content, asNew): a new version of origin, or a strategy
 * of its own (另存为, or nothing saved yet), which then opens. note takes what a save that worked says. */
export function useSave(origin: { id: string; name: string } | null, name: string, note: (text: string) => void) {
  const save = useCallMutation("strategy_save", ["strategy_list", "strategy_versions", "strategy_show", "strategy_validate"]);
  const doSave = (content: { strategy: StrategySpec } | { code: string }, asNew: boolean) => {
    note("");
    const named = asNew ? `${nameToCopy(name, origin?.id ?? null, st.newName)}${st.copySuffix}` : nameToSave(name, origin);
    return save.mutateAsync({ ...content, id: asNew ? null : (origin?.id ?? null), name: named }).then(
      (r) => {
        try {
          // What was typed into this strategy while the save ran stays its draft: the editor opens the new version with it.
          if (asNew || !origin || draftIs(localStorage.getItem(PAGE_DRAFT), content, name)) localStorage.removeItem(PAGE_DRAFT);
          localStorage.setItem(LAST, r.id);
        } catch {
          // storage unavailable
        }
        if (asNew || !origin) location.hash = href.strategy(r.id);
        else note(r.created ? st.saved : st.unchanged);
      },
      () => undefined, // save.error says why
    );
  };
  return { save, doSave };
}
