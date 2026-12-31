// The data status strip under the top bar, on every page: the local latest trading day, the data version's display
// name, how many data problems wait for a decision (none ever in the desktop app: not asked, not said) and "更新到今天"
// (a background job with progress and cancel). In the desktop app it can start by itself (api/autoUpdate.ts).
// The button shows only when the backend says an update is due (data status update_due). In the desktop app the update
// goes before history that is filling in, which stops for it and goes on by itself. While an older data
// version is in use, a notice above the strip says so and goes back to the newest in one click (in the desktop app:
// after going back to a version kept, RolledBack.tsx). Jobs are the data folder
// in use's; one going on in another folder has a line of its own.
import { CARRIES_ON, givesWay, jobView } from "../api/jobstate";
import { useQueryClient } from "@tanstack/react-query";
import { askAgain } from "../api/again";
import { useState, type ReactNode } from "react";
import { useAppBackend } from "../api/app";
import { unread, useCall, useCallMutation } from "../api/client";
import { current, finished, newest, useClosed, useJob, useJobs, useJustEnded, useMoved, useOver, useOwnJob, useReadAgain, useReadEachPiece, useStoppedFor } from "../api/jobs";
import { about, fillYears } from "./JobBar";
import { useNewDays } from "../api/newDays";
import { useAutoSwitch, useAutoUpdate } from "../api/autoUpdate";
import { useUnopened } from "../api/unopened";
import type { JobInfo, UpdateResult } from "../api/types.gen";
import { localTime } from "../format";
import { useRunningSeconds } from "../hooks";
import { Help } from "./Help";
import { LabelsFailed, Problem, ReadFailed, ReadFailedLine } from "./Problem";
import { shortPath } from "./paths";
import { OldFiles } from "./OldFiles";
import { Damaged, OtherVersions, RolledBack } from "./RolledBack";
import { isToldEverywhere } from "../source/auto";
import { stoppedBy } from "../source/trouble";
import { MissingStocks, StoppedCard, stoppedAt, TryNow, useWaiting, Waits } from "./SourceTrouble";
import { StopJob } from "./StopJob";
import { useLabels, type LabelBook } from "../labels";
import { href } from "../router";
import { tx, weekday } from "../text";

/** Data filling in behind, and what each is called here. */
const FILLS: Record<string, string> = { data_build: "首次建库", data_backfill: "后台补齐历史", data_extend: "扩大数据范围", data_fill: "补齐缺的行情", data_refetch: "重新下载一只股票" };
/** What gives way to an update, in the sentences that say so. */
const brief = (job: JobInfo) => (job.kind === "data_extend" ? "扩大范围" : job.kind === "data_fill" ? "补缺的行情" : "后台补齐");
/** Where on the data page it is carried on. */
const placeOf = (job: JobInfo) => (job.kind === "data_fill" || job.kind === "data_refetch" ? href.dataRepair() : href.dataScope());

/** Why an update cannot start now, "" when it can: BaoStock takes one connection at a time, and not everything that
 * downloads stops for an update. own: what fills in behind here. */
function heldBy(own: JobInfo | null, elsewhere: JobInfo[]): string {
  const there = (kind: string) => elsewhere.some((j) => j.kind === kind && !finished(j));
  if (own && !givesWay(own)) return own.home == null ? "后台正在下载数据，BaoStock 一次只允许一个连接；暂停后再更新" : own.kind === "data_refetch" ? "正在重新下载一只股票，做完再更新" : "正在首次建库，建好后再更新";
  if (there("data_build")) return "另一个数据文件夹正在首次建库，等它做完或暂停后再更新";
  if (there("data_update")) return "另一个数据文件夹正在更新，等它做完再更新";
  return "";
}

/** onData: on the data page, which has the automatic update's switch and says why it rests. */
export function StatusBar({ right, onData }: { right?: ReactNode; onData?: boolean }) {
  const L = useLabels();
  const client = useQueryClient();
  const status = useCall("data_status", {});
  const pending = useCall("data_resolve_list", useAppBackend() === false ? { status: "proposed", limit: 1 } : null);
  const { list: jobs, here, mine, elsewhere } = useJobs();
  useReadAgain(jobs.data?.jobs, here);
  useMoved();
  const labels = useCall("labels", {});
  const setup = useCall("setup_status", {});
  const running = current(mine.filter((j) => j.kind === "data_update"));
  const [started, setStarted] = useState<JobInfo | null>(null);
  // Set by the click itself: begin.isPending is drawn a frame later, more on a busy machine, and a second click would
  // start a second update.
  const [asking, setAsking] = useState(false);
  // Data filling in behind, one at a time on BaoStock: the earlier history (after a first build, or started on the data
  // page), more stocks (扩大数据范围), or what a first build still adds once its data can be used; the running one before
  // one waiting its turn.
  const filling = current(mine.filter((j) => j.kind in FILLS));
  // As it is listed until its first news: the button below must not be there meanwhile, on each page opened.
  const followed = useOwnJob(null, filling?.id ?? null, here) ?? filling;
  useReadEachPiece(followed);
  const fill = finished(followed) ? null : followed;
  // An update that ended is said where it was started, until there are new days to update; with something that stopped
  // for it, or days still to be had (it was cut short after a part was saved, say), on every page. One that failed since
  // WeQuant was opened is said on every page until the next one, or until the user closes it: it takes a while, and the
  // user is elsewhere by then. One the user cancelled needs no word.
  const left = useStoppedFor(jobs.data?.jobs, here);
  const unopened = useUnopened();
  const s = unopened ? undefined : status.data;
  const gone = s?.rolled_back_from ?? null;
  const justEnded = useJustEnded();
  const isOver = useOver(mine, s?.update_due, gone?.id ?? null);
  const last = newest(mine, "data_update");
  const news = last && justEnded(last) && (last.state === "failed" || (last.state === "succeeded" && s?.update_due && !isOver(last))) ? last : null;
  const job = useOwnJob(s?.update_due && started && isOver(started) ? null : started, running?.id ?? left?.update.id ?? news?.id ?? null, here) ?? running;
  const [isClosed, close] = useClosed();
  const shut = !!job && isClosed(job);
  useReadEachPiece(job);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "data_update" ? { id: job.id } : null);
  const out = result.data && "status" in result.data ? (result.data as UpdateResult) : null;
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const active = jobView(job).active;
  const waits = useWaiting(active ? job : null);
  const fillWaits = useWaiting(fill);
  useNewDays(active || fill !== null);
  // The status read before the update ended still says there are days to update.
  const before = job?.kind === "data_update" && job.state === "succeeded" && !!job.ended_at && status.dataUpdatedAt < Date.parse(job.ended_at);
  const canUpdate = !!s && !active && !before && s.update_due === true;
  const held = heldBy(fill, elsewhere);
  // What an update stops, or is stopping: here or in another folder.
  const inTheWay = (fill ? [fill, ...elsewhere] : elsewhere).find((j) => givesWay(j) && j.state === "running");
  const back = useCallMutation("data_use_version", []);
  const auto = s?.auto_update;
  useAutoUpdate(auto, status.dataUpdatedAt, !active && !asking, setStarted);
  const turnOn = useAutoSwitch();
  const update = () => {
    setAsking(true);
    begin
      .mutateAsync({ kind: "data_update", request: {} })
      .then(setStarted, () => undefined)
      .finally(() => setAsking(false));
  };
  // An update that BaoStock stopped, before anything was saved or after a part of it: a card of its own, which has the
  // button to go on. History or a widening that it stopped is said on the data page; here only that it was.
  const trouble = active || shut || job?.kind !== "data_update" ? null : (stoppedBy(job) ?? out?.stopped ?? null);
  const halted = mine.filter((j) => j.kind in FILLS && j.state === "failed" && stoppedBy(j) && justEnded(j) && newest(mine, j.kind)?.id === j.id && !left?.stopped.includes(j));
  return (
    <>
    {s?.using_old_version && (
      <section className="old-version" aria-label="正在使用旧版本">
        <strong>正在使用旧的数据版本 {s.version_list.find((v) => v.id === s.version_in_use)?.name ?? s.data_version_name}</strong>
        <span className="small sub">选股、回测和个股都按这个版本计算。最新版本是 {s.version_list.find((v) => v.id === s.current_version)?.name ?? ""}。</span>
        <button
          type="button"
          className="btn push"
          disabled={back.isPending}
          onClick={() =>
            back.mutateAsync({ version: null }).then(
              () => void askAgain(client),
              () => undefined,
            )
          }
        >
          回到最新版本
        </button>
        {/* A switch back that failed is said here, under the notice that stays. */}
        {back.isError && <Problem error={back.error} />}
      </section>
    )}
    {s && gone && <RolledBack status={s} from={gone} jobs={mine} />}
    {s && <Damaged status={s} />}
    <OldFiles />
    <section className="statusbar" aria-label={tx.status.label}>
      {unopened ? (
        <>
          <Problem error={unopened} />
          <OtherVersions />
        </>
      ) : s ? (
        <span className="status-day">
          <span className={active ? "dot warn" : "dot ok"} />
          {tx.status.latest} <b>{s.last_trade_date ?? tx.common.none}</b>
          {s.last_trade_date && `（${weekday(s.last_trade_date)}）`}
          <span className="tag">{tx.status.version(s.data_version_name)}</span>
        </span>
      ) : status.isError ? (
        // Every page shows this bar: a data status that could not be read says why, not 正在读取… for good.
        <>
          <Problem error={status.error} />
          <OtherVersions />
        </>
      ) : (
        <span className="status-day muted">{tx.app.loading}</span>
      )}
      {pending.data && (
        <a className={pending.data.total > 0 ? "link small" : "small sub"} href={href.data()}>
          {tx.status.pending(pending.data.total)}
        </a>
      )}
      {/* One failure at a time, the first of: the data status (above), how many problems wait, which jobs run, the
          labels, the setup's progress (the page is then the right one: without data, App opens the setup). */}
      {unopened || status.isError ? null : pending.isError || jobs.isError ? (
        <ReadFailed of={[pending, jobs]} />
      ) : unread(labels) ? (
        <LabelsFailed />
      ) : unread(setup) ? (
        <ReadFailedLine of={[{ isError: true, error: setup.error }]} what={tx.status.setup} so={tx.status.setupSo} />
      ) : null}
      <div className="status-right">
        {active && job && (
          <>
            <span className="small sub" role="status" aria-label="正在更新">
              {waits ? (
                <>
                  {job.auto ? "自动更新" : "更新"}在等 · <Waits job={job} short />
                </>
              ) : job.state === "queued" && inTheWay ? (
                <Stopping job={inTheWay} />
              ) : (
                `${job.auto ? "正在自动更新行情" : "正在更新"} · ${L.stage(job.stage, job.params) || job.text}`
              )}
              {!waits && job.eta_seconds != null && job.eta_seconds > 0 ? `，预计还要${about(job.eta_seconds)}` : ""}
            </span>
            <span className="progress status-progress">
              <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
            </span>
            <span className="num small b">{Math.round(job.fraction * 100)}%</span>
            <TryNow key={`try ${job.id}`} job={job} className="btn sm" />
            <StopJob key={job.id} job={job} label="取消" className="btn sm ghost" />
          </>
        )}
        {fill && (
          <span className="row nowrap" role="status" aria-label={FILLS[fill.kind]}>
            <span className="small sub">
              {FILLS[fill.kind]}
              {fill.kind === "data_extend" && fill.params.name ? ` ${fill.params.name}` : ""}
              {fillYears(fill) ? ` ${fillYears(fill)}` : ""} ·{" "}
              {fillWaits ? <Waits job={fill} short /> : L.stage(fill.stage, fill.stage === "queued" ? { position: fill.position ?? "" } : fill.params) || fill.text}
            </span>
            <span className="progress status-progress">
              <span style={{ width: `${Math.round(fill.fraction * 100)}%` }} />
            </span>
            <span className="num small b">{Math.round(fill.fraction * 100)}%</span>
            <TryNow key={`try ${fill.id}`} job={fill} className="btn sm" />
            <StopJob key={fill.id} job={fill} label={CARRIES_ON.includes(fill.kind) ? "暂停" : "取消"} className="btn sm ghost" />
          </span>
        )}
        {!active && out && (out.status === "rejected" ? !shut && <Rejected out={out} onClose={() => close(job!)} /> : !trouble && <span className={out.ok ? "small ok" : "small warn-text"}>{out.text}</span>)}
        {!active && !trouble && out && <MissingStocks of={out.missing} />}
        {!active && result.isError && <Problem error={result.error} />}
        {!active && job && job.kind === "data_update" && job.state === "failed" && !shut && !trouble && <UpdateFailed job={job} L={L} onClose={() => close(job)} />}
        {!active &&
          job?.id === left?.update.id &&
          left?.stopped
            .filter((j) => mine.includes(j))
            .map((j) => (
              <a key={j.id} className="link small" href={placeOf(j)}>
                {brief(j)}也停下了，去数据页继续 ›
              </a>
            ))}
        {halted.map((j) => (
          <a key={j.id} className="link small" href={placeOf(j)}>
            {FILLS[j.kind]}停下了，去数据页看原因 ›
          </a>
        ))}
        {canUpdate && !trouble && (
          <button
            type="button"
            className="btn acc"
            disabled={asking || held !== ""}
            title={held || (inTheWay && `${brief(inTheWay)}会先停下，更新完自动接着${inTheWay.kind === "data_extend" ? "做" : "补"}`)}
            onClick={update}
          >
            更新到今天
          </button>
        )}
        {!onData && canUpdate && !trouble && auto?.on === false && (
          <button type="button" className="btn sm soft" disabled={turnOn.isPending} title="打开 WeQuant 时，有新的交易日就自动更新行情；现在就开始。在数据页可以关掉" onClick={() => turnOn.mutate({ auto_update: true })}>
            以后自动更新
          </button>
        )}
        {turnOn.isError && <Problem error={turnOn.error} />}
        {/* Not beside an update that is just said to have failed. */}
        {!onData && !active && !(job?.state === "failed" && !shut) && auto?.rests && isToldEverywhere(auto.rests) && (
          <a className="link small" href={href.data()}>
            自动更新停着，看原因 ›
          </a>
        )}
        {/* An update that could not start (another job holds the data, say) is said beside its button. */}
        {canUpdate && begin.isError && <Problem error={begin.error} />}
        {right}
      </div>
      {trouble && job && (
        <StoppedCard
          key={job.id}
          job={job}
          head={stoppedAt(job, job.state === "failed" ? `${job.auto ? "自动更新" : "更新"}没有做完` : (out?.text ?? ""))}
          by={trouble}
          again={{ start: update, busy: asking, held }}
          onClose={() => close(job)}
        />
      )}
      <Elsewhere jobs={elsewhere} halted={active ? undefined : left?.stopped.find((j) => elsewhere.includes(j))} />
    </section>
    </>
  );
}

/** An update that waits for this job to stop, which saves what it has first: with every stock of the market that takes up
 * to half a minute, so after a while it says so. */
function Stopping({ job }: { job: JobInfo }) {
  const seconds = useRunningSeconds(true);
  return (
    <>
      正在停下{brief(job)}，马上开始更新{seconds >= 5 && "（正在保存已补上的部分）"}
    </>
  );
}

/** Jobs of any kind going on in another data folder, one line: the one running (or next to run), its folder, how far it
 * is and a button that stops it; how many more wait. Paused from here, it is carried on from its own folder; so is the
 * one that stopped for an update here and did not go on (halted). */
function Elsewhere({ jobs, halted }: { jobs: JobInfo[]; halted: JobInfo | undefined }) {
  const L = useLabels();
  const at = current(jobs);
  const waiting = jobs.filter((j) => !finished(j)).length - 1;
  const live = useJob(at?.id ?? null);
  const job = live ?? at;
  const waits = useWaiting(job);
  const [stopped, setStopped] = useState<number | null>(null);
  const paused = jobs.find((j) => j.id === stopped && j.state === "cancelled");
  const name = (j: JobInfo) => L.name("job_kinds", j.kind);
  const folder = (j: JobInfo) => (
    <span className="path" translate="no" title={j.home ?? undefined}>
      {shortPath(j.home ?? "")}
    </span>
  );
  return (
    <>
      {job && !finished(job) && (
        <span className="row small sub status-elsewhere" role="status" aria-label="另一个数据文件夹的任务">
          <span>
            {waits ? `另一个数据文件夹的${name(job)}在等 BaoStock · ${Math.round(job.fraction * 100)}%` : job.stage === "queued"
              ? `另一个数据文件夹的${name(job)}在排队`
              : job.state === "queued"
                ? `另一个数据文件夹的${name(job)} · ${L.stage(job.stage, job.params) || job.text}`
                : `另一个数据文件夹正在${name(job)} · ${Math.round(job.fraction * 100)}%`}
          </span>
          {folder(job)}
          <StopJob key={job.id} job={job} label={CARRIES_ON.includes(job.kind) ? "暂停" : "取消"} className="btn sm ghost" onStop={() => setStopped(job.id)} />
          {waiting > 0 && <span>还有 {waiting} 个在等</span>}
        </span>
      )}
      {paused && (
        <span className="row small sub status-elsewhere" role="status" aria-label="另一个数据文件夹停下的任务">
          <span>
            {paused.kind === "data_build" ? "已暂停。要继续，请在数据页的“更改位置”里选 " : CARRIES_ON.includes(paused.kind) ? "已暂停。要继续，请先在数据页改用 " : `已取消${name(paused)}：`}
            {folder(paused)}
          </span>
        </span>
      )}
      {halted && (
        <span className="row small sub status-elsewhere" role="status" aria-label="另一个数据文件夹停下的任务">
          <span>
            {name(halted)}也停下了。要继续，请先在数据页改用 {folder(halted)}
          </span>
        </span>
      )}
    </>
  );
}

/** An update that took nothing, as the rows BaoStock sent did not pass the checks: said as a failure, with what is wrong. */
function Rejected({ out, onClose }: { out: UpdateResult; onClose: () => void }) {
  return (
    <div className="problem" role="alert">
      <strong>{out.text}</strong>
      <ul className="serrors">
        {out.problems.map((problem) => (
          <li key={problem}>{problem}</li>
        ))}
      </ul>
      <div className="row">
        <button type="button" className="btn sm soft push" onClick={onClose}>
          知道了
        </button>
      </div>
    </div>
  );
}

/** A failed update, with its time (so an old failure on a page left open does not read as a new one), the error's
 * short name, and the backend's whole explanation (each hint, e.g. how to install a missing component) on 查看原因. */
function UpdateFailed({ job, L, onClose }: { job: JobInfo; L: LabelBook; onClose: () => void }) {
  const details = job.error?.detail ?? [];
  const reason = typeof job.params.reason === "string" && job.params.reason ? job.params.reason : L.stage(job.stage, job.params) || job.text;
  // The short name of the first error code; without one, the reason itself.
  const short = (details[0] && L.of("error_codes", details[0].code)) || reason;
  const words = details.map((d) => L.detail(d)).filter(Boolean);
  const all = words.length > 0 ? words : [reason];
  return (
    <span className="row nowrap" role="status" aria-label="上次更新">
      <span className="small warn-text">
        {localTime(job.ended_at ?? job.created_at).slice(5)} {job.auto ? "自动更新" : "更新"}失败：{short}
      </span>
      {(all.length > 1 || all[0] !== short) && (
        <Help
          trigger="查看原因"
          label="更新失败的原因"
          text={
            <>
              {all.map((w, i) => (
                <span key={i} className="block">
                  {w}
                </span>
              ))}
            </>
          }
        />
      )}
      <button type="button" className="btn sm soft" onClick={onClose}>
        知道了
      </button>
    </span>
  );
}
