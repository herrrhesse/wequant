// 数据: data problems with their proposed handling (approve or reject, view on the K-line; not in the desktop app),
// version history and storage, what the imports changed, delisting handling (folded), and where the data is kept
// (存储位置, with the trading calendar's span). Above them, under 更新到今天, which may put it right: a file of the data folder that does not read.
// The first-run setup is round 3 phase E.
import { useMemo, useState } from "react";
import { useAppBackend } from "../../api/app";
import { commandOf, useCall, useCallMutation } from "../../api/client";
import { useFolderCheck } from "../../api/folders";
import type { Resolution } from "../../api/types.gen";
import { Command } from "../../components/Command";
import { Problem, ReadFailed } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { UnreadableFiles } from "../../components/UnreadableFiles";
import { useLabels } from "../../labels";
import { href, type Route } from "../../router";
import { useUi } from "../../ui";
import { show } from "../../format";
import { DelistingsSection } from "./DelistingsSection";
import { ImportChanges } from "./ImportChanges";
import { Location } from "./Location";
import { Only } from "./Only";
import { ScopeCard } from "./ScopeCard";
import { fieldNames, suggestion } from "./resolution";
import { Storage, VersionHistory } from "./Versions";

export type DataRoute = Extract<Route, { page: "data" }>;
type Tab = "proposed" | "approved" | "rejected";
const TABS: [Tab, string][] = [
  ["proposed", "待批准"],
  ["approved", "已批准"],
  ["rejected", "已驳回"],
];

export function DataPage({ route }: { route: DataRoute }) {
  const app = useAppBackend();
  const calendar = useCall("data_calendar", {});
  // 存储位置's own look at the data folder (one request for both).
  const folder = useFolderCheck(useCall("data_status", {}).data?.home ?? null);
  return (
    <main className="page">
      <StatusBar />
      <UnreadableFiles check={folder.check} className="data-notice" />
      {app !== true && <DataProblems route={route} known={app !== null} />}
      <div className="split">
        <div className="main">
          <VersionHistory show={route.versions} />
        </div>
        <div className="aside">
          <Storage />
        </div>
      </div>
      <ImportChanges route={route} />
      <details className="card fold-card">
        <summary className="card-head">
          <h2>退市处理</h2>
          <span className="push small muted when-shut">展开 ▸</span>
          <span className="push small muted when-open">收起 ▾</span>
        </summary>
        <DelistingsSection />
      </details>
      <ScopeCard first={calendar.data?.first ?? null} open={route.extend} show={route.scope} />
      <Location
        calendar={
          calendar.data ? (
            <span className="small muted">
              交易日历 {calendar.data.first} 至 {calendar.data.last}，共 {show(calendar.data.dates.length)} 个交易日
            </span>
          ) : (
            <ReadFailed of={[calendar]} />
          )
        }
      />
    </main>
  );
}

/** Data problems with their proposed handling: the Python version's, as the desktop app settles them by itself. Not known
 * yet which of the two answers, nothing is asked. */
function DataProblems({ route, known }: { route: DataRoute; known: boolean }) {
  const [tab, setTab] = useState<Tab>("proposed");
  const res = useCall("data_resolve_list", known ? { status: tab, limit: 200, code: route.code, date: route.date } : null);
  // The bar columns' names for the suggestions (formula_vocab's own words); unread, the columns' codes.
  const vocab = useCall("formula_vocab", {});
  const names = useMemo(() => fieldNames(vocab.data?.fields ?? []), [vocab.data]);
  return (
    <section className="card" aria-label="数据问题">
      <div className="card-head">
        <h2>数据问题</h2>
        <span className="small muted">两个来源对不上、或者数据自己有矛盾时，这里列出建议的处理；批准后下次生成数据版本时生效。</span>
      </div>
      <div className="row">
        <div className="seg" role="group" aria-label="状态">
          {TABS.map(([k, label]) => (
            <button key={k} type="button" aria-pressed={tab === k} onClick={() => setTab(k)}>
              {label}
              {res.data && tab === k ? ` ${res.data.total}` : ""}
            </button>
          ))}
        </div>
        {(route.code || route.date) && <Only code={route.code} date={route.date} all={href.data()} />}
      </div>
      {res.isError && <Problem error={res.error} />}
      {res.data && res.data.rows.length === 0 && (
        <div className="empty">
          <span>
            {tab === "proposed"
              ? "现在没有要你决定的数据问题。更新数据时，如果两个来源对不上，这里会列出建议的处理，等你批准或驳回。"
              : tab === "approved"
                ? "还没有批准过的处理。"
                : "还没有驳回过的处理。"}
          </span>
        </div>
      )}
      {res.data?.rows.map((r) => <ResolutionRow key={`${r.code}/${r.date}/${r.kind}`} r={r} names={names} />)}
    </section>
  );
}

function ResolutionRow({ r, names }: { r: Resolution; names: Map<string, string> }) {
  const L = useLabels();
  const ui = useUi();
  const [note, setNote] = useState("");
  const scope = { code: r.code, date: r.date, kind: r.kind };
  const approve = useCallMutation("data_resolve_approve", ["data_resolve_list", "data_status"]);
  const reject = useCallMutation("data_resolve_reject", ["data_resolve_list", "data_status"]);
  return (
    <div className="inner issue">
      <div className="row">
        <span className={`badge ${r.level === "error" ? "level-error" : r.level === "suspicious" ? "warn" : ""}`}>{L.of("anomaly_levels", r.level)}</span>
        <span className="b">{r.code}</span>
        <span className="num sub">{r.date}</span>
        <span className="b">{L.of("issue_kinds", r.kind)}</span>
        <a className="link small push" href={href.stock(r.code, { date: r.date, from: "data" })}>
          在 K 线上查看 ›
        </a>
      </div>
      <span className="small sub">{L.help("issue_kinds", r.kind)}</span>
      <span className="small">建议：{suggestion(r.take, r.fields, names)}</span>
      {/* The backend's own sentence, in English: folded away outside developer mode. */}
      {r.evidence &&
        (ui.dev ? (
          <span className="mono small">{r.evidence}</span>
        ) : (
          <details className="small">
            <summary>原始说明（英文）</summary>
            <span className="sub">{r.evidence}</span>
          </details>
        ))}
      {r.status === "proposed" && (
        <div className="row">
          <input className="input grow" aria-label="批注" placeholder="批注（可选）" value={note} onChange={(e) => setNote(e.target.value)} />
          <button type="button" className="btn sm" disabled={approve.isPending} onClick={() => approve.mutate({ ...scope, note: note || "批准" })}>
            批准
          </button>
          <button type="button" className="btn sm soft" disabled={reject.isPending} onClick={() => reject.mutate({ ...scope, note: note || "驳回" })}>
            驳回
          </button>
        </div>
      )}
      {r.status !== "proposed" && r.approval && <span className="note">批注：{r.approval}</span>}
      {(approve.isError || reject.isError) && <Problem error={approve.error ?? reject.error} />}
      {ui.dev && (
        <div className="dev-row">
          <Command command={commandOf("data_resolve_approve", { ...scope, note: "…" })} label="复制批准命令" />
        </div>
      )}
    </div>
  );
}
