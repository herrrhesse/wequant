// What the setup's folder step says about the folder chosen for the data, from the backend's folder check: the facts
// (its disk's free space, the data already there, made when missing), why the step cannot go on with it, and a warning
// that does not stop it (the disk may be too small for the build). The backend decides what a folder is; this only
// picks the sentence. Building and importing need a new or empty folder; "使用已有的数据" needs one with the desktop
// app's data. data_use_home refuses the same folders when the step goes on, so the two agree. A first build that
// was cut short carries on among the files it downloaded: the desktop app knows such a folder (unfinished_build)
// whichever is in use; Python only as the one in use, which is not switched to, from the setup's last job.
import { size } from "../../api/files.ts";
import type { BuildSpace, FolderCheck, FolderKind } from "../../api/folderCheck.ts";
import { CUT_SHORT, cutShort } from "./carryOn.ts";
import type { Source, Years } from "./SetupPage";

/** What the step says when the backend gives no reason of its own (wequant serve gives none). */
const UNUSABLE: Partial<Record<FolderKind, string>> = {
  python_data: "这是 Python 版 WeQuant 的数据文件夹，桌面版读不了。请选一个空文件夹重新建库，或者选桌面版用过的数据文件夹。",
  incomplete: "这个文件夹里的 WeQuant 数据不完整或格式对不上，不能直接用。请换一个文件夹。",
};
/** what: what needs an empty folder. */
const FULL = (kind: string, what: string) => `这个文件夹里已经有${kind}${what}需要一个空的文件夹，可以用“浏览…”新建一个。`;
/** Where a first build was cut short, anything but going on with it. */
const UNFINISHED = {
  import: "这里上次建库没有做完，不能导入到这里：请选“用 BaoStock 新建”接着建，或者换一个空的文件夹。",
  existing: "这里上次建库没有做完，还没有能用的数据：请选“用 BaoStock 新建”接着建，或者换一个文件夹。",
};
/** Data copied from elsewhere: whole ones are used like any other, those that are not only by going on with the copy. */
const COPY_CUT = "这里有一份复制到一半的 WeQuant 数据，还不能用。确定不要了，请自己删掉这个文件夹；要接着复制，请在原来那份数据的数据页点“接着做”。";
const NO_DATA = "选的文件夹里没有 WeQuant 数据：用上面的“浏览…”选一个有数据的文件夹。";

export interface FolderView {
  /** The folder's facts, as one line. */
  facts: string;
  /** Why the step cannot go on with this folder; "" when it can. */
  blocked: string;
  /** A warning that does not stop the step; "". */
  warning: string;
  /** What going on does in a folder where a first build stopped; "" elsewhere. */
  resumes: string;
}

export interface FolderFacts {
  check: FolderCheck | null;
  source: Source;
  /** It is the data folder in use (setup_status.home). */
  current: boolean;
  /** The data folder in use holds data. */
  hasData: boolean;
  /** The setup's last job is a first build that did not finish (paused, failed, or still stopping). */
  unfinished: boolean;
  /** About what the build takes on the disk (the backend's estimate), null when not known. */
  space: BuildSpace | null;
  years: Years;
  /** The user's own data can be imported too. */
  imports: boolean;
  /** The earlier history is filled in after the build. */
  backfill: boolean;
}

/** That the disk may be too small, and what would help: "" when it is not. With the earlier history filled in, fewer
 * years alone take no less, since the backfill brings the years left out. */
function tooSmall(free: number, { build, history }: BuildSpace, years: Years, backfill: boolean): string {
  const both = backfill && history ? build + history : null;
  const need = both ?? build;
  if (free >= need) return "";
  const less = years === 1 ? "少选一些股票" : "少建几年";
  const what = both === null ? "这次" : "建库加上补齐更早的历史";
  const or = both === null ? less : free >= build ? "先不补更早的历史" : `不补更早的历史，并且${less}`;
  return `所在磁盘只剩 ${size(free)}，${what}预计要占约 ${size(need)}，空间可能不够。可以换一个空间更大的磁盘上的文件夹，或者${or}。`;
}

export function folderView({ check, source, current, hasData, unfinished, space, years, imports, backfill }: FolderFacts): FolderView {
  if (!check) return { facts: "", blocked: "", warning: "", resumes: "" };
  const { kind } = check;
  const usable = kind === "app_data" || (kind === "unused_copy" && check.copy?.whole === true);
  const facts = [
    check.free_bytes !== null ? `所在磁盘还有 ${size(check.free_bytes)} 可用。` : "",
    usable ? `这里已经有一份 WeQuant 数据${[check.data_bytes !== null && size(check.data_bytes), check.last_day && `到 ${check.last_day}`].filter(Boolean).join("，").replace(/^.+$/, "（$&）")}。` : "",
    kind === "missing" ? "这个文件夹还不存在，下一步时会新建。" : current ? "这是现在的数据文件夹。" : kind === "empty" || kind === "unfinished_build" ? "下一步时改用这个文件夹。" : "",
  ].join("");
  const what = imports ? "新建或导入" : "新建";
  const why = kind === "other" ? FULL("别的文件。", what) : UNUSABLE[kind];
  const unusable = why !== undefined ? (check.why ?? why) : "";
  // Only files the backend takes for no data at all: data it cannot open (incomplete) may be worth getting back.
  const resumes =
    source !== "baostock" ? "" : kind === "unfinished_build" ? cutShort(check, years) : kind === "other" && current && !hasData && unfinished ? CUT_SHORT : "";
  let blocked: string;
  if (resumes) blocked = "";
  else if (kind === "unfinished_build") blocked = source === "import" ? UNFINISHED.import : UNFINISHED.existing;
  else if (kind === "unused_copy" && !usable) blocked = COPY_CUT;
  else if (source === "existing") blocked = usable ? "" : kind === "python_data" || kind === "incomplete" ? unusable : NO_DATA;
  else blocked = usable || (current && hasData && kind !== "missing") ? FULL("数据；", what) : unusable;
  const free = check.free_bytes;
  const warning = source === "baostock" && !blocked && free !== null && space ? tooSmall(free, space, years, backfill) : "";
  return { facts, blocked, warning, resumes };
}

/** Going on switches to the folder first (data_use_home), unless it is the one in use and there: the backend makes a
 * missing one then, the default folder included. */
export function switchFirst(check: FolderCheck, current: boolean): boolean {
  return !current || check.kind === "missing";
}
