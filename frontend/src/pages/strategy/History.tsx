// The change history drawer: saved versions by time (no version numbers shown). Picking one compares its summary with
// the draft's, part by part as the backend wrote them, and can restore it into the editor. A version whose file does
// not read is listed with the backend's reason (by its number if its time is not known) and cannot be picked.
// OlderVersions is the same list where the newest version does not open: there is no draft to compare with, and a version
// is opened in its place.
import { useEffect, useState, type ReactNode } from "react";
import { useCall } from "../../api/client";
import { ApiError } from "../../api/http";
import type { SavedStrategy, StrategySpec, StrategyVersions, SummaryPart } from "../../api/types.gen";
import { ReadFailed } from "../../components/Problem";
import { localTime } from "../../format";
import { type LabelBook, useLabels } from "../../labels";
import { tx } from "../../text";
import { st } from "./text";

/** A saved version; a code strategy's has its text as written. */
type Version = SavedStrategy;

type Row = { n: number; saved_at: string | null; current: boolean };

/** The saved versions: rows, newest first; why some do not read (the App names those, which rows may hold too); listed:
 * all of them, those only named among the rows. */
function listOf(versions: StrategyVersions | undefined) {
  const rows = [...(versions?.rows ?? [])].reverse();
  const unreadable = versions?.unreadable ?? [];
  const hints = new Map(unreadable.map((u) => [u.n, u.hint]));
  const listed: Row[] = [...rows, ...unreadable.filter((u) => !rows.some((r) => r.n === u.n)).map((u) => ({ n: u.n, saved_at: null, current: false }))].sort((x, y) => y.n - x.n);
  return { rows, hints, listed };
}

function Listed({ listed, hints, n, onPick }: { listed: Row[]; hints: ReadonlyMap<number, string>; n: number | null; onPick: (n: number) => void }) {
  return (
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
          <button key={r.n} type="button" aria-pressed={r.n === n} onClick={() => onPick(r.n)}>
            {what}
          </button>
        );
      })}
    </div>
  );
}

/** Why a version does not open, where the backend refused it; null for any other failure (the file in use now, no
 * answer), which may pass. */
export const refusalOf = (error: unknown, L: LabelBook): string | null =>
  error instanceof ApiError && [404, 422].includes(error.status) ? (error.body.detail ?? []).map((d) => L.detail(d) || d.message).join("；") || error.body.message : null;

/** refused: why the newest version does not open. One that turns out not to open once it is read says why beside it too,
 * and another can be picked. children: under the version picked. */
export function OlderVersions({ id, refused, onClose, onOpen, children }: { id: string; refused: string; onClose: () => void; onOpen: (v: Version) => void; children: (v: Version) => ReactNode }) {
  const L = useLabels();
  const versions = useCall("strategy_versions", { id });
  const { rows, hints: named, listed } = listOf(versions.data);
  const [found, setFound] = useState<ReadonlyMap<number, string>>(new Map());
  const [pick, setPick] = useState<number | null>(null);
  const hints = new Map([...rows.filter((r) => r.current).map((r) => [r.n, refused] as const), ...found, ...named]);
  const n = pick === null ? (rows.find((r) => !hints.has(r.n))?.n ?? null) : hints.has(pick) ? null : pick;
  const then = useCall("strategy_show", n !== null ? { id, n } : null);
  const why = refusalOf(then.error, L);
  useEffect(() => {
    if (n !== null && why !== null) setFound((f) => new Map([...f, [n, why]]));
  }, [n, why]);
  return (
    <section className="card history" aria-label={st.history.title}>
      <div className="card-head">
        <h2>{st.history.title}</h2>
        <button type="button" className="btn sm soft push" onClick={onClose}>
          {st.history.close}
        </button>
      </div>
      <div className="split">
        <Listed listed={listed} hints={hints} n={n} onPick={setPick} />
        {n !== null && why === null && (
          <div className="main col">
            {then.isPending && <span className="note">{tx.app.loading}</span>}
            <ReadFailed of={[then]} />
            {then.data && (
              <>
                <span className="b">{st.older.of(localTime(then.data.saved_at))}</span>
                <span className="small">{then.data.summary}</span>
                <button type="button" className="btn sm" style={{ alignSelf: "flex-start" }} onClick={() => onOpen(then.data)}>
                  {st.older.open}
                </button>
                {children(then.data)}
              </>
            )}
          </div>
        )}
      </div>
    </section>
  );
}

/** spec: the draft's strategy; code: a code strategy's text (its versions restore their text, which can differ in
 * layout alone). */
export function History({ id, spec, code, onClose, onRestore }: { id: string; spec: StrategySpec; code?: string; onClose: () => void; onRestore: (v: Version) => void }) {
  const versions = useCall("strategy_versions", { id });
  const { rows, hints, listed } = listOf(versions.data);
  const readable = rows.filter((r) => !hints.has(r.n));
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
        <Listed listed={listed} hints={hints} n={n} onPick={setPick} />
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
