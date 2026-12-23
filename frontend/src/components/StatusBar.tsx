// The data status strip under the top bar, on every page: the local latest trading day, the data version's display
// name, how many data problems wait for a decision and "更新到今天" (a background job with progress and cancel).
// The button shows only when the backend says an update is due (data status update_due). While an older data
// version is in use, a notice above the strip says so and goes back to the newest in one click. Jobs are the data folder
// in use's; one going on in another folder has a line of its own.
import { CARRIES_ON, DOWNLOADS, jobView } from "../api/jobstate";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, type ReactNode } from "react";
import { unread, useCall, useCallMutation } from "../api/client";
import { finished, useJob, useJobs, useOwnJob } from "../api/jobs";
import { about, fillYears } from "./JobBar";
import type { JobInfo, UpdateResult } from "../api/types.gen";
import { localTime } from "../format";
import { Help } from "./Help";
import { LabelsFailed, Problem, ReadFailed, ReadFailedLine } from "./Problem";
import { StopJob } from "./StopJob";
import { useLabels, type LabelBook } from "../labels";
import { href } from "../router";
import { tx, weekday } from "../text";

const FILLS = ["data_backfill", "data_extend"];

export function StatusBar({ right }: { right?: ReactNode }) {
  const L = useLabels();
  const client = useQueryClient();
  const status = useCall("data_status", {});
  const pending = useCall("data_resolve_list", { status: "proposed", limit: 1 });
  const { list: jobs, here, mine, elsewhere } = useJobs();
  const labels = useCall("labels", {});
  const setup = useCall("setup_status", {});
  const running = mine.find((j) => j.kind === "data_update" && !finished(j)) ?? null;
  const [jobId, setJobId] = useState<number | null>(null);
  // Data filling in behind, one at a time on BaoStock: the earlier history (after a first build, or started on the data
  // page) or more stocks (扩大数据范围); the running one before one waiting its turn.
  const fills = mine.filter((j) => FILLS.includes(j.kind) && !finished(j));
  const filling = fills.find((j) => j.state === "running") ?? fills[0] ?? null;
  const fill = useOwnJob(null, filling?.id ?? null, here);
  const job = useOwnJob(jobId, running?.id ?? null, here);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "data_update" ? { id: job.id } : null);
  const out = result.data && "status" in result.data ? (result.data as UpdateResult) : null;
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const [, rerender] = useState(0);
  const read = out !== null || result.isError; // done, also when what it did does not read
  useEffect(() => {
    if (!read) return;
    void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "jobs_result" });
    rerender((n) => n + 1);
  }, [read, client]);
  const s = status.data;
  const active = jobView(job).active;
  const canUpdate = !!s && !active && s.update_due === true;
  const downloading = (!!fill && !finished(fill)) || elsewhere.some((j) => DOWNLOADS.includes(j.kind) && !finished(j));
  const back = useCallMutation("data_use_version", []);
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
              () => void client.invalidateQueries(),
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
    <section className="statusbar" aria-label={tx.status.label}>
      {s ? (
        <span className="status-day">
          <span className={active ? "dot warn" : "dot ok"} />
          {tx.status.latest} <b>{s.last_trade_date ?? tx.common.none}</b>
          {s.last_trade_date && `（${weekday(s.last_trade_date)}）`}
          <span className="tag">{tx.status.version(s.data_version_name)}</span>
        </span>
      ) : status.isError ? (
        // Every page shows this bar: a data status that could not be read says why, not 正在读取… for good.
        <Problem error={status.error} />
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
      {status.isError ? null : pending.isError || jobs.isError ? (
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
              正在更新 · {L.stage(job.stage, job.params) || job.text}
              {job.eta_seconds != null && job.eta_seconds > 0 ? `，预计还要${about(job.eta_seconds)}` : ""}
            </span>
            <span className="progress status-progress">
              <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
            </span>
            <span className="num small b">{Math.round(job.fraction * 100)}%</span>
            <StopJob key={job.id} job={job} label="取消" className="btn sm ghost" />
          </>
        )}
        {fill && !finished(fill) && (
          <span className="row nowrap" role="status" aria-label={fill.kind === "data_extend" ? "扩大数据范围" : "后台补齐历史"}>
            <span className="small sub">
              {fill.kind === "data_extend" ? `扩大数据范围${fill.params.name ? ` ${fill.params.name}` : ""}` : "后台补齐历史"}
              {fillYears(fill) ? ` ${fillYears(fill)}` : ""} · {fill.state === "queued" ? L.stage("queued", { position: fill.position ?? "" }) : L.stage(fill.stage, fill.params) || fill.text}
            </span>
            <span className="progress status-progress">
              <span style={{ width: `${Math.round(fill.fraction * 100)}%` }} />
            </span>
            <span className="num small b">{Math.round(fill.fraction * 100)}%</span>
            <StopJob key={fill.id} job={fill} label="暂停" className="btn sm ghost" />
          </span>
        )}
        {!active && out && (out.status === "rejected" ? <Rejected out={out} /> : <span className={out.ok ? "small ok" : "small warn-text"}>{out.text}</span>)}
        {!active && result.isError && <Problem error={result.error} />}
        {!active && job && job.kind === "data_update" && job.state === "failed" && <UpdateFailed job={job} L={L} />}
        {canUpdate && (
          <button
            type="button"
            className="btn acc"
            disabled={begin.isPending || downloading}
            title={downloading ? "后台正在下载数据，BaoStock 一次只允许一个连接；暂停后再更新" : undefined}
            onClick={() =>
              begin.mutateAsync({ kind: "data_update", request: {} }).then(
                (j) => setJobId(j.id),
                () => undefined,
              )
            }
          >
            更新到今天
          </button>
        )}
        {/* An update that could not start (another job holds the data, say) is said beside its button. */}
        {canUpdate && begin.isError && <Problem error={begin.error} />}
        {right}
      </div>
      <Elsewhere jobs={elsewhere} />
    </section>
    </>
  );
}

/** Jobs of any kind going on in another data folder, one line: the one running (or next to run), its folder, how far it
 * is and a button that stops it; how many more wait. Paused from here, it is carried on from its own folder. */
function Elsewhere({ jobs }: { jobs: JobInfo[] }) {
  const L = useLabels();
  const left = jobs.filter((j) => !finished(j)).sort((a, b) => (a.position ?? 0) - (b.position ?? 0));
  const at = left[0] ?? null;
  const live = useJob(at?.id ?? null);
  const job = live ?? at;
  const [stopped, setStopped] = useState<number | null>(null);
  const paused = jobs.find((j) => j.id === stopped && j.state === "cancelled");
  const name = (j: JobInfo) => L.name("job_kinds", j.kind);
  const folder = (j: JobInfo) => (
    <span className="path" translate="no">
      {j.home}
    </span>
  );
  return (
    <>
      {job && !finished(job) && (
        <span className="row small sub status-elsewhere" role="status" aria-label="另一个数据文件夹的任务">
          <span>
            {job.state === "queued" ? `另一个数据文件夹的${name(job)}在排队` : `另一个数据文件夹正在${name(job)} · ${Math.round(job.fraction * 100)}%`}
          </span>
          {folder(job)}
          <StopJob key={job.id} job={job} label={CARRIES_ON.includes(job.kind) ? "暂停" : "取消"} className="btn sm ghost" onStop={() => setStopped(job.id)} />
          {left.length > 1 && <span>还有 {left.length - 1} 个在等</span>}
        </span>
      )}
      {paused && (
        <span className="row small sub status-elsewhere" role="status" aria-label="另一个数据文件夹停下的任务">
          <span>
            {CARRIES_ON.includes(paused.kind) ? "已暂停。要继续，请先在数据页改用 " : `已取消${name(paused)}：`}
            {folder(paused)}
          </span>
        </span>
      )}
    </>
  );
}

/** An update that took nothing, as the rows BaoStock sent did not pass the checks: said as a failure, with what is wrong. */
function Rejected({ out }: { out: UpdateResult }) {
  return (
    <div className="problem" role="alert">
      <strong>{out.text}</strong>
      <ul className="serrors">
        {out.problems.map((problem) => (
          <li key={problem}>{problem}</li>
        ))}
      </ul>
    </div>
  );
}

/** A failed update, with its time (so an old failure on a page left open does not read as a new one), the error's
 * short name, and the backend's whole explanation (each hint, e.g. how to install a missing component) on 查看原因. */
function UpdateFailed({ job, L }: { job: JobInfo; L: LabelBook }) {
  const details = job.error?.detail ?? [];
  const reason = typeof job.params.reason === "string" && job.params.reason ? job.params.reason : L.stage(job.stage, job.params) || job.text;
  // The short name of the first error code; without one, the reason itself.
  const short = (details[0] && L.of("error_codes", details[0].code)) || reason;
  const words = details.map((d) => L.detail(d)).filter(Boolean);
  const all = words.length > 0 ? words : [reason];
  return (
    <span className="row nowrap" role="status" aria-label="上次更新">
      <span className="small warn-text">
        {localTime(job.ended_at ?? job.created_at).slice(5)} 更新失败：{short}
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
    </span>
  );
}
