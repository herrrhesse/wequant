// Saving the strategy open in an editor: one path for the form and the code window.
import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { queryOf, useCallMutation } from "../../api/client";
import type { StrategySpec } from "../../api/types.gen";
import { href } from "../../router";
import { draftAfterSave } from "../../strategy/draftAfterSave";
import { PAGE_DRAFT, writePageDraft, type PageDraft } from "../../strategy/pageDraft";
import { nameToCopy, nameToSave, shownName } from "../../strategy/savedName";
import { st } from "./text";

/** The strategy opened last (its id): 策略 opens it again. */
export const LAST = "wequant.strategy.last";

/** An archived strategy is not the one 策略 opens again. */
export function forgetLast(id: string) {
  try {
    if (localStorage.getItem(LAST) === id) localStorage.removeItem(LAST);
  } catch {
    // storage unavailable
  }
}

/** save: the request's state, whose error the page shows. doSave(content, asNew): a new version of origin, or a strategy
 * of its own (另存为, or nothing saved yet), which then opens. note takes what a save that worked says. keep(draft): the
 * editor's draft, stored as it changes. */
export function useSave(origin: { id: string; name: string } | null, name: string, note: (text: string) => void) {
  const client = useQueryClient();
  // A strategy of its own was saved and is about to open: a second press would save another.
  const opening = useRef(false);
  const save = useCallMutation("strategy_save", ["strategy_list", "strategy_versions", "strategy_show", "strategy_validate"]);
  // The strategy as read last: its name may become readable while a save runs.
  const read = useRef(origin);
  useEffect(() => {
    read.current = origin;
  }, [origin]);
  // What a draft becomes before it is stored: once a new strategy is about to open, the last typed goes to that one too.
  const as = useRef((draft: PageDraft | null) => draft);
  const keep = (draft: PageDraft | null) => {
    const next = as.current(draft);
    if (next) writePageDraft(next);
    else localStorage.removeItem(PAGE_DRAFT);
  };
  const doSave = (content: { strategy: StrategySpec } | { code: string }, asNew: boolean) => {
    if (opening.current) return Promise.resolve();
    note("");
    const own = asNew || !origin;
    const named = asNew ? `${nameToCopy(name, origin?.id ?? null, st.newName)}${st.copySuffix}` : nameToSave(name, origin);
    return save.mutateAsync({ ...content, id: asNew ? null : (origin?.id ?? null), name: named }).then(
      async (r) => {
        const after = (draft: PageDraft | null) => {
          const from = { id: origin?.id ?? null, name: shownName(name, read.current) };
          return draftAfterSave(draft, from, content, own ? { id: r.id, name: r.name } : from);
        };
        try {
          // What was typed while the save ran stays: the editor opens the new version, or the new strategy, with it.
          keep(after(JSON.parse(localStorage.getItem(PAGE_DRAFT) ?? "null") as PageDraft | null));
          if (own) as.current = after;
          localStorage.setItem(LAST, r.id);
        } catch {
          // storage unavailable
        }
        if (!own) return note(r.created ? st.saved : st.unchanged);
        // Read before it opens: the page would else be short for a moment, and the user back at its top.
        opening.current = true;
        await client.prefetchQuery(queryOf("strategy_show", { id: r.id }));
        opening.current = false;
        location.hash = href.strategy(r.id);
      },
      () => undefined, // save.error says why
    );
  };
  return { save, doSave, keep };
}
