// 存储位置: the data folder's path and the free space on its disk; "更改位置…" browses for a folder, then copies (the
// default; the old folder stays as it is) or moves the data there (a background job with progress and cancel; the
// backend checks the folder and the space and switches only after the copy checks out) or switches to a WeQuant data
// folder already there. After a switch every page reads the new folder at once: all cached answers are dropped. The
// old folder of a copy is the user's to delete: no delete button here.
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useCall, useCallMutation } from "../../api/client";
import { size } from "../../api/files";
import { finished, useJob, useJobs } from "../../api/jobs";
import type { JobInfo, Relocated } from "../../api/types.gen";
import { useFolderCheck } from "../../api/folders";
import { FolderPicker, FolderProblem } from "../../components/FolderPicker";
import { join } from "../../components/paths";
import { Problem, ReadFailed } from "../../components/Problem";
import { StopJob } from "../../components/StopJob";
import { useLabels } from "../../labels";
import { href } from "../../router";

type Mode = "move" | "copy" | "use";
const MODES: { mode: Mode; label: string; desc: string; go: string }[] = [
  { mode: "copy", label: "复制过去，旧位置保留", desc: "核对无误后才切换；旧位置的数据原样留着，需要再占一份空间。", go: "开始复制" },
  { mode: "move", label: "把现有数据移过去", desc: "核对无误后才切换，旧位置随后清空。", go: "开始移动" },
  { mode: "use", label: "直接使用那里已有的数据", desc: "不动现在的数据，切换后读那个文件夹里的。", go: "切换过去" },
];
/** The folder made for the data when the chosen folder already has other folders in it. */
const SUB = "wequant-data";

export function Location({ calendar }: { calendar?: React.ReactNode }) {
  const L = useLabels();
  const client = useQueryClient();
  const status = useCall("data_status", {});
  const home = status.data?.home ?? null;
  const here = useFolderCheck(home);
  const usage = useCall("storage_usage", {});
  const { mine, elsewhere } = useJobs();
  const running = mine.find((j) => j.kind === "data_relocate" && !finished(j)) ?? null;
  // The one started here is followed on once done, when the folder in use is another than the one it worked on.
  const [jobId, setJobId] = useState<number | null>(null);
  const job = useJob(jobId ?? running?.id ?? null);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "data_relocate" ? { id: job.id } : null);
  const moved = result.data && "previous" in result.data ? (result.data as Relocated) : null;
  // After a copy, the old folder as the backend sees it now (its size, with the cache that was not copied).
  const old = useFolderCheck(moved?.mode === "copy" ? moved.previous : null);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const useHome = useCallMutation("data_use_home");
  const [picking, setPicking] = useState(false);
  const [chosen, setChosen] = useState<string | null>(null);
  const [mode, setMode] = useState<Mode | null>(null);
  const [done, setDone] = useState("");

  const at = here.check?.path ?? home ?? "";
  // What a move or copy takes: the cache is not copied (it is rebuilt when used).
  const total = usage.data ? usage.data.current + usage.data.versions + usage.data.runs : null;
  const active = !!job && !finished(job);
  const busy = active || begin.isPending || useHome.isPending;

  return (
    <section className="card" aria-label="存储位置">
      <div className="card-head wrap">
        <h2>存储位置</h2>
        <span className="loc-path path" translate="no">
          {at}
        </span>
        <span className="small muted">
          {[
            usage.data && `数据、版本和回测存档共 ${size(total)} · 缓存 ${size(usage.data.cache)}`,
            here.check?.free_bytes != null && `所在磁盘还有 ${size(here.check.free_bytes)} 可用`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
        <button
          type="button"
          className="btn push"
          disabled={busy || !home || chosen !== null}
          onClick={() => {
            setDone("");
            setPicking(true);
          }}
        >
          更改位置…
        </button>
      </div>
      <ReadFailed of={[status, usage]} />
      {chosen !== null && !active && (
        <Confirm
          chosen={chosen}
          current={at}
          total={total}
          mode={mode}
          setMode={setMode}
          busy={busy}
          error={begin.error ?? useHome.error}
          building={elsewhere.filter((j) => j.kind === "data_build" && !finished(j)).map((j) => j.home!)}
          staying={mine.some((j) => !finished(j) && j.home != null)}
          onBack={() => {
            setChosen(null);
            setPicking(true);
          }}
          onCancel={() => {
            setChosen(null);
            begin.reset();
            useHome.reset();
          }}
          onGo={async (m, to) => {
            if (m === "use") {
              const r = await useHome.mutateAsync({ path: to });
              setChosen(null);
              setDone(`已切换到 ${r.home}`);
              void client.invalidateQueries();
              return;
            }
            const j = await begin.mutateAsync({ kind: "data_relocate", request: { to, mode: m } });
            setChosen(null);
            setJobId(j.id);
          }}
        />
      )}
      {job && <JobLine job={job} moved={moved} home={at} left={old.check?.data_bytes ?? null} />}
      {result.isError && (
        <div className="col tight">
          <span role="status" className="small ok b">
            所有页面已经换成 <span className="path">{at}</span> 的数据。
          </span>
          <Problem error={result.error} />
        </div>
      )}
      {done && (
        <span role="status" className="small ok b">
          {done}
        </span>
      )}
      {job?.state === "failed" && job.error && (
        <div className="problem" role="alert">
          <strong>没有完成，数据仍在原来的位置</strong>
          <ul className="serrors">
            {job.error.detail?.length ? job.error.detail.map((d, i) => <li key={i}>{L.detail(d)}</li>) : <li>{L.stage(job.stage, job.params)}</li>}
          </ul>
        </div>
      )}
      <div className="loc-foot">
        {calendar}
        <a className="small b push" href={href.setup()}>
          重新运行首次启动向导 ›
        </a>
      </div>
      {picking && home && (
        <FolderPicker
          title="选择数据存放的文件夹"
          start={at || home}
          openParent
          current={at}
          onClose={() => setPicking(false)}
          onChoose={(p) => {
            setPicking(false);
            setJobId(null);
            setDone("");
            setMode(null);
            begin.reset();
            useHome.reset();
            setChosen(p);
          }}
        />
      )}
    </section>
  );
}

function Confirm(props: {
  chosen: string;
  current: string;
  total: number | null;
  mode: Mode | null;
  setMode: (m: Mode) => void;
  busy: boolean;
  error: unknown;
  /** The folder in use has jobs not finished, which stay with it (the desktop app's; the Python version refuses). */
  staying: boolean;
  /** The other folders a first build runs in, or waits to. */
  building: string[];
  onBack: () => void;
  onCancel: () => void;
  onGo: (m: Mode, to: string) => Promise<void>;
}) {
  const { chosen, current, total, busy } = props;
  const { check, error } = useFolderCheck(chosen);
  const ready = check !== null;
  const isCurrent = check?.path === current;
  const isHome = check?.kind === "app_data";
  // Moving or copying needs an empty or new folder: a folder with other folders in it gets one made for the data.
  const dest = check?.has_dirs ? join(chosen, SUB) : chosen;
  const allowed = (m: Mode) => ready && !isCurrent && (m === "use" ? isHome : !isHome);
  const mode = props.mode && allowed(props.mode) ? props.mode : isHome ? "use" : "copy";
  const to = mode === "use" ? chosen : dest;
  const free = check?.free_bytes != null ? `，这个位置所在的磁盘还有 ${size(check.free_bytes)} 可用` : "";
  const note = !check
    ? error
      ? ""
      : "正在查看这个文件夹…"
    : isCurrent
      ? "这就是现在的数据目录。"
      : isHome
        ? `这个文件夹里已经有一份 WeQuant 数据${check.data_bytes !== null ? `（${size(check.data_bytes)}）` : ""}，可以直接改用它。`
        : `需要约 ${size(total)}（缓存不复制，用到时会重算）${free}。${dest !== chosen ? `这个文件夹里已有别的文件夹，数据会放进里面新建的 ${SUB} 文件夹。` : ""}${check.why ? check.why : ""}`;
  // A first build that was cut short there, or that still runs in its folder: nothing to use yet, and no place for
  // other data. The setup goes on with it; it changes nothing before the user goes on there (router.ts).
  if (check?.kind === "unfinished_build")
    return (
      <div className="inner loc-confirm">
        <span className="b path" translate="no">
          {check.path}
        </span>
        <span className="small sub" role="note" aria-label="没有建完">
          {props.building.includes(check.path)
            ? "这里正在首次建库，还没有能用的数据。建好以后再来选它，就能直接改用。"
            : "这里上次建库没有做完，还没有能用的数据。可以接着建，现在的数据不会动。"}
        </span>
        <div className="row">
          <button type="button" className="btn soft" onClick={props.onBack}>
            ‹ 重新选位置
          </button>
          <button type="button" className="btn soft" onClick={props.onCancel}>
            取消
          </button>
          {!props.building.includes(check.path) && (
            <a className="btn acc" href={href.setup(check.path)}>
              接着建
            </a>
          )}
        </div>
      </div>
    );
  return (
    <div className="inner loc-confirm">
      <span className="b">
        把数据放到{" "}
        <span className="path" translate="no">
          {to}
        </span>
      </span>
      <span className="small sub">{note}</span>
      {error !== null && error !== undefined && <FolderProblem error={error} />}
      <div role="radiogroup" aria-label="怎么处理现有数据" className="col tight">
        {MODES.map((m) => (
          <label key={m.mode} className={`loc-mode${mode === m.mode ? " on" : ""}${allowed(m.mode) ? "" : " off"}`}>
            <input type="radio" name="loc-mode" checked={mode === m.mode} disabled={!allowed(m.mode)} onChange={() => props.setMode(m.mode)} />
            <span className="col">
              <span className="small b">{m.label}</span>
              <span className="tiny muted">{ready && !isCurrent && !allowed(m.mode) ? (m.mode === "use" ? "这个文件夹里没有 WeQuant 数据。" : "那里已经有一份数据，只能直接改用。") : m.desc}</span>
            </span>
          </label>
        ))}
      </div>
      {mode === "use" && allowed("use") && props.staying && (
        <span className="small sub" role="note" aria-label="没做完的任务">
          没做完的任务会在原来的文件夹里继续。
        </span>
      )}
      {props.error !== null && props.error !== undefined && <Problem error={props.error} />}
      <div className="row">
        <button type="button" className="btn soft" onClick={props.onBack}>
          ‹ 重新选位置
        </button>
        <button type="button" className="btn soft" onClick={props.onCancel}>
          取消
        </button>
        <button type="button" className="btn acc" disabled={busy || !ready || isCurrent} onClick={() => void props.onGo(mode, to).catch(() => undefined)}>
          {MODES.find((m) => m.mode === mode)!.go}
        </button>
      </div>
    </div>
  );
}

function JobLine({ job, moved, home, left }: { job: JobInfo; moved: Relocated | null; home: string; left: number | null }) {
  const L = useLabels();
  const verb = (job.request.mode ?? moved?.mode) === "copy" ? "复制" : "移动";
  if (!finished(job))
    return (
      <div className="inner loc-progress" role="status" aria-label={`正在${verb}数据`}>
        <span className="bar" aria-hidden="true">
          <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
        </span>
        <span className="small sub">
          {L.stage(job.stage, job.params)} · {Math.round(job.fraction * 100)}%。期间不能更新数据和回测。
        </span>
        <StopJob key={job.id} job={job} label="取消" className="btn sm soft push" />
      </div>
    );
  if (job.state === "cancelled")
    return (
      <span role="status" className="small b">
        已取消，数据仍在 <span className="path">{home}</span>
      </span>
    );
  if (job.state === "succeeded" && moved)
    return (
      <div role="status" className="col tight">
        <span className="small ok b">
          数据已{verb}到 <span className="path">{moved.home}</span>（{moved.files} 个文件，{size(moved.bytes)}
          {moved.renamed ? "，同一块磁盘上直接改了位置" : ""}）。所有页面已经换成这里的数据。
        </span>
        {moved.mode === "copy" && (
          <span className="small sub">
            旧位置 <span className="path" translate="no">{moved.previous}</span> 的数据还在，没有动过
            {left !== null ? `，约占 ${size(left)}` : ""}。确认新位置一切正常后，可以自己删掉旧文件夹。
          </span>
        )}
        {moved.left_behind.length > 0 && (
          <span className="small warn-text">
            旧位置还有 {moved.left_behind.length} 个文件没能删除，可以之后手动删除：
            <span className="path">{moved.left_behind.slice(0, 5).join("、")}</span>
          </span>
        )}
      </div>
    );
  return null;
}
