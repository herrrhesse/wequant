// 数据范围: which stocks the data holds and from when (the backend's layers, e.g. 沪深全部 from 2023-11, 沪深300 +
// 中证500 from 2005-04) and how many have daily bars. Widening it ("扩大数据范围…") picks what to add, with the
// backend's count and time for each choice, and runs in the background (status bar and here; pause and carry on:
// what was committed stays). Going further back in time is the history backfill, which stops, with the backend's
// reason, where an index's member list ends.
import { useEffect, useRef, useState } from "react";
import { useCall, useCallMutation } from "../../api/client";
import { size } from "../../api/files";
import { useFolderCheck } from "../../api/folders";
import { current, finished, useJobs, useJustEnded, useOwnJob } from "../../api/jobs";
import type { BackfillFloor, DataScope, DataStatus, ExtendEstimate, ExtendResult, JobInfo } from "../../api/types.gen";
import { historyStop, stopNote, stopYear } from "../../components/history";
import { useScopes } from "../../components/IndexSeg";
import { about, fillYears, JobBar } from "../../components/JobBar";
import { Problem } from "../../components/Problem";
import { BeforeDownload, MissingStocks, StoppedCard, stoppedAt } from "../../components/SourceTrouble";
import { StopJob } from "../../components/StopJob";
import { show } from "../../format";
import { useLabels } from "../../labels";
import { stoppedBy } from "../../source/trouble";
import { DEFAULT_PICK, OwnList, type Pick, SCOPE_INDEXES, scopeOf } from "../setup/Scope";

/** The label of a running data_extend or data_backfill job: what it fills in and the years it is at now. */
export function fillLabel(job: JobInfo, back = "2000"): string {
  const years = fillYears(job);
  if (job.kind === "data_extend") return `扩大数据范围${job.params.name ? `：${job.params.name}` : ""}${years ? ` · 正在补 ${years}` : ""}`;
  return `后台补齐更早的历史（到 ${back} 年）${years ? ` · 正在补 ${years}` : ""}`;
}

/** The job of a kind to show: the one going, else the newest if it was paused or failed (why, and carrying on, are in this
 * card, never in the status bar), or is done, where that is still said (done). */
function goingOrStopped(jobs: JobInfo[], kind: string, done: (job: JobInfo) => boolean = () => false): number | null {
  const own = jobs.filter((j) => j.kind === kind);
  const newest = own.reduce<JobInfo | null>((a, j) => (!a || j.id > a.id ? j : a), null);
  return current(own)?.id ?? (newest && (newest.state !== "succeeded" || done(newest)) ? newest.id : null);
}

const month = (d: string) => d.slice(0, 7);

function useExtendEstimate(scope: DataScope | null) {
  return useCall("data_extend_estimate", scope ? { scope } : null);
}

export function ScopeCard({ first, open, show: shown }: { first: string | null; open?: boolean; show?: boolean }) {
  const status = useCall("data_status", {});
  const scope = status.data?.scope ?? null;
  const { here, mine } = useJobs();
  const [started, setStarted] = useState<JobInfo | null>(null);
  const job = useOwnJob(started, goingOrStopped(mine, "data_extend", useJustEnded()), here);
  const [choosing, setChoosing] = useState(!!open);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const ref = useRef<HTMLElement>(null);
  const active = !!job && !finished(job);
  // Opened by a link (去扩大数据范围; 去数据页继续 only shows the card), also while this page is already showing.
  useEffect(() => {
    if (open) setChoosing(true);
    if (open || shown) ref.current?.scrollIntoView({ block: "start" });
  }, [open, shown]);
  // An extension to carry on, as the data says: the widest layer does not reach back to the data's first day (the
  // narrowest layer's since). The backend carries on from where it stopped, whatever happened to the job (the queue
  // keeps only the newest jobs, a restart forgets them). A paused job is a fallback only when nothing was committed.
  const layers = scope?.layers ?? [];
  const firstDay = layers.at(-1)?.since ?? null;
  const wider = layers.length > 1 && firstDay && layers[0]!.since > firstDay ? layers[0]! : null;
  // Every stock of the market from the first day: nothing left to widen to (a deeper history is the backfill's).
  const whole = !!layers[0]?.all && !wider && !active;
  const paused = job?.state === "cancelled";
  const stopped = paused || job?.state === "failed" ? (job?.request.scope as DataScope | undefined) : undefined;
  const resume: DataScope | null = active ? null : wider ? { all: !!wider.all, indexes: wider.indexes ?? [], stocks: wider.stocks ?? [] } : (stopped ?? null);
  const start = async (s: DataScope, poolName: string | null) => {
    const j = await begin.mutateAsync({ kind: "data_extend", request: { scope: s, pool_name: poolName } });
    setChoosing(false);
    setStarted(j);
  };

  const goOn = () => resume && void start(resume, wider ? null : ((job?.request.pool_name as string | null | undefined) ?? null)).catch(() => undefined);

  return (
    <section className="card" aria-label="数据范围" ref={ref}>
      <div className="card-head wrap">
        <h2>数据范围</h2>
        {scope && (
          <span className="small sub">
            {layers.length === 1 ? `${layers[0]!.label} · ${month(layers[0]!.since)} 起` : ""}
            {scope.stock_count > 0 ? `${layers.length === 1 ? " · " : ""}有日线的股票 ${show(scope.stock_count)} 只` : ""}
          </span>
        )}
        {whole ? (
          <span className="small muted push">已包含沪深全部股票</span>
        ) : (
          <button type="button" className="btn push" disabled={!scope || active || choosing || begin.isPending} onClick={() => setChoosing(true)}>
            扩大数据范围…
          </button>
        )}
      </div>
      {layers.length > 1 && (
        <div className="scope-layers" aria-label="各部分的起始日">
          {layers.map((l) => (
            <span key={l.label + l.since} className="row tight small">
              <span className="b">{l.label}</span>
              <span className="sub">{l.since} 起</span>
            </span>
          ))}
        </div>
      )}
      {status.isError && <Problem error={status.error} />}
      <MissingStocks of={status.data?.missing} />
      {choosing && scope && !whole && <Extend own={isOwn(status.data)} home={status.data?.home ?? null} since={scope.first_date} busy={begin.isPending} error={begin.error} onStart={start} onCancel={() => { setChoosing(false); begin.reset(); }} />}
      {job && active && (
        <JobBar job={job} label={fillLabel(job)}>
          <StopJob key={job.id} job={job} label="暂停" className="btn sm soft" />
          <span className="small muted">暂停后已补上的部分保留，随时可以接着补。</span>
        </JobBar>
      )}
      {resume && !choosing && (
        <div className="row">
          <span className="small sub">
            {paused ? "扩大数据范围已暂停，已经补上的部分保留。" : ""}
            {wider ? `${wider.label}已补到 ${wider.since}，更早的部分还没补。` : ""}
          </span>
          {!stoppedBy(job) && (
            <button type="button" className="btn sm soft" disabled={begin.isPending} onClick={goOn}>
              继续扩大{firstDay ? `（补到 ${firstDay}）` : ""}
            </button>
          )}
        </div>
      )}
      {job?.state === "succeeded" && !choosing && <Widened id={job.id} whole={!wider} />}
      {job?.state === "failed" && !whole && <StoppedCard job={job} head={stoppedAt(job, KEPT)} again={stoppedBy(job) && resume && !choosing ? { start: goOn, busy: begin.isPending } : undefined} />}
      <History first={scope?.first_date ?? first} floor={scope?.backfill_floor ?? null} floors={scope?.member_floors ?? []} done={!!scope?.no_earlier} own={isOwn(status.data)} />
    </section>
  );
}

/** The data began with the user's own files; every later version says so too. */
const isOwn = (status?: DataStatus) => typeof (status?.meta.source as { own_until?: unknown } | null | undefined)?.own_until === "string";

/** What a widening that is done came to, with the backend's words for what it has to say besides (stocks it has no data
 * of, say). One that brought no days is not said to have changed the data: there was nothing to fetch, or the data only took
 * note of the scope (the app's, as a version without days). whole: no layer of the data is left to fill in, else that is
 * said above. */
function Widened({ id, whole }: { id: number; whole: boolean }) {
  const result = useCall("jobs_result", { id });
  const out = result.data && "layers" in result.data ? (result.data as ExtendResult) : null;
  if (result.isError) return <Problem error={result.error} />;
  if (!out) return null;
  return (
    <div className="col tight">
      {out.segments.some((s) => s.days > 0) && whole && <span className="small ok b">数据范围已经扩大，所有页面已经换成新的数据。</span>}
      {out.status === "covered" && !out.text && <span className="small sub">这次没有要下载的股票。</span>}
      {out.text && (
        <span className="small sub" role="note" aria-label="这次扩大的说明">
          {out.text}
        </span>
      )}
    </div>
  );
}

const KEPT = "没有完成，已经补上的部分保留";

/** Choosing what to add: each choice with the backend's count of new stocks and time, or 已在数据里. own: the data began
 * with the user's own files, which say nothing of who was in an index: no index to choose. */
function Extend({ own, home, since, busy, error, onStart, onCancel }: { own: boolean; home: string | null; since: string | null; busy: boolean; error: unknown; onStart: (s: DataScope, poolName: string | null) => Promise<void>; onCancel: () => void }) {
  const { name } = useScopes();
  const [pick, setPick] = useState<Pick>({ ...DEFAULT_PICK, choice: "all", poolName: "扩大范围名单" });
  const all = useExtendEstimate({ all: true, indexes: [], stocks: [] });
  const hs300 = useExtendEstimate(own ? null : { all: false, indexes: ["000300.SH"], stocks: [] });
  const zz500 = useExtendEstimate(own ? null : { all: false, indexes: ["000905.SH"], stocks: [] });
  const byIndex: Record<string, ExtendEstimate | undefined> = { "000300.SH": hs300.data, "000905.SH": zz500.data };
  const scope = scopeOf(pick);
  const total = useExtendEstimate(scope);
  const free = useFolderCheck(home).check?.free_bytes ?? null;
  // In the data already: not offered. No stock to fetch now though not covered (one not listed yet, say): offered, as
  // the data then takes note of it, which on a big one may take minutes (a new version is written); no room shown.
  const covered = (e: ExtendEstimate | undefined) => !!e?.covered;
  const cost = (e: ExtendEstimate | undefined) => (!e ? " " : e.covered ? "已在数据里" : e.stocks === 0 ? "现在没有要下载的" : `要补约 ${show(e.stocks)} 只 · 预计${about(e.seconds)}`);
  const toggle = (ix: (typeof SCOPE_INDEXES)[number]) => {
    const on = pick.choice === "indexes" ? pick.indexes : [];
    setPick({ ...pick, choice: "indexes", indexes: on.includes(ix) ? on.filter((i) => i !== ix) : [...on, ix] });
  };
  // Only the app estimates the space (bytes): what is there more once it is done. On the way the version before and the
  // one being written are both there, up to 1.7 times as much as measured, so twice is asked for. Nothing to fetch: 0.
  const need = total.data?.bytes ?? null;
  const room = need === null ? "" : `，要占约 ${size(need)} 的硬盘${free === null ? "" : `（还有 ${size(free)} 可用）`}`;
  const spare = (need ?? 0) * 2;
  const problem = all.error ?? hs300.error ?? zz500.error ?? total.error;
  return (
    <div className="inner col" aria-label="扩大数据范围">
      <span className="b">要补进来哪些股票</span>
      <div className="list-grid setup-sources scope-cards" role="group" aria-label="要补进来的股票">
        <button type="button" className="inner tpl-card" aria-pressed={pick.choice === "all"} disabled={covered(all.data)} onClick={() => setPick({ ...pick, choice: "all" })}>
          <span className="b">{name(null)}</span>
          <span className="small sub">沪深两市的全部股票</span>
          <span className="small scope-cost">{cost(all.data)}</span>
        </button>
        {SCOPE_INDEXES.map((ix) => (
          <button key={ix} type="button" className="inner tpl-card" aria-pressed={pick.choice === "indexes" && pick.indexes.includes(ix)} disabled={own || covered(byIndex[ix])} onClick={() => toggle(ix)}>
            <span className="b">{name(ix)}</span>
            <span className="small sub">数据期间当过成分股的全部股票</span>
            <span className="small scope-cost">{own ? "导入的数据里没有以前的成分，不能选" : cost(byIndex[ix])}</span>
          </button>
        ))}
        <button type="button" className="inner tpl-card" aria-pressed={pick.choice === "stocks"} onClick={() => setPick({ ...pick, choice: "stocks" })}>
          <span className="b">{name("stocks")}</span>
          <span className="small sub">粘贴或导入一份名单</span>
          <span className="small scope-cost">{pick.list.length ? cost(total.data) : "还没有名单"}</span>
        </button>
      </div>
      {pick.choice === "stocks" && <OwnList pick={pick} setPick={setPick} />}
      {problem && <Problem error={problem} />}
      {total.data && scope && (
        <span className="small sub" role="status" aria-label="扩大范围的预计耗时">
          {total.data.covered
            ? "选的股票都已经在数据里，不用再下载。"
            : total.data.stocks === 0
              ? `现在没有要下载的，点一下只把范围记下来${total.data.seconds >= 60 ? `，预计${about(total.data.seconds)}；` : "，"}以后上市了，更新时会收进来。`
              : `要补约 ${show(total.data.stocks)} 只股票的数据，补到 ${total.data.since ?? since}，预计${about(total.data.seconds)}${room}。从最近的年份往前补，每补完一段就能用上。`}
        </span>
      )}
      {free !== null && free < spare && (
        <span className="small warn-text" role="note" aria-label="磁盘空间">
          所在磁盘只剩 {size(free)}，空间可能不够：扩大的时候新旧两份数据会同时在，最好留出约 {size(spare)}。可以先腾出一些空间，或者少选一些股票。
        </span>
      )}
      {total.data && total.data.requests > 0 && <BeforeDownload days={total.data.calendar_days} />}
      {error !== null && error !== undefined && <Problem error={error} />}
      <div className="row">
        <button type="button" className="btn soft" onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className="btn acc"
          disabled={!scope || !total.data || covered(total.data) || busy || (pick.choice === "stocks" && !pick.poolName.trim())}
          onClick={() => scope && void onStart(scope, pick.choice === "stocks" ? pick.poolName.trim() : null).catch(() => undefined)}
        >
          开始扩大
        </button>
      </div>
    </div>
  );
}

/** The earlier history (back to 2000) filling in behind: its progress and pause, or a button to start or carry on; where
 * an index's member list ends, the backend's reason instead. done: the backend knows that nothing is earlier; own: the
 * data began with the user's own files, which nothing earlier can be joined to. */
function History({ first, floor, floors, done, own }: { first: string | null; floor: BackfillFloor | null; floors: BackfillFloor[]; done: boolean; own: boolean }) {
  const L = useLabels();
  const { here, mine } = useJobs();
  const [started, setStarted] = useState<JobInfo | null>(null);
  const job = useOwnJob(started, goingOrStopped(mine, "data_backfill"), here);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const active = !!job && !finished(job);
  const start = () =>
    void begin.mutateAsync({ kind: "data_backfill", request: {} }).then(setStarted, () => undefined);
  if (own && !active)
    return (
      <span className="small sub" role="note" aria-label="补齐历史停在这里">
        数据从 {first} 开始。这份数据是导入的，不能补更早的历史；想要更早的，请把更早的日线也放进文件里，重新导入到一个空的文件夹。
      </span>
    );
  // Data downloaded by index goes back to its member lists only: said before the button is pressed.
  const stop = historyStop(floors);
  const back = stopYear(stop);
  const missing = !!first && (stop ? first > stop.stop.date : first.slice(0, 4) > "2000") && !floor && !done;
  if (!active && !missing && !floor && !done && job?.state !== "succeeded") return null;
  return (
    <div className="col tight">
      {job && active ? (
        <JobBar job={job} label={fillLabel(job, back)}>
          <StopJob key={job.id} job={job} label="暂停" className="btn sm soft" />
        </JobBar>
      ) : floor ? (
        <span className="small sub" role="note" aria-label="补齐历史停在这里">
          数据从 {first} 开始。{L.stage("backfill_floor", { ...floor })}
        </span>
      ) : (
        <div className="row">
          <span className="small sub">
            {/* A backfill that ended before the year it could go back to is not known to have got all there is, unless the
                backend says so. */}
            {done
              ? `数据从 ${first} 开始，更早的历史已经补齐。`
              : job?.state === "succeeded"
              ? missing
                ? `这次补完了，数据从 ${first} 开始。`
                : "更早的历史已经补齐。"
              : `数据从 ${first} 开始。${job?.state === "cancelled" ? "补齐已暂停，已经补上的部分保留。" : ""}`}
          </span>
          {missing && !stoppedBy(job) && (
            <button type="button" className="btn sm soft" disabled={begin.isPending} onClick={start}>
              {job?.state === "cancelled" || job?.state === "failed" ? "继续补齐" : `补齐更早的历史（到 ${back} 年）`}
            </button>
          )}
          {missing && stop && (
            <span className="small muted" role="note" aria-label="补齐能补到哪天">
              {stopNote(stop)}
            </span>
          )}
        </div>
      )}
      {job?.state === "failed" && missing && <StoppedCard job={job} head={stoppedAt(job, KEPT)} again={stoppedBy(job) ? { start, busy: begin.isPending } : undefined} />}
      {begin.isError && <Problem error={begin.error} />}
    </div>
  );
}
