// 导入时的改动: what the imports and updates dropped, changed or flagged, folded. How many of them are errors is said
// beside the title, and unfolded the errors come first and are marked. In the desktop app, which has no data problems
// to decide on, a link for one stock and day (the stock page's) opens it with only those.
import { useQueries } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { useAppBackend } from "../../api/app";
import { queryOf, useCall } from "../../api/client";
import type { IssueRow } from "../../api/types.gen";
import { ReadFailed } from "../../components/Problem";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { tx } from "../../text";
import type { DataRoute } from "./DataPage";
import { errorKinds, errorsFirst } from "./issues";
import { Only } from "./Only";

const LIMIT = 200;

export function ImportChanges({ route }: { route: DataRoute }) {
  const { code, date, changes: open } = route;
  const L = useLabels();
  const app = useAppBackend();
  const [fold, setFold] = useState(!open);
  const only = app === true && (code !== null || date !== null);
  const asked = { limit: LIMIT, codes: code ? [code] : null, ...(only && date ? { start: date, end: date } : {}) };
  const issues = useCall("data_issues", (code || date) && app === null ? null : asked);
  const kinds = useCall("labels", {}).data?.issue_kinds;
  const errors = useMemo(() => errorKinds(issues.data?.counts ?? [], kinds), [issues.data, kinds]);
  const first = issues.data?.rows ?? [];
  // The rows come by stock, so the errors may all be beyond the first of them: they are asked for kind by kind, once
  // they are to be seen.
  const missing = !fold && issues.data && issues.data.total > first.length ? [...errors.keys()] : [];
  const reads = useQueries({ queries: missing.map((kind) => queryOf("data_issues", { ...asked, kind })) });
  const reading = reads.some((q) => q.isPending);
  const byKind = new Map(missing.flatMap((kind, i): [string, IssueRow[]][] => (reads[i]?.data ? [[kind, reads[i].data.rows]] : [])));
  const rows = errorsFirst(first, new Set(errors.keys()), byKind, LIMIT);
  const wrong = [...errors.values()].reduce((sum, n) => sum + n, 0);

  // Opened by a link, each time one is followed, and brought into view once what is above it and the rows are there.
  const ref = useRef<HTMLElement>(null);
  const above = useCall("data_status", {});
  const linked = only || open;
  const ready = linked && !above.isPending && !issues.isPending;
  useEffect(() => {
    if (linked) setFold(false);
  }, [linked, route]);
  useEffect(() => {
    if (ready) ref.current?.scrollIntoView({ block: "start" });
  }, [ready, route]);

  return (
    <section ref={ref} className="card" aria-label="导入时的改动">
      <button type="button" className="card-head fold" aria-expanded={!fold} onClick={() => setFold(!fold)}>
        <h2>导入时的改动</h2>
        <span className="small muted">
          {issues.data ? `${issues.data.total} 条` : ""}
          {wrong > 0 && (
            <>
              ，其中 <b className="warn-text">{wrong} 条是错误</b>
            </>
          )}
        </span>
        <span className="push small muted">{fold ? "展开 ▸" : "收起 ▾"}</span>
      </button>
      {only && (
        <div className="row">
          <Only code={code} date={date} all={href.dataChanges()} />
        </div>
      )}
      {/* Said folded or not: a failed read would otherwise read as no count and nothing to unfold. */}
      <ReadFailed of={[issues, ...reads]} />
      {!fold && issues.data?.total === 0 && <span className="note">{only ? "这里没有改动。" : "导入时没有改动数据。"}</span>}
      {!fold && reading && <span className="note">{tx.app.loading}</span>}
      {!fold && !reading && rows.length > 0 && (
        <div className="tbl-wrap">
          <table className="tbl">
            <thead>
              <tr>
                <th>股票</th>
                <th>日期</th>
                <th>问题</th>
                <th>处理</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(({ row: r, error }, i) => (
                <tr key={i}>
                  <td>
                    <a className="link" href={href.stock(r.code, { date: r.date, from: "data" })}>
                      {r.code}
                    </a>
                  </td>
                  <td className="num">{r.date}</td>
                  <td title={L.help("issue_kinds", r.kind)}>
                    {error && <span className="badge level-error">{L.of("anomaly_levels", "error")}</span>} {L.name("issue_kinds", r.kind)}
                  </td>
                  <td title={L.help("issue_actions", r.action)}>{L.name("issue_actions", r.action)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!fold && !reading && issues.data && rows.length < issues.data.total && rows.length > 0 && <span className="note">这里只列出 {rows.length} 条{wrong > 0 ? "，错误排在最前面" : ""}。</span>}
    </section>
  );
}
