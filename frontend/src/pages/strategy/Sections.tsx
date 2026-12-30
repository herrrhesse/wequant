// The line in the strategy page's bar with its six sections: a click brings one under the bar. The ones in use are
// marked, and those with something to correct, which may be far from where the user is.
import type { StrategySpec } from "../../api/types.gen";
import { sectionStates, type SectionId } from "../../strategy/sections";
import type { Err } from "./ErrText";
import { st } from "./text";

/** Under the bar as it stands, which is taller with warnings in it. */
function bring(id: SectionId) {
  const card = document.querySelector<HTMLElement>(`[data-section="${id}"]`);
  if (!card) return;
  const bar = document.querySelector<HTMLElement>(".strat-bar")?.offsetHeight ?? 0;
  window.scrollTo({ top: card.getBoundingClientRect().top + window.scrollY - bar - 20 });
  card.focus({ preventScroll: true });
}

export function Sections({ spec, errors }: { spec: StrategySpec; errors: Err[] }) {
  return (
    <nav className="strat-parts" aria-label={st.parts.title}>
      {sectionStates(spec, errors.map((e) => e.loc)).map(({ id, used, wrong }) => {
        const says = wrong ? st.parts.wrong(wrong) : used ? st.parts.used : st.parts.unused;
        return (
          <button key={id} type="button" className={wrong ? "wrong" : used ? "used" : ""} title={says} aria-label={`${st.parts.names[id]}：${says}`} onClick={() => bring(id)}>
            {st.parts.names[id]}
            {wrong > 0 && <b className="num">{wrong}</b>}
          </button>
        );
      })}
    </nav>
  );
}
