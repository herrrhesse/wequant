// In the desktop app, on every page above the status bar: that a move of the data left files in the old folder, until the
// user says 知道了. The move may have ended while they were away, or WeQuant closed: nothing else would say so then. The
// data page says which files (MoveTo.tsx). They may be gone by now: opened again, the App may have taken them along.
import { useAppBackend } from "../api/app";
import { useCall } from "../api/client";
import { newest, useJobs } from "../api/jobs";
import type { JobInfo, LeftFile, Relocated } from "../api/types.gen";
import { closedMoves, closeMove } from "../local";
import { toLookAt } from "../pages/data/place";
import { href, useRoute } from "../router";

/** The move whose files in the old folder are still to be said, while the data are where it took them. */
export function useOldFiles(): { job: JobInfo; moved: Relocated; files: LeftFile[] } | null {
  const app = useAppBackend() === true;
  const last = newest(useJobs().mine, "data_relocate");
  const closed = closedMoves.use();
  const job = app && last?.state === "succeeded" && !closed.includes(String(last.id)) ? last : null;
  const result = useCall("jobs_result", job && { id: job.id }).data;
  const moved = result && "previous" in result ? (result as Relocated) : null;
  return job && moved?.left_files?.length ? { job, moved, files: moved.left_files } : null;
}

export function OldFiles() {
  const left = useOldFiles();
  if (useRoute().page === "data" || !left) return null;
  const { job, moved, files } = left;
  const look = files.filter(toLookAt).length;
  return (
    <section className="old-version" aria-label="旧位置还有文件">
      <strong>
        数据已经移动到 <span className="path">{moved.home}</span>
      </strong>
      <span className="small sub">
        旧位置 <span className="path">{moved.previous}</span> 可能还有 {files.length} 个文件{look > 0 && `，其中 ${look} 个请先看一下再删`}。
      </span>
      <a className="link small" href={href.data()}>
        去数据页看是哪些 ›
      </a>
      <button type="button" className="btn soft push" onClick={() => closeMove(job.id)}>
        知道了
      </button>
    </section>
  );
}
