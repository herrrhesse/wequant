// The notes on the strategy open in an editor: what the check says of the draft, and what reading its saved version said.
import type { Warning } from "../../api/types.gen";
import { WarningNote } from "../../components/WarningText";

/** Notes about the saved strategy itself, not the version read: they hold whatever the draft is. With meta_unreadable
 * the next save is refused, so it stays until the strategy reads again (strategy_show then no longer says it). */
const OF_THE_STRATEGY = new Set(["meta_unreadable"]);

/** Of what reading the saved version said (strategy_show's warnings), what holds now: all of it while the draft is that
 * version, unedited (asRead). */
export function openedNow(opened: Warning[], asRead: boolean): Warning[] {
  return asRead ? opened : opened.filter((w) => OF_THE_STRATEGY.has(w.code));
}

/** Each note's title and sentence. */
export function Notes({ warnings }: { warnings: Warning[] }) {
  if (warnings.length === 0) return null;
  return (
    <ul className="warn-list" aria-label="提示">
      {warnings.map((w, i) => (
        <li key={i}>
          <WarningNote w={w} />
        </li>
      ))}
    </ul>
  );
}
