import { useState } from "react";
import { commandOf, useCall } from "../../api/client";
import type { DelistingRow } from "../../api/types.gen";
import { Command } from "../../components/Command";
import { Problem } from "../../components/Problem";
import { Seg } from "../../components/Seg";
import { show } from "../../format";
import { t } from "../../i18n";
import { lb } from "../../labels";
import { href } from "../../router";
import { useUi } from "../../ui";

type Kind = DelistingRow["kind"] | "all";
const KINDS: Kind[] = ["all", "forced", "merger", "suspension", "unknown"];

/** F-22: every delisted code of the store version, how it is classified and treated, and on what basis. Its title is the
 * fold's it is in. Which rule or entry of the overrides decided is said in developer mode. */
export function DelistingsSection() {
  const d = t.data.delistings;
  const { dev } = useUi();
  const query = useCall("data_delistings", {});
  const [kind, setKind] = useState<Kind>("all");
  if (query.error) return <Problem error={query.error} />;
  if (!query.data) return null;
  const data = query.data;
  const { approximate } = data.counts;
  const rows = data.rows.filter((r) => kind === "all" || r.kind === kind);
  return (
    <section className="col" aria-label={d.title}>
      {dev && (
        <div className="row small muted">
          <span className="tag">数据版本 {data.data_version}</span>
          <Command command={commandOf("data_delistings", {})} />
        </div>
      )}
      <div className="grid">
        <Stat label={d.total} value={data.counts.total} />
        {Object.entries(data.counts.kind).map(([k, n]) => (
          <Stat key={k} label={lb().of("delisting_kinds", k)} value={n} />
        ))}
      </div>
      <p className="note">
        {Object.entries(data.counts.treatment)
          .map(([k, n]) => `${lb().of("delisting_treatments", k)} ${n}`)
          .join(" · ")}
        {dev &&
          Object.entries(data.counts.classified_by)
            .map(([k, n]) => ` · ${d.by[k] ?? k} ${n}`)
            .join("")}
      </p>
      <p className="lead">{d.rules}</p>
      {approximate > 0 && <p className="approx-note">{d.approxNote(approximate)}</p>}
      {data.overrides && <span className="note">{d.overrides}</span>}
      {/* The desktop app only: its table as it is now is not the one these kinds were made with (or none was). */}
      {data.overrides_pending && <span className="small warn-text">{data.overrides_pending.hint}</span>}
      <Seg label={d.kind} value={kind} options={KINDS.map((k): [Kind, string] => [k, k === "all" ? d.all : lb().of("delisting_kinds", k)])} onChange={setKind} />
      <div className="tbl-wrap">
        <table className="tbl">
          <thead>
            <tr>
              <th>{d.code}</th>
              <th>{d.name}</th>
              <th>{d.delistDate}</th>
              <th>{d.day}</th>
              <th>{d.kind}</th>
              <th>{d.basis}</th>
              <th>{d.treatment}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.code} className={r.approximate ? "approx-row" : undefined}>
                <td>
                  <a className="link" href={href.stock(r.code, { date: r.day, from: "delistings" })}>
                    {r.code}
                  </a>
                </td>
                <td>{show(r.name)}</td>
                <td className="num">{show(r.delist_date)}</td>
                <td className="num">
                  {/* One that is held for good, with no date it leaves on, is handled on no day. */}
                  {r.day ?? (r.delist_date ? d.notInCalendar : show(null))}
                  {r.approximate && <span className="badge approx">{d.approximate}</span>}
                </td>
                <td>{lb().of("delisting_kinds", r.kind)}</td>
                <td>
                  {dev && <div>{d.by[r.classified_by]}</div>}
                  {r.evidence && <div className="note">{r.evidence}</div>}
                  {r.source && <div className="note">{r.source}</div>}
                  {r.last_bar && <div className="note">{d.lastBar(r.last_bar, show(r.last_close))}</div>}
                </td>
                <td>
                  <div>{lb().of("delisting_treatments", r.treatment)}</div>
                  {/* Display-only: a ratio shown as a percent. */}
                  {r.recovery !== null && <div className="note">{d.recovery(String(Number((r.recovery * 100).toPrecision(12))))}</div>}
                </td>
              </tr>
            ))}
            {rows.length === 0 && (
              <tr>
                <td colSpan={7} className="note">
                  {d.empty}
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** One backend count (data delistings counts; the page does not count rows). */
function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="stat">
      <span className="stat-l">{label}</span>
      <span className="stat-v num">{show(value)}</span>
    </div>
  );
}
