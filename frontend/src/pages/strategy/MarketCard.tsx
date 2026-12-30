// 6 · 大盘条件: off by default. An index, a condition on it (the close above an average, or a formula on the index's own
// bars) and what the strategy does while it is not met. The App only: the Python version does not know the section and
// refuses a strategy with it.
import { useState } from "react";
import { useAppBackend } from "../../api/app";
import { QUOTED, useIndexQuotes } from "../../api/indexQuotes";
import { Help } from "../../components/Help";
import { indexName } from "../../components/IndexSeg";
import type { MarketSpec } from "../../api/types.gen";
import { NumInput } from "../../components/NumInput";
import { useLabels } from "../../labels";
import { concerns } from "../../strategy/locate";
import { aboveMa, maDays, setMarket, startMarket } from "../../strategy/market";
import { ExprFormula } from "./ExprFormula";
import type { EditorProps } from "./Editor";
import { ErrText } from "./ErrText";
import { st } from "./text";

const t = st.market;
type Index = MarketSpec["index"];

export function MarketCard(props: EditorProps) {
  return useAppBackend() === true ? <Market {...props} /> : null;
}

function Market({ spec, edit, errors }: EditorProps) {
  const L = useLabels();
  const { status, missing, waiting } = useIndexQuotes();
  const m = spec.market ?? null;
  const on = !!m && m.enabled !== false;
  // As it was when it was switched off here, for switching it on again: the strategy keeps nothing of it.
  const [off, setOff] = useState<MarketSpec | null>(null);
  const [asFormula, setAsFormula] = useState(false);
  const there = (QUOTED as Index[]).filter((c) => !missing?.includes(c));
  // Not known because the read failed: it can be switched on, and the preview says what is wrong.
  const unusable = status.isPending || waiting || there.length === 0;
  const put = (next: MarketSpec | null) => edit((d) => setMarket(d, next));
  const toggle = () => {
    if (on) setOff(m);
    put(on ? null : { ...(m ?? off ?? startMarket(there[0] ?? "000300.SH")), enabled: true });
  };
  const errs = errors.filter((e) => concerns(e.loc, ["market"]));
  const days = m ? maDays(m.expr) : null;
  const formula = asFormula || days === null;
  const otherwise = m?.otherwise ?? "no_buys";
  return (
    <section className="card" data-section="market" tabIndex={-1} aria-label={t.name}>
      <div className="card-head">
        <h2>{t.title}</h2>
        <Help text={st.help.market} />
      </div>
      <div id="loc-market" className={`col ${errs.length ? "has-err" : ""}`}>
        <label className="check">
          <input type="checkbox" checked={on} disabled={!on && unusable} onChange={toggle} />
          {t.use}
        </label>
        {!on && there.length === 0 && <span className="small warn-text">{t.noQuotes}</span>}
        {on && m && (
          <>
            <div className="row small">
              {t.index}
              <select className="select" aria-label={t.index} value={m.index} onChange={(e) => put({ ...m, index: e.target.value as Index })}>
                {[...there, ...(there.includes(m.index) ? [] : [m.index])].map((c) => (
                  <option key={c} value={c}>
                    {indexName(c)}
                  </option>
                ))}
              </select>
              <div className="seg" role="group" aria-label={t.condition}>
                <button type="button" aria-pressed={!formula} onClick={() => (setAsFormula(false), days === null && put({ ...m, expr: aboveMa(60) }))}>
                  {t.average}
                </button>
                <button type="button" aria-pressed={formula} onClick={() => setAsFormula(true)}>
                  {t.formula}
                </button>
              </div>
              {!formula && (
                <span className="row tight nowrap">
                  {t.above[0]}
                  <NumInput aria-label={t.days} style={{ width: 60 }} value={days} onValue={(v) => v !== null && v >= 2 && put({ ...m, expr: aboveMa(Math.round(v)) })} />
                  {t.above[1]}
                </span>
              )}
            </div>
            {missing?.includes(m.index) && <span className="small warn-text">{t.noQuotesOf(indexName(m.index))}</span>}
            {formula && (
              <>
                <ExprFormula expr={m.expr} role="market" label={t.formulaLabel} onCommit={(expr) => put({ ...m, expr })} />
                <span className="note">{t.formulaNote}</span>
              </>
            )}
            <div className="row small">
              {t.otherwise}
              <div className="seg" role="group" aria-label={t.otherwise}>
                {(["no_buys", "sell_all"] as const).map((o) => (
                  <button key={o} type="button" aria-pressed={otherwise === o} onClick={() => put({ ...m, otherwise: o })}>
                    {L.of("market_actions", o) || t.actions[o]}
                  </button>
                ))}
              </div>
            </div>
            <span className="small sub">{t.actionHelp[otherwise]}</span>
            <span className="small sub">{t.back}</span>
          </>
        )}
        <ErrText errors={errs} />
      </div>
    </section>
  );
}
