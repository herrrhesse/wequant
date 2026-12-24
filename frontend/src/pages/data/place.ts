// What the desktop app's 更改位置 says of the folder chosen for the data, and what can be done there: only that is offered,
// so nobody starts what the backend refuses. The backend says what a folder is (folder_check); this only picks the
// sentence. Moving and copying need a new or empty folder, or a copy of these data begun before, which goes on.
import { size } from "../../api/files.ts";
import type { FolderCheck, LeftFile } from "../../api/types.gen";
import { join } from "../../components/paths.ts";

export type Mode = "copy" | "move" | "use";

/** The folder made for the data where the chosen one holds other things. */
export const SUB = "wequant-data";
/** It, where the chosen folder needs it: what is there is asked for as well. */
export const innerOf = (chosen: FolderCheck | null): string | null => (chosen?.kind === "other" ? join(chosen.path, SUB) : null);

export interface Facts {
  chosen: FolderCheck;
  /** The check of innerOf(chosen). */
  inner: FolderCheck | null;
  /** The data folder in use, its check (null where that cannot be made), and the last day its data have. */
  current: string;
  here: FolderCheck | null;
  last: string | null;
  /** The data in use do not read. */
  broken: boolean;
  /** What a move takes along, in bytes; null when not known. */
  need: number | null;
}

export interface Place {
  /** Where the data would be. */
  to: string;
  note: string;
  /** What can be done there, what is chosen at first on top; none: only another folder can be chosen. */
  modes: Mode[];
  /** Goes on with a copy begun there. */
  goesOn: boolean;
  /** What the disk seems not to have room for, by what is chosen. */
  short: Partial<Record<Mode, string>>;
}

const trimmed = (path: string) => path.replace(/[\\/]+$/, "");
/** Whether path lies in the folder root. Windows takes D:\a and d:\A for the same. */
function inside(path: string, root: string): boolean {
  const same = /^[A-Za-z]:|\\/.test(root) ? (p: string) => p.toLowerCase().replaceAll("\\", "/") : (p: string) => p;
  return same(path).startsWith(`${same(trimmed(root))}/`);
}

/** "（1.20 GB，到 2026-11-30；现在用的到 2026-12-23）" */
function known({ data_bytes: bytes, last_day: day }: FolderCheck, last: string | null): string {
  const facts = [bytes !== null && size(bytes), day && `到 ${day}`].filter(Boolean).join("，");
  return facts && `（${facts}${day && last ? `；现在用的到 ${last}` : ""}）`;
}

const FALLBACK: Partial<Record<FolderCheck["kind"], string>> = {
  python_data: "这是 Python 版 WeQuant 的数据，桌面版读不了。",
  incomplete: "这里的 WeQuant 数据不完整，或者格式对不上，不能用。",
};

/** Whether the backend takes along what is in the folder in use: data that do not open too, as they are, for the disk may
 * be failing. What cannot be told is the backend's to refuse. */
const taken = (here: FolderCheck | null) =>
  !here || ["app_data", "incomplete", "unfinished_build"].includes(here.kind) || (here.kind === "unused_copy" && here.copy?.whole === true);

export function placeOf(facts: Facts): Place {
  const { chosen, inner, current, here, last, broken, need } = facts;
  const only = (note: string, modes: Mode[] = [], to = chosen.path): Place => ({ to, note, modes, goesOn: false, short: {} });
  if (chosen.path === current) return only("这就是现在的数据文件夹。");
  if (inside(chosen.path, current)) return only("新位置不能在现在的数据文件夹里面，请另选一个文件夹。");
  const free = chosen.free_bytes;
  const take = (note: string, to: string, goesOn: boolean, there: number): Place => {
    if (!taken(here)) return only("现在的位置上没有数据，不能复制或移动。要改用别处的数据，请选有 WeQuant 数据的文件夹。");
    const short = need !== null && free !== null && free < need - there;
    return {
      to,
      note: broken ? `${note}现在的数据打不开，会原样放过去，到了新位置也还是打不开。` : note,
      modes: ["copy", "move"],
      goesOn,
      short: short
        ? { copy: `所在磁盘只剩 ${size(free)}，可能放不下。`, move: `所在磁盘只剩 ${size(free)}：在同一块盘上移动不用另外的空间，移到别的盘可能放不下。` }
        : {},
    };
  };
  const amount = `${need === null ? "要放过去多少，现在算不出来" : `要放过去约 ${size(need)}`}${free === null ? "" : `，所在磁盘还有 ${size(free)} 可用`}。`;
  switch (chosen.kind) {
    case "missing":
    case "empty":
      return take(amount, chosen.path, false, 0);
    case "app_data":
      return only(`这里已经有一份 WeQuant 数据${known(chosen, last)}。可以直接改用它，不能把现在的数据放进来。`, ["use"]);
    case "unused_copy": {
      const { from, of_current, whole } = chosen.copy!;
      if (of_current && !(whole && broken)) return take(`上次往这里复制没有做完。可以接着做，已经复制好的不用再来。${amount}`, chosen.path, true, chosen.data_bytes ?? 0);
      if (!whole) return only(`这里有一份从 ${from} 复制来、没有做完的数据，不能用，也不能接着做。确定不要了，请自己删掉这个文件夹再来。`);
      const use = of_current ? "现在的数据打不开，可以直接改用它。" : "可以直接改用它，不能把现在的数据放进来。";
      return only(`这里有一份从 ${from} 复制来的完整数据${known(chosen, last)}。${use}`, ["use"]);
    }
    case "other":
      if (!inner) return only("");
      if (inner.path === current) return only(`现在的数据就在这里面的 ${SUB} 文件夹。`);
      if (inner.kind === "missing" || inner.kind === "empty") return take(`这个文件夹里有别的东西，数据会放进里面新建的 ${SUB} 文件夹。${amount}`, inner.path, false, 0);
      if (inner.kind === "app_data" || inner.kind === "unused_copy") return placeOf({ ...facts, chosen: inner, inner: null });
      return only(`这个文件夹和里面的 ${SUB} 都有别的东西。请另选一个空文件夹。`);
    default:
      return only(chosen.why ?? FALLBACK[chosen.kind] ?? "");
  }
}

/** Whether a file that a move left in the old folder is to be looked at before it is deleted: also one with a reason that
 * is not known here. */
export const toLookAt = ({ why }: LeftFile): boolean => why !== "same" && why !== "half_written";

/** Of the files a move left in the old folder: those to be looked at first (look), then those that can be deleted. */
export function leftBehind(files: readonly LeftFile[]): { text: string; look: boolean; paths: string[] }[] {
  const of = (part: (file: LeftFile) => boolean) => files.filter(part).map((f) => f.path);
  return [
    { text: "，新位置里没有，或者和那里的不同：请先看一下再删", look: true, paths: of(toLookAt) },
    { text: "，新位置里都有一样的，可以放心删掉", look: false, paths: of((f) => f.why === "same") },
    { text: "，是没有存完的临时文件，可以放心删掉", look: false, paths: of((f) => f.why === "half_written") },
  ].filter((part) => part.paths.length > 0);
}
