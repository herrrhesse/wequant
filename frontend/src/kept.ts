// What a page keeps with its place in the browser's history: the tab chosen, a filter, the page of a long list, how far
// it was scrolled. Back from a stock the page is as it was left; opened anew it starts as always.
import { useEffect, useState } from "react";

type Kept = Record<string, unknown>;
/** The history entry's state, which is all this file's. */
interface Entry {
  seen?: true;
  kept?: Kept;
  /** How far the page was scrolled. */
  y?: number;
}
const entry = () => (history.state ?? {}) as Entry;

/** useState kept with the history entry, under a name of its own on the page. */
export function useKept<T>(name: string, initial: T): [T, (value: T) => void] {
  const [value, setValue] = useState<T>(() => (name in (entry().kept ?? {}) ? (entry().kept![name] as T) : initial));
  // After every render: on the same page another entry may have come (another day of a backtest), which takes it too.
  useEffect(() => {
    const at = entry();
    if (JSON.stringify(at.kept?.[name]) === JSON.stringify(value)) return;
    if (!(name in (at.kept ?? {})) && JSON.stringify(value) === JSON.stringify(initial)) return;
    history.replaceState({ ...at, kept: { ...at.kept, [name]: value } }, "");
  });
  return [value, setValue];
}

/** Remembers how far the page is scrolled, and brings a page come back to there again once it is long enough: the browser
 * tries before the page has read what makes it so. */
export function keepScroll(): { back: () => void; stop: () => void } {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let going = 0;
  const onScroll = () => {
    clearTimeout(timer);
    if (!going) timer = setTimeout(() => history.replaceState({ ...entry(), y: Math.round(scrollY) }, ""), 150);
  };
  const halt = () => {
    cancelAnimationFrame(going);
    going = 0;
  };
  const back = () => {
    halt();
    clearTimeout(timer);
    const { y = 0 } = entry();
    const until = performance.now() + 3000;
    const step = () => {
      if (Math.abs(scrollY - y) > 1) scrollTo(0, y);
      // The parts below may still come, and the ones above still grow.
      going = performance.now() < until ? requestAnimationFrame(step) : 0;
    };
    if (y > 0) going = requestAnimationFrame(step);
  };
  // From then on it is the user's.
  const own = ["wheel", "touchstart", "pointerdown", "keydown"];
  addEventListener("scroll", onScroll, { passive: true });
  for (const e of own) addEventListener(e, halt, { passive: true });
  return {
    back,
    stop: () => {
      halt();
      clearTimeout(timer);
      removeEventListener("scroll", onScroll);
      for (const e of own) removeEventListener(e, halt);
    },
  };
}

/** Whether the entry shown now is one just opened, not one come back to; it counts as seen from then on. */
export function justOpened(): boolean {
  const at = entry();
  if (at.seen) return false;
  history.replaceState({ ...at, seen: true }, "");
  return true;
}
