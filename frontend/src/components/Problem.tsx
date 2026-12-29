// How a failed request reads on the page: the backend's ErrorBody explained by its status, or "backend not running".
// In the desktop app (IPC) the backend is inside the app: nothing tells the user to run a command in a terminal, and
// an operation it cannot do yet (not_ported) says so in one plain sentence.
import { useState } from "react";
import { useAppBackend } from "../api/app";
import { unread, useCall } from "../api/client";
import { ApiError, notPorted, Unreachable } from "../api/http";
import { Cancelled, Failed, IPC } from "../api/transport";
import { t } from "../i18n";
import { useLabels } from "../labels";
import { href, parse } from "../router";
import { tx } from "../text";
import { useUi } from "../ui";

const p = t.problem;
/** Errors a retry cannot clear (something must be installed first): no retry button. */
const NO_RETRY = new Set(["source_missing"]);

/** One error, explained. 422 errors are usually located on controls instead; this is the fallback. A dialog the user
 * closed (Cancelled) is no error: nothing. head, when given, says what failed in place of the heading of a refusal (422)
 * or of something not found (404), and so do the operations of problem.refused by themselves, and of a lock (409) the
 * backend explains: it is not always the data that is busy. An unreachable source or the program's own failure keeps its
 * own. A refusal because the data does not open is no wrong request either, and in the desktop app leads to
 * the data page, where the user can do something about it. */
export function Problem({ error, onRetry, head: what }: { error: unknown; onRetry?: () => void; head?: string }) {
  const { dev } = useUi();
  const L = useLabels();
  if (error instanceof Cancelled) return null;
  if (error instanceof Unreachable) return <p className="problem">{IPC ? p.appUnreachable : p.unreachable}</p>;
  if (error instanceof Failed) return <p className="problem">{error.message}</p>;
  if (!(error instanceof ApiError)) return <p className="problem">{String(error)}</p>;
  if (notPorted(error)) return <NotPorted error={error} />;
  const b = error.body;
  const explained = error.status === 409 && b.detail?.some((d) => d.hint);
  const broken = error.status === 422 && b.detail?.some((d) => d.code === "data_root_incomplete") ? p.broken : null;
  const own = error.status === 404 || error.status === 422 || explained ? (what ?? p.refused[error.operation] ?? broken) : null;
  const head =
    own ?? (error.status === 404 ? p.notFound : error.status === 409 ? p.locked : error.status === 503 ? p.unavailable : error.status >= 500 ? p.internal : p.usage);
  return (
    <div className="problem" role="alert">
      <strong>{head}</strong>
      {dev && <div className="mono small">{b.message}</div>}
      {b.detail && b.detail.length > 0 && (
        <ul className="serrors">
          {b.detail.map((d, i) => (
            <li key={i}>
              {L.detail(d)}
              {dev && <span className="mono"> · {d.code} · {(d.loc ?? []).join(".")} · {d.message}</span>}
            </li>
          ))}
        </ul>
      )}
      {broken && <ToData />}
      {error.status === 422 && b.complete === false && <div className="note">{p.incomplete}</div>}
      {dev && error.status >= 500 && error.status !== 503 && <CopyReport text={`${error.operation} ${error.status} ${b.name}: ${b.message}`} />}
      {(error.status === 409 || error.status === 503) && onRetry && !b.detail?.some((d) => NO_RETRY.has(d.code)) && (
        <button type="button" className="cmd" onClick={onRetry}>
          {p.retry}
        </button>
      )}
    </div>
  );
}

/** The way to the data page, in the desktop app; not on that page, nor in the setup wizard, which would only come back.
 * A part of its own: it asks for the settings, and where those do not read, a Problem that asked for them again each time
 * it is shown would come and go. */
function ToData() {
  const app = useAppBackend() === true;
  const { page } = parse(location.hash);
  if (!app || page === "data" || page === "setup") return null;
  return (
    <a className="link" href={href.data()}>
      {p.toData}
    </a>
  );
}

/** The first failure among the reads a part of the page shows (each a useCall result), else nothing. A read that
 * failed is said where its result would be: never left blank, never "正在读取…" for good, never shown as empty. */
export function ReadFailed({ of }: { of: readonly { isError: boolean; error: unknown }[] }) {
  const failed = of.find((q) => q.isError);
  return failed ? <Problem error={failed.error} /> : null;
}

/** Under a stock search that failed, where the stocks found would be. */
export function SearchFailed() {
  return (
    <div className="search-pop">
      <span className="search-none" role="alert">
        {tx.search.failed}
      </span>
    </div>
  );
}

/** As ReadFailed, for something minor: one small line in its place, with the backend's reason if it gives one; so: what
 * follows from it for the user, a sentence. */
export function ReadFailedLine({ of, what, so }: { of: readonly { isError: boolean; error: unknown }[]; what: string; so?: string }) {
  const L = useLabels();
  const failed = of.find((q) => q.isError);
  if (!failed) return null;
  const why = failed.error instanceof ApiError ? (failed.error.body.detail ?? []).map((d) => L.detail(d)).filter(Boolean) : [];
  return (
    <span className="small warn-text" role="alert">
      {why.length > 0 ? `${p.unreadWhy(what, why.join("；"))}${so ? "。" : ""}` : p.unread(what)}
      {so}
    </span>
  );
}

/** The labels did not read: names and warnings are then blank wherever a page shows them. Said once a page. */
export function LabelsFailed() {
  const q = useCall("labels", {});
  return unread(q) ? <ReadFailedLine of={[{ isError: true, error: q.error }]} what={tx.status.labels} so={tx.status.labelsSo} /> : null;
}

/** An operation the desktop app cannot do yet: the plain sentence; the raw ErrorBody only in developer mode. */
function NotPorted({ error }: { error: ApiError }) {
  const { dev } = useUi();
  return (
    <div className="problem" role="alert">
      <strong>{p.notPorted}</strong>
      <span>{p.notPortedNote}</span>
      {dev && <div className="mono small">{`${error.operation} · ${error.body.name} · ${error.body.message}`}</div>}
    </div>
  );
}

function CopyReport({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="cond-row">
      <span className="mono note">{text}</span>
      <button
        type="button"
        className="cmd"
        onClick={() =>
          navigator.clipboard.writeText(text).then(
            () => setCopied(true),
            () => {},
          )
        }
      >
        {copied ? t.common.copied : p.copyReport}
      </button>
    </div>
  );
}

/** Full page: the backend did not answer. Never falls back to sample data. */
export function BackendDown({ onRetry }: { onRetry: () => void }) {
  return IPC ? <AppDown onRetry={onRetry} /> : <ServeDown onRetry={onRetry} />;
}

/** The desktop app's own backend did not answer: retry, else reopen the app. */
function AppDown({ onRetry }: { onRetry: () => void }) {
  return (
    <main className="page">
      <section className="card backend-down" role="alert" aria-label={p.appDownTitle}>
        <h1>{p.appDownTitle}</h1>
        <p className="lead">{p.appDownLead}</p>
        <div className="cond-row">
          <button type="button" className="btn" onClick={onRetry}>
            {p.retry}
          </button>
        </div>
        <span className="note">{p.appDownNote}</span>
      </section>
    </main>
  );
}

/** No `wequant serve` answered: the command to start it. */
function ServeDown({ onRetry }: { onRetry: () => void }) {
  const [copied, setCopied] = useState(false);
  return (
    <main className="page">
      <section className="card backend-down" role="alert" aria-label={p.downTitle}>
        <h1>{p.downTitle}</h1>
        <p className="lead">{p.downLead}</p>
        <div className="cond-row">
          <code className="mono down-cmd">{p.serveCommand}</code>
          <button
            type="button"
            className="cmd"
            onClick={() =>
              navigator.clipboard.writeText(p.serveCommand).then(
                () => setCopied(true),
                () => {},
              )
            }
          >
            {copied ? t.common.copied : t.common.copy}
          </button>
          <button type="button" className="btn" onClick={onRetry}>
            {p.retry}
          </button>
        </div>
        <span className="note">{p.downNote}</span>
      </section>
    </main>
  );
}
