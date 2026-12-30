// What a followed strategy does on the next trading day, from its simulated holdings at the latest close: what it sells
// and why, what it buys, and what it keeps. The backend's screen with simulate decides all of it; the page sorts it into
// the three lists. Not the user's own holdings, which WeQuant does not know: the backend's sentence says so.
import { useState } from "react";
import { useCall } from "../../api/client";
import type { ScreenResult } from "../../api/types.gen";
import { Stock } from "../../components/Stock";
import { pct } from "../../format";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { heldWhy, nextRebalance } from "../../strategy/held";
import { tt } from "./text";

/** As many of one kind as show before 再看. */
const FIRST = 10;

type Item = { code: string; name: string | null; kind: "sell" | "buy" | "keep"; why: string };

export function Plan({ id, screen, next }: { id: string; screen: ScreenResult; next: string | null }) {
  const L = useLabels();
  const [open, setOpen] = useState(false);
  const h = screen.holdings;
  const keeps = (h?.rows ?? []).filter((x) => x.action === "keep");
  // With a band the kept ones may be traded too, on a rebalance day only.
  const saved = useCall("strategy_show", h?.rebalance_day && keeps.length > 0 ? { id } : null);
  if (!h) return null;
  const held = new Set(h.rows.map((x) => x.code));
  const sells = h.rows.filter((x) => x.action === "sell");
  const buys = h.rebalance_day ? screen.rows.filter((r) => r.role === "target" && !held.has(r.code)) : [];
  const item = (kind: Item["kind"]) => (x: (typeof keeps)[number]): Item => ({ code: x.code, name: x.name, kind, why: heldWhy(L, x) });
  const from = screen.date;
  return (
    <div className="plan" role="group" aria-label={tt.plan.title(next)}>
      <div className="row">
        <span className="b">{tt.plan.title(next)}</span>
        <span className="small muted">{tt.plan.simulated}</span>
        <span className={h.rebalance_day ? "tag acc push" : "tag push"} title={h.rebalance_day ? tt.plan.dayTip(from) : tt.plan.noDayTip(from)}>
          {h.rebalance_day ? tt.plan.day : tt.plan.noDay}
        </span>
      </div>
      <span role="status" className="plan-sum">
        {sells.length + buys.length > 0 ? tt.plan.sum(sells.length, buys.length) : tt.plan.nothing + (h.rows.length === 0 ? tt.plan.empty : "")}
      </span>
      <Items of={sells.map(item("sell"))} date={from} />
      <Items of={buys.map((r) => ({ code: r.code, name: r.name, kind: "buy", why: r.weight === null ? "" : tt.plan.weight(pct(r.weight, 1)) }))} date={from} />
      {keeps.length > 0 && (
        <button type="button" className="link small plan-fold" aria-expanded={open} onClick={() => setOpen(!open)}>
          {tt.plan.keeps(keeps.length)} {open ? "▾" : "▸"}
        </button>
      )}
      {open && <Items of={keeps.map(item("keep"))} date={from} />}
      <span className="note">
        {saved.data?.strategy?.band != null && tt.plan.band}
        {nextRebalance(h.next_rebalance)}
        {h.note}。
      </span>
    </div>
  );
}

function Items({ of, date }: { of: Item[]; date: string }) {
  const [all, setAll] = useState(false);
  if (of.length === 0) return null;
  const kind = of[0]!.kind;
  const rest = of.length - FIRST;
  return (
    <div className="rows plan-rows" role="group" aria-label={tt.plan[kind]}>
      {(all ? of : of.slice(0, FIRST)).map((x) => (
        <a key={x.code} className="line compact" href={href.stock(x.code, { date, from: "today" })}>
          <span>
            <span className={`role plan-${kind}`}>{tt.plan[kind]}</span>
          </span>
          <span className="ellipsis">
            <Stock code={x.code} name={x.name} />
          </span>
          <span className="small sub r">{x.why}</span>
        </a>
      ))}
      {rest > 0 && (
        <button type="button" className="link small plan-fold" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? tt.plan.less : tt.plan.more(rest)}
        </button>
      )}
    </div>
  );
}
