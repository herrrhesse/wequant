// The backend's errors of a strategy, each beside the control it concerns. One that no control shows (the page has none
// for its place, or it is folded away) is said at the top instead: no error only counts in 有 N 处要改.
import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useState, type ReactNode } from "react";
import { useLabels } from "../../labels";
import type { Loc } from "../../strategy/locate";

export interface Err {
  loc: Loc;
  text: string;
  /** At a place in a formula's text (ErrorDetail.position): shown by the formula editor itself. */
  inFormula?: boolean;
}

const keyOf = (e: Err) => JSON.stringify([e.loc, e.text]);
/** The errors shown beside a control now, one entry per place that shows one. */
const Placed = createContext<{ placed: string[]; add: (keys: string[]) => () => void }>({ placed: [], add: () => () => undefined });

export function ErrPlaces({ children }: { children: ReactNode }) {
  const [placed, setPlaced] = useState<string[]>([]);
  const add = useCallback((keys: string[]) => {
    setPlaced((now) => [...now, ...keys]);
    return () =>
      setPlaced((now) => {
        const left = [...now];
        for (const k of keys) left.splice(left.indexOf(k), 1);
        return left;
      });
  }, []);
  const value = useMemo(() => ({ placed, add }), [placed, add]);
  return <Placed.Provider value={value}>{children}</Placed.Provider>;
}

/** A control's errors, beside it. One at a place in a formula's text is said by the formula editor, underlined there;
 * all: said here as well. */
export function ErrText({ errors, all }: { errors: Err[]; all?: boolean }) {
  const { add } = useContext(Placed);
  // Before the page is painted, so that an error never shows at the top first. (No key has a line break in it.)
  const keys = errors.map(keyOf).join("\n");
  useLayoutEffect(() => (keys ? add(keys.split("\n")) : undefined), [add, keys]);
  const shown = all ? errors : errors.filter((e) => !e.inFormula);
  return shown.length ? <span className="err-text">{shown.map((e) => e.text).join(" ")}</span> : null;
}

/** The errors no control shows, in the backend's words, each with the name of its field where they do not say it. */
export function OtherErrors({ errors }: { errors: Err[] }) {
  const L = useLabels();
  const { placed } = useContext(Placed);
  const rest = errors.filter((e) => !placed.includes(keyOf(e)));
  if (!rest.length) return null;
  const field = (loc: Loc) => L.of("strategy_fields", loc.reduce<string>((path, part) => (typeof part === "number" ? `${path}[]` : path ? `${path}.${part}` : part), ""));
  return (
    <ul className="warn-list" aria-label="要改的地方">
      {rest.map((e) => {
        const name = field(e.loc);
        return (
          <li key={keyOf(e)} className="err-text">
            {name && !e.text.includes(name) ? `${name}：${e.text}` : e.text}
          </li>
        );
      })}
    </ul>
  );
}
