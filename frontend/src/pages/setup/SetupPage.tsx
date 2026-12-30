// 首次启动向导: a data folder without data leads here from every page. Where the data goes and where it comes from
// (a BaoStock build of the last 1, 3 or 5 years with the earlier history filled in behind it, the user's own files,
// or a WeQuant data folder already on the computer), then the steps of that source, then ready (start from a
// template). Every step can go back; the steps done stay clickable at the top. Going back from a build pauses it
// (the backend keeps what it fetched and carries on when started again); going back from an import stops it with
// nothing written. The backend remembers the step, so a closed browser comes back where it was.
import { useQueryClient } from "@tanstack/react-query";
import { askAgain } from "../../api/again";
import { useEffect, useRef, useState } from "react";
import { useAppBackend } from "../../api/app";
import { unread, useCall, useCallMutation } from "../../api/client";
import type { FolderCheck } from "../../api/folderCheck";
import { finished, useOwnJob } from "../../api/jobs";
import type { BuildResult, JobInfo, OwnImported, SetupSaveRequest, SetupStatus } from "../../api/types.gen";
import { LabelsFailed, Problem } from "../../components/Problem";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { tx } from "../../text";
import { DEFAULT_PICK, type Pick, pickOf, scopeOf } from "./Scope";
import { CheckStep, ChooseStep, ImportStep } from "./OwnData";
import { BuildStep, HistoryStep, ReadyStep, SourceStep } from "./steps";
import type { DataScope } from "../../api/types.gen";

export type Source = "baostock" | "import" | "existing";
export type Step = "source" | "build" | "history" | "import_folder" | "import_check" | "import" | "ready";
export type Years = 1 | 3 | 5;

const STEPS: Step[] = ["source", "build", "history", "import_folder", "import_check", "import", "ready"];
export const SOURCE_NAMES: Record<Source, string> = { baostock: "用 BaoStock 新建", import: "导入自己的数据", existing: "使用已有的数据" };

function flowOf(source: Source, backfill: boolean): Step[] {
  if (source === "baostock") return backfill ? ["source", "build", "history", "ready"] : ["source", "build", "ready"];
  if (source === "import") return ["source", "import_folder", "import_check", "import", "ready"];
  return ["source", "ready"];
}

function stepName(step: Step, years: Years): string {
  return {
    source: "位置和来源",
    build: `建最近 ${years} 年`,
    history: "补全更早的历史",
    import_folder: "选择文件",
    import_check: "检查",
    import: "导入",
    ready: "准备好了",
  }[step];
}

/** folder: the one a link here names for a new build (接着建 on the data page). It only fills in the first step. */
export function SetupPage({ folder }: { folder: string | null }) {
  const status = useCall("setup_status", {});
  // The Python version's import takes one folder with files of set names: not by this page.
  const imports = useAppBackend();
  return (
    <main className="page">
      <LabelsFailed />
      {((status.isPending && !unread(status)) || (status.data && imports === null)) && <p className="note">{tx.app.loading}</p>}
      {unread(status) && (
        <section className="card setup" aria-label="首次启动">
          <div className="col tight">
            <span className="small muted">首次启动</span>
            <h1 className="setup-title">首次设置没有打开</h1>
            <span className="small sub">它的进度没有读出来，所以不知道该从哪一步继续。数据文件夹里还没有数据时，要先完成首次设置，其他页面才能用。</span>
          </div>
          {status.error && <Problem error={status.error} />}
          <div className="row">
            <button type="button" className="btn" disabled={status.isFetching} onClick={() => void status.refetch()}>
              重试
            </button>
          </div>
        </section>
      )}
      {status.isError && status.data && <Problem error={status.error} />}
      {status.data && imports !== null && <Wizard status={status.data} named={folder} imports={imports} />}
    </main>
  );
}

export interface Ctx {
  status: SetupStatus;
  /** The user's own data can be imported. */
  imports: boolean;
  source: Source;
  years: Years;
  backfill: boolean;
  folder: string;
  /** The user's own files to import, or the one folder they are in. */
  importPaths: string[];
  /** Which stocks a BaoStock build downloads. */
  pick: Pick;
  /** The build's request: the years and the stocks chosen. */
  buildRequest: () => Record<string, unknown>;
  job: JobInfo | null;
  go: (next: Step, patch?: SetupSaveRequest) => void;
  start: (kind: "data_build" | "data_backfill" | "data_own_import", request: Record<string, unknown>, step: Step, patch?: SetupSaveRequest) => Promise<void>;
  /** Pause or stop the job of this step, if it runs. */
  stop: () => void;
  /** From the data built to the earlier history, or past it when that is turned off. */
  goOn: () => void;
  /** Another folder is in use now, and the one before it. */
  switched: (home: string, previous: string) => void;
  /** The folder chosen was looked at: the choices of a build cut short there are taken over. */
  found: (check: FolderCheck) => void;
  /** What the build just done came to, until the user goes on. */
  built: BuildResult | null;
}

function Wizard({ status, named, imports }: { status: SetupStatus; named: string | null; imports: boolean }) {
  const client = useQueryClient();
  const saved = status.setup;
  // Left in the middle of an import that is not offered here: it starts over, as if no source had been chosen.
  const left = saved.source === "import" && !imports;
  // Several files chosen are not kept: they are chosen again.
  const unchosen = saved.step === "import_check" && !saved.import_path;
  const savedStep = unchosen && !named && !left ? "import_folder" : !named && !left && STEPS.includes(saved.step as Step) ? (saved.step as Step) : "source";
  const [source, setSource] = useState<Source>(named ? "baostock" : ((left ? null : saved.source) ?? (status.has_data ? "existing" : "baostock")));
  const [years, setYears] = useState<Years>(saved.years ?? 3);
  const [backfill, setBackfill] = useState(saved.backfill ?? true);
  const [folder, setFolder] = useState(named ?? saved.home ?? status.home);
  const [importPaths, setImportPaths] = useState<string[]>(saved.import_path ? [saved.import_path] : []);
  const [step, setStep] = useState<Step>(savedStep);
  const [jobId, setJobId] = useState<number | null>(named ? null : (saved.job_id ?? null));
  const [pick, setPick] = useState<Pick>(DEFAULT_PICK);
  const flow = flowOf(source, backfill);
  const [reached, setReached] = useState(Math.max(0, flow.indexOf(savedStep)));
  const save = useCallMutation("setup_save");
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  // A job left in another data folder is none of this one's.
  const job = useOwnJob(jobId, null, status.home);
  const cancel = useCallMutation("jobs_cancel");
  const at = Math.max(0, flow.indexOf(step));
  // After a reload the stocks or files chosen come back from the job's own request (the backend remembers the job).
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || !job) return;
    restored.current = true;
    const back = job.kind === "data_build" ? pickOf(job.request.scope as DataScope | undefined, job.request.pool_name as string | null | undefined) : null;
    if (back) setPick(back);
    if (job.kind === "data_own_import") setImportPaths(job.request.paths as string[]);
  }, [job]);
  const looked = useRef<string | null>(null);
  const found = ({ path, kind, years: asked, scope, pool_name }: FolderCheck) => {
    if (looked.current === path) return;
    looked.current = path;
    if (kind !== "unfinished_build") return;
    if (asked) setYears(asked);
    const before = pickOf(scope ?? undefined, pool_name);
    if (before) setPick(before);
  };
  const buildRequest = () => ({ years, scope: scopeOf(pick), pool_name: pick.choice === "stocks" ? pick.poolName.trim() : null });

  // Opened with data there already: the setup run again, not for the first time.
  const [again] = useState(status.has_data);
  // The data that was in use when the setup went on with another folder: said while this page is open.
  const [previous, setPrevious] = useState<string | null>(null);

  const go = (next: Step, patch: SetupSaveRequest = {}) => {
    if (named) location.replace(href.setup()); // from here on the setup comes back where it was
    setStep(next);
    setReached((r) => Math.max(r, flow.indexOf(next)));
    save.mutate({ step: next, ...patch });
  };
  const start: Ctx["start"] = async (kind, request, next, patch = {}) => {
    const j = await begin.mutateAsync({ kind, request });
    setJobId(j.id);
    go(next, { ...patch, job_id: j.id });
  };
  const running = !!job && !finished(job);
  const stop = () => {
    if (job && running) cancel.mutate({ id: job.id });
  };
  // Leaving a step: a build pauses, an import stops; the history keeps running behind.
  const leave = (to: Step) => {
    if (step === "import" || (step === "build" && job?.kind === "data_build")) stop();
    setLost(null);
    begin.reset();
    go(to);
  };
  const goOn = () => {
    if (!backfill) go("ready");
    else if (job?.kind === "data_backfill") go("history");
    else void start("data_backfill", {}, "history").catch(() => go("history")); // which says why, and can start it again
  };

  // A finished build or import: everything reads the new data; a build goes on to the history unless turned off. When
  // what it did does not read (lost), the folder says whether the data is there. One stopped or failed may have left
  // data too: a build saves what it has before it adds the last days.
  const handled = useRef<number | null>(null);
  const [lost, setLost] = useState<Error | null>(null);
  const [built, setBuilt] = useState<BuildResult | null>(null);
  const result = useCall("jobs_result", job?.state === "succeeded" ? { id: job.id } : null);
  useEffect(() => {
    if (!job || !finished(job) || handled.current === job.id) return;
    if (job.state === "succeeded" && !(result.data || result.error)) return;
    handled.current = job.id;
    void askAgain(client, { predicate: (q) => q.queryKey[0] !== "jobs_result" && q.queryKey[0] !== "setup_status" });
    const asked = askAgain(client, { queryKey: ["setup_status"] });
    if (job.state !== "succeeded") return;
    const here = job.kind === "data_build" && step === "build";
    if (!result.data) {
      setLost(result.error);
      if (here) void asked.then(() => client.getQueryData<SetupStatus>(["setup_status", {}])?.has_data && goOn());
    } else if (here && ["built", "exists"].includes((result.data as BuildResult).status)) {
      setBuilt(result.data as BuildResult);
      // Only once the App knows of the data (App.tsx), read or not: until then it leads every page back to here.
      void asked.then(goOn);
    }
  }, [job, result.data, result.error, step, backfill, client]); // eslint-disable-line react-hooks/exhaustive-deps

  // What the user does next takes away what was said of a result that did not read.
  const ctx: Ctx = {
    status, imports, source, years, backfill, folder, importPaths, pick, buildRequest, job, stop, goOn, found, built,
    switched: (home, before) => setPrevious((kept) => (status.has_data ? before : home === kept ? null : kept)),
    go: (next, patch) => {
      setBuilt(null);
      setLost(null);
      begin.reset();
      go(next, patch);
    },
    start: (...given) => {
      setLost(null);
      return start(...given);
    },
  };
  const back = () => leave(flow[Math.max(0, at - 1)]!);

  return (
    <section className="card setup" aria-label="首次启动">
      <div className="col tight">
        <span className="small muted">首次启动 · {SOURCE_NAMES[source]}</span>
        <h1 className="setup-title">先把本地数据准备好</h1>
        <span className="small sub">数据存在你自己的电脑上。可以用 BaoStock 新建，{imports ? "也可以导入你已有的数据，或者" : "也可以"}直接用电脑上已有的 WeQuant 数据；任何一步都可以回到前面改。</span>
        {step === "source" && <span className="small sub">{tx.common.notAdvice}</span>}
        {again && status.has_data && step !== "history" && step !== "ready" && (
          <span className="small note">
            现在的数据文件夹里已经有数据，重新运行向导不会删除它。<a href={href.data()}>回到数据页 ›</a>
          </span>
        )}
        {previous && step !== "ready" && (
          <span className="small note" role="note" aria-label="原来的数据">
            原来的数据在{" "}
            <span className="path" translate="no">
              {previous}
            </span>
            ，没有动。想回去，在第 1 步选“使用已有的数据”，再用“浏览…”选它。
          </span>
        )}
      </div>
      <ol className="setup-steps" aria-label="步骤">
        {flow.map((s, i) => (
          <li key={s}>
            <button type="button" disabled={i > reached || i === at} aria-current={i === at ? "step" : undefined} className={i < at ? "done" : ""} onClick={() => leave(s)}>
              <span className="setup-dot">{i < at ? "✓" : i + 1}</span>
              {stepName(s, years)}
            </button>
          </li>
        ))}
      </ol>
      {begin.isError && <Problem error={begin.error} />}
      {cancel.isError && <Problem error={cancel.error} />}
      {lost && <Problem error={lost} />}
      {step === "source" && (
        <SourceStep
          ctx={ctx}
          setSource={(s) => {
            setSource(s);
            setReached(0);
          }}
          setYears={setYears}
          setBackfill={setBackfill}
          setFolder={setFolder}
          setPick={setPick}
          busy={begin.isPending}
        />
      )}
      {step === "build" && <BuildStep ctx={ctx} back={back} result={(result.data as BuildResult | undefined) ?? null} lost={lost !== null} busy={begin.isPending} />}
      {step === "history" && <HistoryStep ctx={ctx} back={back} />}
      {step === "import_folder" && <ChooseStep ctx={ctx} back={back} setImportPaths={setImportPaths} />}
      {step === "import_check" && <CheckStep ctx={ctx} back={back} busy={begin.isPending} />}
      {step === "import" && <ImportStep ctx={ctx} back={back} result={(result.data as OwnImported | undefined) ?? null} />}
      {step === "ready" && <ReadyStep ctx={ctx} back={back} />}
    </section>
  );
}

/** A job's failure in the backend's Chinese words. */
export function JobFailure({ job }: { job: JobInfo }) {
  const L = useLabels();
  return (
    <div className="problem" role="alert">
      <strong>没有完成</strong>
      <ul className="serrors">{job.error?.detail?.length ? job.error.detail.map((d, i) => <li key={i}>{L.detail(d)}</li>) : <li>{L.stage(job.stage, job.params) || job.text}</li>}</ul>
    </div>
  );
}
