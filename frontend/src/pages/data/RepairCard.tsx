// 下载和修补: what the user can do about a download that does not go on, and about bars that are missing (the desktop
// app's). 检查连接 looks whether BaoStock can be used now; 补齐缺的行情 looks what is missing anywhere in the data, asks
// BaoStock for that alone, and saves it as a new version; 重新下载一只股票 replaces one that is wrong.
import { useEffect, useRef, useState } from "react";
import { useCall, useCallMutation } from "../../api/client";
import { current, finished, newest, useJobs, useJustEnded, useOwnJob } from "../../api/jobs";
import type { FillResult, JobInfo, RefetchResult } from "../../api/types.gen";
import { about, JobBar } from "../../components/JobBar";
import { Problem } from "../../components/Problem";
import { SourceCheck } from "../../components/SourceCheck";
import { BeforeDownload, MissingStocks, StoppedCard, stoppedAt } from "../../components/SourceTrouble";
import { StockPick } from "../../components/StockPick";
import { StopJob } from "../../components/StopJob";
import { href } from "../../router";
import { absentText, filledText, lacks } from "../../source/repair";
import { stoppedBy } from "../../source/trouble";
import { isOwn } from "./ScopeCard";

export function RepairCard({ show, stock }: { show: boolean; stock: string | null }) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    if (show) ref.current?.scrollIntoView({ block: "start" });
  }, [show, stock]);
  return (
    <section className="card" aria-label="下载和修补" ref={ref}>
      <div className="card-head">
        <h2>下载和修补</h2>
      </div>
      <div className="repair" role="group" aria-label="检查连接">
        <span className="b">检查连接</span>
        <span className="small sub">下载不动时，先看看 BaoStock 现在能不能用，卡在哪一步。</span>
        <div className="row">
          <SourceCheck />
        </div>
      </div>
      <Fill />
      <Refetch code={stock} />
    </section>
  );
}

/** The job of a kind that is going, else the newest while there is something to say of it (said), and starting one. */
function useOne(kind: "data_fill" | "data_refetch", said: (job: JobInfo, justEnded: boolean) => boolean) {
  const { here, mine } = useJobs();
  const justEnded = useJustEnded();
  const [started, setStarted] = useState<JobInfo | null>(null);
  const last = newest(mine, kind);
  const job = useOwnJob(started, current(mine.filter((j) => j.kind === kind))?.id ?? (last && said(last, justEnded(last)) ? last.id : null), here);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const start = (request: object) => void begin.mutateAsync({ kind, request: { ...request } }).then(setStarted, () => undefined);
  return { job, active: !!job && !finished(job), begin, start };
}

function Fill() {
  const status = useCall("data_status", {}).data;
  const own = isOwn(status);
  // Looking through all of the data takes a second or more and much memory: only once the user asks. What earlier downloads
  // noted down is known without, and does not say that nothing else is missing.
  const [looks, setLooks] = useState(false);
  const ahead = useCall("data_fill_estimate", status && !own && looks ? {} : null);
  // One that was paused or failed goes on from there, however long ago; what one came to is said until WeQuant is closed.
  const { job, active, begin, start } = useOne("data_fill", (last, justEnded) => last.state !== "succeeded" || justEnded);
  const it = ahead.data ? lacks(ahead.data) : null;
  const stopped = stoppedBy(job);
  return (
    <div className="repair" role="group" aria-label="补齐缺的行情">
      <span className="b">补齐缺的行情</span>
      {own ? (
        <span className="small sub">这份数据是你自己导入的，缺的行情 BaoStock 不能替你补：请把缺的行加进你的文件，再导入到一个空的文件夹。</span>
      ) : (
        <>
          <span className="small sub">有的股票缺了几天时用：只向 BaoStock 要缺的，补好以后存成一个新版本。</span>
          {ahead.isError && <Problem error={ahead.error} />}
          {looks && !ahead.data && !ahead.isError && <span className="small muted">正在查整份数据缺哪些…</span>}
          {!looks && !active && (
            <>
              <MissingStocks of={status?.missing} />
              {status?.absent && <span className="small sub">{absentText(status.absent, !!status.missing)}</span>}
              {job?.state === "cancelled" && <span className="small sub">已暂停，已经下载的保留。</span>}
            </>
          )}
          {it && !active && <span className={ahead.data!.missing ? "small warn-text" : "small"}>{it.missing}</span>}
          {it?.absent && !active && <span className="small sub">{it.absent}</span>}
          {job && active && (
            <JobBar job={job} label="补齐缺的行情">
              <StopJob key={job.id} job={job} label="暂停" className="btn sm soft" />
              <span className="small muted">暂停后已经下载的保留，再点就接着下。</span>
            </JobBar>
          )}
          {job?.state === "succeeded" && <Filled id={job.id} />}
          {looks && job?.state === "cancelled" && ahead.data?.missing && <span className="small sub">已暂停，已经下载的保留。</span>}
          {job?.state === "failed" && <StoppedCard job={job} head={stoppedAt(job, "没有补完")} again={stopped ? { start: () => start({}), busy: begin.isPending } : undefined} />}
          {!looks && !active && !stopped && status && (
            <div className="row">
              {job?.state === "cancelled" ? (
                <button type="button" className="btn sm" disabled={begin.isPending} onClick={() => start({})}>
                  继续
                </button>
              ) : (
                <button type="button" className="btn sm soft" onClick={() => setLooks(true)}>
                  查一查缺哪些
                </button>
              )}
            </div>
          )}
          {ahead.data && !active && !stopped && (ahead.data.missing || ahead.data.absent) && (
            <>
              {ahead.data.missing && <BeforeDownload days={ahead.data.calendar_days} />}
              <div className="row">
                <button type="button" className={ahead.data.missing ? "btn sm" : "btn sm soft"} disabled={begin.isPending} onClick={() => start({})}>
                  {!ahead.data.missing ? "再问一次 BaoStock" : job?.state === "cancelled" ? "继续" : "补齐"}
                </button>
                <span className="small muted">预计{about(ahead.data.seconds)}</span>
              </div>
            </>
          )}
          {begin.isError && <Problem error={begin.error} />}
        </>
      )}
    </div>
  );
}

function Filled({ id }: { id: number }) {
  const result = useCall("jobs_result", { id });
  const out = result.data && "status" in result.data ? (result.data as FillResult) : null;
  if (result.isError) return <Problem error={result.error} />;
  if (!out) return null;
  return (
    <span className={out.status === "nothing_came" ? "small sub" : "small ok b"} role="status" aria-label="这次补了什么">
      {filledText(out)}
    </span>
  );
}

/** One stock whose bars look wrong, downloaded again from its first day. code: the one the user came from. */
function Refetch({ code }: { code: string | null }) {
  const [picked, setPicked] = useState<{ code: string; name: string | null } | null>(null);
  const found = useCall("data_securities", code ? { query: code, limit: 1 } : null).data?.rows.find((r) => r.code === code);
  const came = code ? { code, name: found?.name ?? null } : null;
  useEffect(() => setPicked(null), [code]);
  const stock = picked ?? came;
  const { job, active, begin, start } = useOne("data_refetch", (_, justEnded) => justEnded);
  const of = typeof job?.request.code === "string" ? job.request.code : null;
  return (
    <div className="repair" role="group" aria-label="重新下载一只股票">
      <span className="b">重新下载一只股票</span>
      <span className="small sub">某只股票的价格、成交量或复权看着不对时用。只换这一只，别的股票都不动；和原来有不同才存成新版本，不满意可以在“版本历史”里退回。</span>
      {job && active ? (
        <JobBar job={job} label={`重新下载 ${of ?? ""}`}>
          <StopJob key={job.id} job={job} label="取消" className="btn sm soft" />
        </JobBar>
      ) : (
        <>
          <div className="row">
            <StockPick label="要重新下载的股票" code={stock?.code ?? null} name={stock?.name} onPick={(c, name) => setPicked({ code: c, name })} />
            <button type="button" className="btn sm" disabled={!stock || begin.isPending} onClick={() => stock && start({ code: stock.code })}>
              重新下载{stock ? ` ${stock.name ?? stock.code}` : ""}
            </button>
          </div>
          {job?.state === "succeeded" && <Refetched id={job.id} />}
          {job?.state === "failed" && <StoppedCard job={job} head={stoppedAt(job, `${of ?? "这只股票"}没有重新下载成`)} again={stoppedBy(job) && of ? { start: () => start({ code: of }), busy: begin.isPending, label: "再下载一次" } : undefined} />}
        </>
      )}
      {begin.isError && <Problem error={begin.error} />}
    </div>
  );
}

function Refetched({ id }: { id: number }) {
  const result = useCall("jobs_result", { id });
  const out = result.data && "factors_kept" in result.data ? (result.data as RefetchResult) : null;
  if (result.isError) return <Problem error={result.error} />;
  if (!out) return null;
  return (
    <span className="small" role="status" aria-label="重新下载的结果">
      {out.text}。
      {out.status === "changed" && (
        <a className="link" href={href.dataVersions()}>
          去版本历史 ›
        </a>
      )}
    </span>
  );
}
