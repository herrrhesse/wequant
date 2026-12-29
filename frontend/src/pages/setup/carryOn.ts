// What the setup says of a first build that was cut short, or may be: which of its downloads the next one uses again
// is not the same in the two versions. Python names each stock's rows by the first and last day asked for, and asks up
// to today: on another day they are other files. The desktop app writes down the days when a build starts and goes on
// with those, however late; leaving its page is one thing, closing its window another (it pauses the job). Which one it
// is comes from the answers, not from the window: the browser tests have the app's answers too.
import type { FolderCheck } from "../../api/folderCheck.ts";
import type { BuildEstimate, JobInfo } from "../../api/types.gen";
import type { Years } from "./SetupPage";

/** Step 1, in Python: under a folder where the setup's own last build stopped. */
export const CUT_SHORT = "上次建库没有做完，会接着下载。当天已经下载的不会重下；隔了交易日，或者改了年数，行情要重新下载。";

/** Step 1, in the app: under any folder with an unfinished build; years: those chosen now. */
export function cutShort({ years: before, scope }: FolderCheck, years: Years): string {
  if (!before || !scope) return "上次建库没有做完，但是上次选的年数和股票读不出来，请重新选。行情可能要重新下载。";
  if (before !== years) return `上次建库没有做完，建的是最近 ${before} 年。改了年数，行情要重新下载。`;
  return "上次建库没有做完，会接着下载，已经下载的不会重下。";
}

/** Step 1, after the time a build takes: "" with nothing downloaded. Only the app estimates the space (bytes). */
export function downloaded({ already, bytes }: BuildEstimate): string {
  if (already <= 0) return "";
  return `；上次已经下载了 ${already} 只股票，${bytes == null ? "当天按同样的年数继续，" : ""}不用重下`;
}

/** Whether a job is the app's: its jobs name their data folder. */
const app = (job: JobInfo | null) => job?.home != null;

/** Step 2, while the build runs; there: the folder has data, so that the other pages open. */
export function leaving(job: JobInfo | null, there: boolean): string {
  if (app(job)) {
    const stay = "关闭 WeQuant，关闭会暂停。回到上一步也会暂停，继续时会接着下载。";
    return there ? `可以离开这个页面，但不要${stay}` : `建好之前，别的页面还打不开。不要${stay}`;
  }
  const back = "回到上一步会暂停，当天继续会接着下载。";
  return there ? `可以离开这个页面，建好后回到这里就能看到。${back}` : `建好之前，别的页面还打不开。${back}`;
}

/** Step 3, while the history fills in behind. */
export const behind = (job: JobInfo | null) =>
  `补全的进度在顶部状态栏和数据页也能看到，可以随时暂停和继续。${app(job) ? "关闭 WeQuant 会暂停，下次打开后在数据页继续。" : ""}`;

/** Step 2, once it is paused. */
export const paused = (job: JobInfo | null) =>
  app(job) ? "已暂停。已下载的部分保留，继续时会接着下载。" : "已暂停。已下载的部分保留，当天继续会接着下载；隔了交易日，行情要重新下载。";
