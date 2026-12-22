// The change history drawer: saved versions by time (no version numbers shown). Picking one compares its summary with
// the draft's, part by part as the backend wrote them, and can restore it into the editor. A version whose file does
// not read is listed with the backend's reason (by its number if its time is not known) and cannot be picked.
import { useState } from "react";
import { useCall } from "../../api/client";
import type { SavedStrategy, StrategySpec, StrategyVersions, SummaryPart } from "../../api/types.gen";
import { ReadFailed } from "../../components/Problem";
import { localTime } from "../../format";
import { tx } from "../../text";
import { st } from "./text";

/** A saved version; a code strategy's has its text as written. */
type Version = SavedStrategy;

/** strategy_versions' answer with the App's own field: the versions whose files do not read, which `rows` may hold too.
 * It is absent when there are none, and always from Python. Written here until the backend's contract has it: then
 * types.gen's StrategyVersions replaces this type. */
type VersionsWithUnreadable = StrategyVersions & { unreadable?: { n: number; /** Why, in the backend's words. */ hint: string }[] };

/** spec: the draft's strategy; code: a code strategy's text (its versions restore their text, which can differ in
 * layout alone). */
export function History({ id, spec, code, onClose, onRestore }: { id: string; spec: StrategySpec; code?: string; onClose: () => void; onRestore: (v: Version) => void }) {
  const versions = useCall("strategy_versions", { id });
  const rows = [...(versions.data?.rows ?? [])].reverse();
  const unreadable = (versions.data as VersionsWithUnreadable | undefined)?.unreadable ?? [];
  const hints = new Map(unreadable.map((u) => [u.n, u.hint]));
  const readable = rows.filter((r) => !hints.has(r.n));
  // Newest first, the versions only `unreadable` names among the rows.
  const listed = [...rows, ...unreadable.filter((u) => !rows.some((r) => r.n === u.n)).map((u) => ({ n: u.n, saved_at: null, current: false }))].sort((x, y) => y.n - x.n);
  const [pick, setPick] = useState<number | null>(null);
  const n = readable.find((r) => r.n === pick)?.n ?? readable[0]?.n ?? null;
  const then = useCall("strategy_show", n !== null ? { id, n } : null);
  const a = useCall("strategy_summary", then.data ? { strategy: then.data.strategy } : null);
  const b = useCall("strategy_summary", { strategy: spec });
  const key = (p: SummaryPart) => JSON.stringify(p.loc);
  const before = new Map((a.data?.parts ?? []).map((p) => [key(p), p.text]));
  const after = new Map((b.data?.parts ?? []).map((p) => [key(p), p.text]));
  // Compared only once both summaries are read: with one missing every part would read as different.
  const compared = !!a.data && !!b.data;
  const unread = then.isError || a.isError || b.isError;
  const changed = !compared ? [] : [...new Set([...before.keys(), ...after.keys()])].filter((k) => before.get(k) !== after.get(k)).map((k) => ({ k, was: before.get(k) ?? "", now: after.get(k) ?? "" }));
  const at = rows.find((r) => r.n === n)?.saved_at;
  const thenV = then.data;
  const textDiffers = code !== undefined && typeof thenV?.code === "string" && thenV.code !== code;
  return (
    <section className="card history" aria-label={st.history.title}>
      <div className="card-head">
        <h2>{st.history.title}</h2>
        <button type="button" className="btn sm soft push" onClick={onClose}>
          {st.history.close}
        </button>
      </div>
      <ReadFailed of={[versions]} />
      {listed.length === 0 && versions.isSuccess && <span className="note">{st.history.none}</span>}
      <div className="split">
        <div className="hist-list">
          {listed.map((r) => {
            const what = (
              <>
                <span className="num">{r.saved_at === null ? st.history.nth(r.n) : localTime(r.saved_at)}</span>
                {r.current && <span className="tag">{st.history.current}</span>}
              </>
            );
            return hints.has(r.n) ? (
              <div key={r.n} className="hist-bad">
                {what}
                <span className="small warn-text">{hints.get(r.n)}</span>
              </div>
            ) : (
              <button key={r.n} type="button" aria-pressed={r.n === n} onClick={() => setPick(r.n)}>
                {what}
              </button>
            );
          })}
        </div>
        {at && (
          <div className="main col">
            <span className="b">{st.history.compare(localTime(at))}</span>
            {!compared && !unread && <span className="note">{tx.app.loading}</span>}
            <ReadFailed of={[then, a, b]} />
            {compared && changed.length === 0 && <span className="note">{textDiffers ? st.history.sameButText : st.history.same}</span>}
            {changed.map((c) => (
              <div key={c.k} className="hist-diff small">
                <span className="muted">{st.history.then}</span>
                <span className="was">{c.was || "—"}</span>
                <span className="muted">{st.history.now}</span>
                <span className="now">{c.now || "—"}</span>
              </div>
            ))}
            {/* A draft that cannot be compared (one with errors) can still go back to a version that reads. */}
            {thenV && (unread || changed.length > 0 || textDiffers) && (
              <button type="button" className="btn sm" style={{ alignSelf: "flex-start" }} onClick={() => onRestore(thenV)}>
                {st.history.restore}
              </button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
