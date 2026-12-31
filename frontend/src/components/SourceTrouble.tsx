// A download that cannot go on (source/trouble.ts has the words). Waiting: why, when BaoStock is asked again, and 现在就试.
// Stopped: the card with what happened, what is there all the same and what the user can do now, with its buttons. A job
// that failed for another reason, or of the Python version, is said in the backend's words.
import { useEffect, useState } from "react";
import { useCallMutation } from "../api/client";
import type { JobInfo, Missing, SourceState } from "../api/types.gen";
import { localTime } from "../format";
import { useLabels } from "../labels";
import { shell } from "../shell";
import { ALONE, BLOCKED_PAGE, daysText, heardAt, isBrief, keptText, missingText, type Stop, stoppedBy, stops, triesNow, waits, wantsUpdate } from "../source/trouble";
import { updates } from "../update";
import { UpdateCheck } from "../update/UpdateBar";
import { Command } from "./Command";
import { Problem } from "./Problem";
import { SourceCheck } from "./SourceCheck";

/** Draws again once the time has come. */
function useNow(until: string | null | undefined): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const left = until ? Date.parse(until) - Date.now() : NaN;
    const at = new Date();
    setNow(at);
    if (!(left > 0)) return;
    const timer = setTimeout(() => setNow(new Date()), left + 50);
    return () => clearTimeout(timer);
  }, [until]);
  return now;
}

/** Whether a job is to be said to wait for BaoStock now: null while it does not, and while it only began to. */
export function useWaiting(job: JobInfo | null): JobInfo["source"] | null {
  const heard = job && heardAt(job);
  const now = useNow(heard ? new Date(heard).toISOString() : null);
  return job?.source && (!heard || now.getTime() >= heard) ? job.source : null;
}

/** 现在就试, beside the button that stops the job. */
export function TryNow({ job, className }: { job: JobInfo; className: string }) {
  const go = useCallMutation("jobs_try_now");
  if (!job.source || isBrief(job) || !triesNow(job.source.kind)) return null;
  return (
    <>
      <button type="button" className={className} disabled={go.isPending} onClick={() => go.mutate({ id: job.id })}>
        现在就试
      </button>
      {go.isError && <Problem error={go.error} />}
    </>
  );
}

/** Why a job waits and when it asks again; short: without what the user can do meanwhile. */
export function Waits({ job, short }: { job: JobInfo; short?: boolean }) {
  const L = useLabels();
  const now = useNow(job.source?.next_at);
  const said = job.source && waits(job.source, now, isBrief(job));
  if (!said) return <>{L.stage(job.stage, job.params) || job.text}</>;
  return (
    <>
      {said.why}。{said.when}
      {!short && `。${said.meanwhile && `${said.meanwhile}。`}已经下载的都在。`}
    </>
  );
}

/** What leads out of some kinds of trouble, below the words: BaoStock's own page for an address it has blocked, the check
 * for a newer WeQuant where that may be it. */
export function WayOut({ kind, onClosedDoor }: { kind: SourceState["kind"]; onClosedDoor: (closed: boolean) => void }) {
  if (kind === "blocked")
    return (
      <div className="row small">
        <span>BaoStock 的说明：</span>
        <span className="path" translate="no">
          {BLOCKED_PAGE}
        </span>
        {shell ? (
          <button type="button" className="btn sm soft" onClick={() => open("blocked", onClosedDoor)}>
            打开网页
          </button>
        ) : (
          <a className="btn sm soft" href={BLOCKED_PAGE} target="_blank" rel="noreferrer">
            打开网页
          </a>
        )}
        <Command command={BLOCKED_PAGE} label="复制地址" />
      </div>
    );
  return updates && wantsUpdate(kind) ? <UpdateCheck updates={updates} onInstall={() => undefined} /> : null;
}

function open(what: "log" | "blocked", onClosedDoor: (closed: boolean) => void) {
  onClosedDoor(false);
  shell!.show(what).catch(() => onClosedDoor(true));
}

/** Said where neither the log's folder nor the page could be opened. */
export const ClosedDoor = () => (
  <span className="small" role="status">
    没能打开。日志在哪里，“关于”里有写；网页的地址可以复制到浏览器里打开。
  </span>
);

export interface Again {
  start: () => void;
  busy: boolean;
  /** 继续 unless it starts anew. */
  label?: string;
  /** Why it cannot start now. */
  held?: string;
}

/** A job that has stopped before it was done. again: starts it again; without, the page has a button of its own for it.
 * by: what stopped it, where that is in its result and not the job's. */
export function StoppedCard({ job, head, again, onClose, by = stoppedBy(job) }: { job: JobInfo; head: string; again?: Again; onClose?: () => void; by?: Stop | null }) {
  const L = useLabels();
  const [closedDoor, setClosedDoor] = useState(false);
  const [now] = useState(() => new Date());
  const kept = by ? by.kept : job.kept;
  const said = by && stops(by.source, kept, now);
  const words = job.error?.detail?.length ? job.error.detail.map((d) => L.detail(d)) : [L.stage(job.stage, job.params) || job.text];
  const buttons = (
    <>
      {again && (
        <button type="button" className="btn sm" disabled={again.busy || !!again.held} title={again.held || undefined} onClick={again.start}>
          {again.label ?? "继续"}
        </button>
      )}
      {said && by!.source.kind !== "day_limit" && <SourceCheck />}
      {said && shell && (
        <button type="button" className="btn sm soft" onClick={() => open("log", setClosedDoor)}>
          打开日志
        </button>
      )}
      {onClose && (
        <button type="button" className="btn sm soft" onClick={onClose}>
          知道了
        </button>
      )}
    </>
  );
  if (!said)
    return (
      <div className="problem" role="alert">
        <strong>{head}</strong>
        <ul className="serrors">
          {words.map((word, i) => (
            <li key={i}>{word}</li>
          ))}
        </ul>
        {kept && <span>{keptText(job.kind, kept)}</span>}
        {(again || onClose) && <div className="row">{buttons}</div>}
      </div>
    );
  return (
    <div className="problem stopped" role="alert">
      <strong>{head}</strong>
      <dl>
        <dt>发生了什么</dt>
        <dd>{said.happened}</dd>
        <dt>保住了什么</dt>
        <dd>{keptText(job.kind, kept)}</dd>
        <dt>现在怎么办</dt>
        <dd>{again?.label ? said.todo.replaceAll("“继续”", `“${again.label}”`) : said.todo}</dd>
      </dl>
      <WayOut kind={by!.source.kind} onClosedDoor={setClosedDoor} />
      {(again || shell || onClose) && <div className="row">{buttons}</div>}
      {closedDoor && <ClosedDoor />}
    </div>
  );
}

/** The heading of a job that stopped: when, and what it was. */
export const stoppedAt = (job: JobInfo, what: string) => `${localTime(job.ended_at ?? job.created_at).slice(5)} ${what}`;

/** Before a download starts: what not to do meanwhile, and how many days it takes where that is more than one. */
export function BeforeDownload({ days }: { days: number | null | undefined }) {
  return (
    <>
      {daysText(days) && (
        <span className="small warn-text" role="note" aria-label="要分几天">
          {daysText(days)}
        </span>
      )}
      <span className="small sub" role="note" aria-label="下载期间">
        {ALONE}
      </span>
    </>
  );
}

/** The stocks whose bars could not be had. */
export function MissingStocks({ of }: { of: Missing | null | undefined }) {
  const text = missingText(of);
  if (!text) return null;
  return (
    <span className="small warn-text" role="note" aria-label="没有取全的股票">
      {text}
    </span>
  );
}
