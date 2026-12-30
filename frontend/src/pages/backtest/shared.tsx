// Pieces the screen and backtest pages share: warnings (code + backend text) and anomaly uses.
import type { AnomalyUse, ErrorBody, JobInfo, RunRow, Warning } from "../../api/types.gen";
import { t } from "../../i18n";
import { Stock } from "../../components/Stock";
import { WarningText } from "../../components/WarningText";
import { href } from "../../router";
import { lb, type LabelBook } from "../../labels";
import { named } from "../../runs/compare";

const r = t.runs;

/** An error in words a user reads, its Chinese labels; "" where it has none. */
export function errorWords(L: LabelBook, e: ErrorBody | null): string {
  const details = (e?.detail ?? []).map((d) => L.detail(d)).filter(Boolean);
  return details.join("；") || (e && L.help("exits", e.name)) || "";
}

/** Why a job failed: its error in words, else the stage sentence. */
export const failure = (L: LabelBook, job: JobInfo): string => errorWords(L, job.error as ErrorBody | null) || L.stage(job.stage, job.params);

/** What the desktop app marks a run with, beside its name: from the Python version, by rules changed since. */
export function RunMarks({ run }: { run: Pick<RunRow, "from_python" | "outdated"> }) {
  return (
    <>
      {run.from_python && (
        <span className="tag run-mark" title={r.fromPythonTip}>
          {r.fromPython}
        </span>
      )}
      {run.outdated && (
        <span className="tag run-mark" title={r.outdatedTip}>
          {r.outdated}
        </span>
      )}
    </>
  );
}

export function WarningList({ warnings, empty }: { warnings: Warning[]; empty: string }) {
  if (!warnings.length) return <span className="note">{empty}</span>;
  return (
    <>
      <ul className="warn-list plain">
        {warnings.map((w, i) => (
          <li key={`${w.code}/${i}`}>
            <strong>{lb().warningName(w.code)}</strong>
            <div className="sub">
              <WarningText w={w} />
            </div>
          </li>
        ))}
      </ul>
    </>
  );
}

export function AnomalyTable({ rows }: { rows: AnomalyUse[] }) {
  return (
    <div className="tbl-wrap" style={{ maxHeight: 300 }}>
      <table className="tbl">
        <thead>
          <tr>
            <th>{r.acols.level}</th>
            <th>{r.acols.date}</th>
            <th>{r.acols.code}</th>
            <th>{r.acols.channel}</th>
            <th>{r.acols.anomaly}</th>
            <th>{r.acols.kind}</th>
            <th>{r.acols.root}</th>
            <th>{r.acols.decision}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((a, i) => (
            <tr key={`${a.date}/${a.code}/${a.channel}/${a.seq}/${i}`} className={`level-${a.level}`}>
              <td>
                <span className={a.level === "error" ? "badge level-error" : a.level === "suspicious" ? "badge warn" : "badge"}>{lb().name("anomaly_levels", a.level)}</span>
              </td>
              <td className="num">{a.date}</td>
              <td>
                <Stock code={a.code} to={href.stock(a.code, { date: a.anomaly_date ?? a.date, from: "run" })} />
              </td>
              <td>{named(r.channels, a.channel)}</td>
              <td className="num">{a.anomaly_date}</td>
              <td>
                {lb().name("issue_kinds", a.kind)} <span className="code-sub">{lb().name("anomaly_classes", a.anomaly_class)}</span>
              </td>
              <td>{a.root ?? t.common.none}</td>
              <td>{a.decision ? named(r.actions, a.decision) : a.order_status ?? t.common.none}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
