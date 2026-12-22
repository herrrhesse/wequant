// The data status strip under the top bar, on every page: the local latest trading day, the data version's display
// name, how many data problems wait for a decision and "更新到今天" (a background job with progress and cancel).
// The button shows only when the backend says an update is due (data status update_due). While an older data
// version is in use, a notice above the strip says so and goes back to the newest in one click.
import { jobView } from "../api/jobstate";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, type ReactNode } from "react";
import { unread, useCall, useCallMutation } from "../api/client";
import { cancelJob, finished, useJob } from "../api/jobs";
import { about, fillYears } from "./JobBar";
import type { JobInfo, UpdateResult } from "../api/types.gen";
import { localTime } from "../format";
import { Help } from "./Help";
import { LabelsFailed, Problem, ReadFailed, ReadFailedLine } from "./Problem";
import { useLabels, type LabelBook } from "../labels";
import { href } from "../router";
import { tx, weekday } from "../text";

const FILLS = ["data_backfill", "data_extend"];

function outcome(L: LabelBook, r: UpdateResult): string {
  return L.updateStatus(r.status, { days: r.days.length, last_day: r.days[r.days.length - 1] ?? null, waiting: r.waiting, proposed: r.proposed, unresolved: r.unresolved });
}

export function StatusBar({ right }: { right?: ReactNode }) {
  const L = useLabels();
  const client = useQueryClient();
  const status = useCall("data_status", {});
  const pending = useCall("data_resolve_list", { status: "proposed", limit: 1 });
  const jobs = useCall("jobs_list", {}, { staleTime: 0 });
  const labels = useCall("labels", {});
  const setup = useCall("setup_status", {});
  const running = jobs.data?.jobs.find((j) => j.kind === "data_update" && !finished(j)) ?? null;
  const [jobId, setJobId] = useState<number | null>(null);
  // Data filling in behind, one at a time on BaoStock: the earlier history (after a first build, or started on the data
  // page) or more stocks (扩大数据范围); the running one before one waiting its turn.
  const fills = jobs.data?.jobs.filter((j) => FILLS.includes(j.kind) && !finished(j)) ?? [];
  const filling = fills.find((j) => j.state === "running") ?? fills[0] ?? null;
  const fill = useJob(filling?.id ?? null);
  const job = useJob(jobId ?? running?.id ?? null);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "data_update" ? { id: job.id } : null);
  const out = result.data && "status" in result.data ? (result.data as UpdateResult) : null;
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const [, rerender] = useState(0);
  useEffect(() => {
    if (!out) return;
    void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "jobs_result" });
    rerender((n) => n + 1);
  }, [out, client]);
  const s = status.data;
  const active = jobView(job).active;
  const canUpdate = !!s && !active && s.update_due === true;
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
            <button type="button" className="btn sm ghost" onClick={() => void cancelJob(job.id)}>
              取消
            </button>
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
            <button type="button" className="btn sm ghost" onClick={() => void cancelJob(fill.id)}>
              暂停
            </button>
          </span>
        )}
        {!active && out && <span className={out.ok ? "small ok" : "small warn-text"}>{outcome(L, out)}</span>}
        {!active && job && job.kind === "data_update" && job.state === "failed" && <UpdateFailed job={job} L={L} />}
        {canUpdate && (
          <button
            type="button"
            className="btn acc"
            disabled={begin.isPending || (!!fill && !finished(fill))}
            title={fill && !finished(fill) ? "后台正在下载数据，BaoStock 一次只允许一个连接；暂停后再更新" : undefined}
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
    </section>
    </>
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
