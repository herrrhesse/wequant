// The desktop app's 更改位置, once a folder is chosen: what is there and what can be done with it (place.ts), then the
// move or copy as it goes, and what came of it. The Python version keeps its own (Location.tsx).
import { useState } from "react";
import { size } from "../../api/files";
import type { FolderState } from "../../api/folderCheck";
import { useFolderCheck } from "../../api/folders";
import { finished, useJobs } from "../../api/jobs";
import type { JobInfo, Relocated } from "../../api/types.gen";
import { FolderProblem } from "../../components/FolderPicker";
import { Problem } from "../../components/Problem";
import { StopJob } from "../../components/StopJob";
import { useLabels } from "../../labels";
import { closedMoves, closeMove } from "../../local";
import { href } from "../../router";
import { innerOf, leftBehind, type Mode, placeOf } from "./place";

const WORDS: Record<Mode, { label: string; desc: string; go: string; on: string }> = {
  copy: { label: "复制过去，旧位置保留", desc: "核对无误后才改用新位置。旧位置的数据原样留着，会多占一份空间。", go: "开始复制", on: "接着复制" },
  move: { label: "移过去", desc: "逐个核对无误后才改用新位置，再删掉旧的。在同一块盘上只改位置，不另外占空间。", go: "开始移动", on: "接着移动" },
  use: { label: "直接改用", desc: "", go: "直接改用", on: "直接改用" },
};
const Path = ({ children }: { children: string }) => (
  <span className="path" translate="no">
    {children}
  </span>
);

export function MoveTo(props: {
  chosen: string;
  current: string;
  /** The folder in use, as the backend sees it. */
  here: FolderState;
  last: string | null;
  broken: boolean;
  need: number | null;
  busy: boolean;
  error: unknown;
  onBack: () => void;
  onCancel: () => void;
  onGo: (m: Mode, to: string) => Promise<void>;
}) {
  const L = useLabels();
  const { mine, elsewhere } = useJobs();
  const chosen = useFolderCheck(props.chosen);
  const inner = useFolderCheck(innerOf(chosen.check));
  const [wanted, setWanted] = useState<Mode | null>(null);
  const known = chosen.check && props.here.ready && (innerOf(chosen.check) === null || inner.check) ? chosen.check : null;
  const place = known && placeOf({ ...props, here: props.here.check, chosen: known, inner: inner.check });
  const at = known?.kind === "other" && inner.check?.kind === "unfinished_build" ? inner.check : known;
  const error = chosen.error ?? inner.error ?? props.error;
  const back = (
    <>
      <button type="button" className="btn soft" onClick={props.onBack}>
        ‹ 重新选位置
      </button>
      <button type="button" className="btn soft" onClick={props.onCancel}>
        取消
      </button>
    </>
  );
  // A first build that was cut short there, or that still runs in its folder: nothing to use yet, and no place for
  // other data. The setup goes on with it; it changes nothing before the user goes on there (router.ts).
  if (at?.kind === "unfinished_build") {
    const building = elsewhere.some((j) => j.kind === "data_build" && !finished(j) && j.home === at.path);
    return (
      <div className="inner loc-confirm">
        <span className="b">
          <Path>{at.path}</Path>
        </span>
        <span className="small sub" role="note" aria-label="没有建完">
          {building ? "这里正在首次建库，还没有能用的数据。建好以后再来选它，就能直接改用。" : "这里上次建库没有做完，还没有能用的数据。可以接着建，现在的数据不会动。"}
        </span>
        <div className="row">
          {back}
          {!building && (
            <a className="btn acc" href={href.setup(at.path)}>
              接着建
            </a>
          )}
        </div>
      </div>
    );
  }
  const modes = place?.modes ?? [];
  const mode = wanted && modes.includes(wanted) ? wanted : modes[0];
  const waiting = mine.filter((j) => !finished(j));
  return (
    <div className="inner loc-confirm">
      <span className="b">
        {mode && mode !== "use" ? "把数据放到 " : ""}
        <Path>{place?.to ?? props.chosen}</Path>
      </span>
      {(place || !error) && (
        <span className="small sub" role="note" aria-label="这个文件夹">
          {place ? place.note : "正在查看这个文件夹…"}
        </span>
      )}
      {error !== null && error !== undefined && (chosen.error || inner.error ? <FolderProblem error={error} /> : <Problem error={error} />)}
      {modes.length > 1 && (
        <div role="radiogroup" aria-label="怎么处理现有数据" className="col tight">
          {modes.map((m) => (
            <label key={m} className={`loc-mode${mode === m ? " on" : ""}`}>
              <input type="radio" name="loc-mode" checked={mode === m} onChange={() => setWanted(m)} />
              <span className="col">
                <span className="small b">{WORDS[m].label}</span>
                <span className="tiny muted">{WORDS[m].desc}</span>
              </span>
            </label>
          ))}
        </div>
      )}
      {mode && place!.short[mode] && (
        <span className="small warn-text" role="note" aria-label="空间">
          {place!.short[mode]}
        </span>
      )}
      {mode === "use" && waiting.length > 0 && (
        <span className="small sub" role="note" aria-label="没做完的任务">
          没做完的任务会在原来的文件夹里继续。
        </span>
      )}
      {mode && mode !== "use" && (
        <span className="small sub" role="note" aria-label="什么时候">
          {waiting.length > 0 && `会等${[...new Set(waiting.map((j) => `“${L.name("job_kinds", j.kind)}”`))].join("、")}做完再开始。`}
          期间可以照常看个股、改策略；更新数据要等它做完。
        </span>
      )}
      <div className="row">
        {back}
        {mode && (
          <button type="button" className="btn acc" disabled={props.busy} onClick={() => void props.onGo(mode, place!.to).catch(() => undefined)}>
            {place!.goesOn ? WORDS[mode].on : WORDS[mode].go}
          </button>
        )}
      </div>
    </div>
  );
}

/** How many of the files left behind are named: there may be hundreds, where the deleting was cut short. */
const SOME = 5;

/** The move or copy as it goes, and what came of it. */
export function MoveLine({ job, moved, home }: { job: JobInfo; moved: Relocated | null; home: string }) {
  const L = useLabels();
  const old = useFolderCheck(moved?.mode === "copy" ? moved.previous : null).check?.data_bytes ?? null;
  const known = closedMoves.use().includes(String(job.id));
  const verb = (job.request.mode ?? moved?.mode) === "copy" ? "复制" : "移动";
  if (!finished(job))
    return (
      <div className="inner loc-progress" role="status" aria-label={`正在${verb}数据`}>
        <span className="bar" aria-hidden="true">
          <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
        </span>
        <span className="small sub">
          {job.state === "queued" ? "前面还有任务，做完就开始。" : `${L.stage(job.stage, job.params) || job.text} · ${Math.round(job.fraction * 100)}%`}
        </span>
        {job.cancellable !== false && <StopJob key={job.id} job={job} label="取消" className="btn sm soft push" />}
      </div>
    );
  // One that was cut short is said below, where it can go on (CutShort).
  if (job.state === "cancelled" && job.stage !== "interrupted")
    return (
      <span role="status" className="small b">
        已取消，数据仍在 <Path>{home}</Path>，没有动过。
      </span>
    );
  if (job.state !== "succeeded" || !moved) return null;
  const left = known ? [] : leftBehind(moved.left_files ?? []);
  return (
    <div role="status" className="col tight">
      <span className="small ok b">
        数据已{verb}到 <Path>{moved.home}</Path>
        {moved.renamed ? "" : `（${moved.files.toLocaleString("en-US")} 个文件，${size(moved.bytes)}）`}，所有页面已经改用这里的数据。
      </span>
      {moved.mode === "copy" && (
        <span className="small sub">
          旧位置 <Path>{moved.previous}</Path> 没有动过{old !== null && `，约占 ${size(old)}`}，确认没问题后可以自己删掉。
        </span>
      )}
      {left.map(({ text, look, paths }) => (
        <details key={text} open={look} className={`small left-files ${look ? "warn-text" : "sub"}`}>
          <summary>
            旧位置可能还有 {paths.length.toLocaleString("en-US")} 个文件{text}
          </summary>
          <ul>
            {paths.slice(0, SOME).map((p) => (
              <li key={p}>
                <Path>{p}</Path>
              </li>
            ))}
          </ul>
          {paths.length > SOME && `这里只列了前 ${SOME} 个。`}
        </details>
      ))}
      {left.length > 0 && (
        <div className="row">
          <button type="button" className="btn soft sm" onClick={() => closeMove(job.id)}>
            知道了
          </button>
        </div>
      )}
    </div>
  );
}

/** The move or copy that closing WeQuant, or a power cut, stopped: it goes on where it was, or the user leaves it. */
export function CutShort({ job, home, busy, onGo }: { job: JobInfo; home: string; busy: boolean; onGo: (m: Mode, to: string) => Promise<void> }) {
  const { to, mode } = job.request as { to: string; mode: "move" | "copy" };
  const [left, setLeft] = useState(false);
  const check = useFolderCheck(to).check;
  const seen = closedMoves.use().includes(String(job.id));
  // It may be used by now, or hold something else: then there is nothing to go on with.
  const begun = check?.kind === "unused_copy" && check.copy?.of_current === true;
  if (!check || !(begun || check.kind === "missing" || check.kind === "empty") || (seen && !(left && begun))) return null;
  const much = begun && check.data_bytes !== null ? `，约 ${size(check.data_bytes)}` : "";
  return (
    <div className="inner loc-confirm" role="note" aria-label="上次没有做完">
      <span className="small">
        {left ? (
          <>
            不会再提醒。已经复制过去的请自己删掉：<Path>{to}</Path>
            {much}。
          </>
        ) : (
          <>
            上次{mode === "copy" ? "复制" : "移动"}没有做完，数据仍在 <Path>{home}</Path>。
            {begun && (
              <>
                已经复制到 <Path>{to}</Path> 的还留着{much}。
              </>
            )}
          </>
        )}
      </span>
      {!left && (
        <div className="row">
          <button type="button" className="btn acc" disabled={busy} onClick={() => void onGo(mode, to).catch(() => undefined)}>
            接着做
          </button>
          <button
            type="button"
            className="btn soft"
            disabled={busy}
            onClick={() => {
              setLeft(true);
              closeMove(job.id);
            }}
          >
            不做了
          </button>
        </div>
      )}
    </div>
  );
}
