// What the desktop app says of the kept data versions: what each role means and when it changes, and, before a change,
// what it does. Which versions go, and what is reliable afterwards, is the backend's answer (a dry run), never worked out here.
import type { DataStatus, JobInfo, KeptVersion, KeptVersions, RolledBackFrom, VersionChanged, VersionRef } from "../api/types.gen";
import type { Action, NoCandidate, Role } from "../api/versionRoles";
import { current } from "../api/jobstate.ts";
import { localTime, show } from "../format.ts";

const NEXT = "下次更新、补历史或扩大范围以后";
const day = (iso: string) => localTime(iso).slice(0, 10);
export const nameOf = (v: VersionRef) => v.name ?? `版本 ${v.id}`;
/** A、B 和 C */
const and = (all: VersionRef[]) => all.map(nameOf).reduce((said, name, i) => (i === 0 ? name : i === all.length - 1 ? `${said} 和 ${name}` : `${said}、${name}`), "");
const is = (v: KeptVersion, role: Role) => v.roles.includes(role);
const among = (all: VersionRef[], v: VersionRef) => all.some((x) => x.id === v.id);

/** The version in use first, then the newest. */
export const inOrder = (all: KeptVersion[]) => [...all].sort((a, b) => Number(is(b, "current")) - Number(is(a, "current")) || b.id - a.id);

export interface Tag {
  text: string;
  kind: "acc" | "" | "warn";
}
export function tagsOf(v: KeptVersion, list: KeptVersions): Tag[] {
  const tags: (Tag | false)[] = [
    is(v, "current") && { text: "正在使用", kind: "acc" },
    is(v, "previous") && { text: v.id === list.rolled_back_from ? "退回前的那一版" : "上一版", kind: "" },
    is(v, "candidate") && { text: "观察中", kind: "" },
    is(v, "reliable") && { text: v.reliable_by === "user" ? "可靠版 · 你标的" : "可靠版", kind: "" },
    v.ruled_out === "marked_bad" && { text: "有问题 · 你标的", kind: "warn" },
    v.ruled_out === "error_issue" && { text: "发现错误", kind: "warn" },
    !v.readable && { text: "读不出来", kind: "warn" },
  ];
  return tags.filter((t) => t !== false);
}

/** A sentence for each role: what the version is, and when that changes. */
export function sentencesOf(v: KeptVersion, list: KeptVersions): string[] {
  if (!v.readable) return unreadable(v, list);
  const said: string[] = [];
  const stays = is(v, "reliable") || is(v, "candidate");
  if (is(v, "current")) said.push("选股、个股和今日页都用这一版。");
  if (is(v, "previous"))
    said.push(
      v.id === list.rolled_back_from
        ? `你退回之前用的就是它。${is(v, "reliable") ? "" : `${NEXT}，它会删掉。`}`
        : `最近一次更新、补历史或扩大范围之前的数据。${stays ? "" : "下次再有新的一版，它就让位。"}`,
    );
  if (is(v, "candidate"))
    said.push(
      `检查过，没有发现错误。${
        list.versions.some((x) => x.reliable_by === "user")
          ? "你标了可靠版，所以它先不接替。"
          : v.full_at
            ? `${day(v.full_at)} 满 7 天，之后第一次更新时还没有问题，就成为可靠版。`
            : ""
      }`,
    );
  if (is(v, "reliable"))
    said.push(
      v.reliable_by === "user"
        ? "你标的，会一直留着，直到你取消。在这之前不会自动换。"
        : "观察满 7 天，没有发现错误。以后有更新的一版观察满 7 天，就自动换成那一版。",
    );
  const never = is(v, "reliable") ? "。" : "，所以它不会自动当可靠版。";
  if (v.ruled_out === "marked_bad") said.push("不会自动当可靠版。标错了，可以再把它标为可靠。");
  if (v.ruled_out === "error_issue") said.push(`后来更新或补历史时发现了新的数据错误，日期不晚于这一版的最后一天${never}`);
  if (v.ruled_out === "rolled_back" && !is(v, "reliable")) said.push(`你退回过比它更早的一版${never}`);
  return said;
}

/** Whether there is one to go back to. */
const another = (list: KeptVersions) => list.versions.some((v) => v.readable && !is(v, "current"));

function unreadable(v: KeptVersion, list: KeptVersions): string[] {
  const said = [v.hint ?? "这一版读不出来，不能退回到它。"];
  if (is(v, "current")) said.push(`也可能只是暂时读不到，例如被别的程序占着：可以先关掉 WeQuant 再打开看看。${another(list) ? "还是不行，就退回到下面的一版。" : ""}`);
  else if (is(v, "reliable")) said.push(v.reliable_by === "user" ? "取消标记以后，它就不再保留。" : "观察中的那一版满 7 天以后会接替它。");
  else if (is(v, "candidate")) said.push("如果是文件坏了，下次更新时会另选一版来观察。");
  else said.push(`${NEXT}，它就不再保留。`);
  return said;
}

/** Why there is no reliable version yet; "" when there is one. */
export function noReliable(list: KeptVersions): string {
  if (list.versions.some((v) => is(v, "reliable"))) return "";
  const watched = list.versions.find((v) => is(v, "candidate"));
  if (watched && !watched.readable) return "还没有可靠版：在观察的那一版读不出来。";
  if (watched) return watched.full_at ? `还没有可靠版：${nameOf(watched)} 到 ${day(watched.full_at)} 满 7 天。` : "";
  if (!list.no_candidate) return "";
  const back = another(list) ? "可以退回到别的一版。" : "";
  const why: Record<NoCandidate, string> = {
    new_errors: "还没有可靠版，也没有在观察的：正在使用的这一版有新的数据错误。下一次没有新错误的更新会开始观察。",
    first_build_errors: "还没有可靠版，也没有在观察的：第一次建库的数据里有错误。下一次没有新错误的更新会开始观察。",
    check_failed: `还没有可靠版，也没有在观察的：正在使用的这一版检查时发现文件有错。${back}`,
    not_checked: "还没有可靠版：正在使用的这一版还没有检查完，下次更新时会接着检查。",
    not_updated_here: "还没有可靠版：这份数据不是 WeQuant 自己更新出来的，不会自动选。你可以自己标。",
    ruled_out: "还没有可靠版，也没有在观察的：下一次更新以后会重新开始观察。",
  };
  return why[list.no_candidate] ?? "";
}

/** Above every page while files of the version in use are damaged, though the data status reads: a page then goes on until
 * it needs one of them. */
const NO_WAY_BACK = "没有别的版本可以退回：有备份的话，请从备份恢复。";
export const damagedText = (v: KeptVersion, list: KeptVersions) => ({
  title: `正在使用的 ${nameOf(v)} 有问题`,
  text: `${v.hint ?? "这一版读不出来。"}${another(list) ? "" : NO_WAY_BACK}`,
});

/** Under the versions, where none can be gone back to. The next update leaves the one in use behind, unless that does not
 * read: no update can go on from it. */
export function aloneText(list: KeptVersions): string {
  if (another(list)) return "";
  if (list.versions.some((v) => is(v, "current") && !v.readable)) return NO_WAY_BACK;
  return list.versions.length === 1 ? "还没有别的版本可以退回。下次更新以后，会留下现在这一版。" : "";
}

/** In place of what a change was refused for, where the versions are others by now. */
export const CHANGED = "版本刚刚变了，请再看一遍。";

/** Whether errors in the data are why no version is reliable: they are those of the version in use. */
export const forErrors = (list: KeptVersions) =>
  !list.versions.some((v) => is(v, "reliable") || is(v, "candidate")) && (list.no_candidate === "new_errors" || list.no_candidate === "first_build_errors");

/** Whether the errors found after a version was saved can be seen: the page lists those of the version in use, which is
 * the newest unless the user went back. */
export const errorsSeen = (v: KeptVersion, list: KeptVersions) => v.readable && v.ruled_out === "error_issue" && list.rolled_back_from === null;

/** The buttons of a version. Of one in use that does not read, only going back to another is left. */
export function actionsOf(v: KeptVersion, list: KeptVersions): { action: Action; label: string }[] {
  const inUse = list.versions.find((x) => is(x, "current"));
  const clear = { action: "clear_reliable" as const, label: "取消可靠标记" };
  const marked = v.reliable_by === "user";
  if (!v.readable) return marked && inUse?.readable ? [clear] : [];
  const here = is(v, "current");
  const use = { action: "use" as const, label: newer(v, list) ? "回到这一版" : "退回到这一版" };
  if (inUse && !inUse.readable) return here ? [] : [use];
  return [
    ...(here ? [] : [use]),
    marked ? clear : { action: "mark_reliable" as const, label: is(v, "reliable") ? "一直留着它" : "标为可靠" },
    ...(here || v.ruled_out === "marked_bad" ? [] : [{ action: "mark_bad" as const, label: "标为有问题" }]),
  ];
}

/** Whether going to the version undoes having gone back: nothing is lost by it, so it is not asked about. */
export const newer = (v: KeptVersion, list: KeptVersions) => v.id > (list.versions.find((x) => is(x, "current"))?.id ?? 0);

export interface Question {
  title: string;
  lines: string[];
  /** The button that does it, and the one that does not. */
  go: string;
  stay: string;
}
/** What is asked before a change; done: the backend's answer on what it would do. */
export function question(action: Action, v: KeptVersion, list: KeptVersions, done: VersionChanged): Question {
  const name = nameOf(v);
  const stay = "取消";
  if (action === "use") return { title: `退回到 ${name}？`, lines: goingBack(v, list, done), go: `退回到 ${name}`, stay };
  if (action === "mark_reliable") {
    const keep = is(v, "reliable");
    const old = list.versions.find((x) => is(x, "reliable") && x.id !== v.id);
    const lines = [
      keep ? "它还是可靠版，以后不再自动换成更新的一版，直到你取消。" : "它会一直留着，直到你取消。以后不再自动换可靠版。",
      old && among(done.removed, old)
        ? `现在的可靠版 ${nameOf(old)} 会马上删掉，不能恢复。`
        : old
          ? `${nameOf(old)} 不再是可靠版。${stillThere(old, list)}`
          : gone(done),
      v.ruled_out === "marked_bad" && "你标的「有问题」会一起去掉。",
    ];
    return { title: keep ? `一直留着 ${name}？` : `把 ${name} 标为可靠？`, lines: lines.filter((l) => l !== false), go: keep ? "一直留着" : "标为可靠", stay };
  }
  if (action === "clear_reliable")
    return {
      title: `取消 ${name} 的可靠标记？`,
      lines: [`恢复自动。${reliableNext(done)}`, among(done.removed, v) ? `${name} 会马上删掉，不能恢复。` : stillThere(v, list)],
      go: "取消标记",
      stay: "不改了", // two buttons that say 取消 are easily mixed up
    };
  const watched = is(v, "candidate");
  const reliable = is(v, "reliable");
  const goes = among(done.removed, v) ? "会马上删掉，不能恢复。" : among(done.removed_by_next_version, v) ? `现在不删，${NEXT}会删掉。` : "";
  const what = watched ? "它不再观察" : reliable ? "它不再是可靠版" : "它以后不会自动当可靠版";
  const older = list.versions.some((x) => x.id < v.id && x.readable && !among(done.removed, x));
  const lines = [
    goes.startsWith("会") ? `${what}，${goes}` : `${what}。${goes}`,
    reliable && `${v.reliable_by === "user" ? "你的标记一起取消，恢复自动。" : ""}${reliableNext(done)}`,
    done.built_on_it.length > 0 &&
      `后来的 ${and(done.built_on_it)} 是接在它后面更新的，同样的问题可能也在里面。${older ? "要避开，请退回到更早的一版。" : ""}`,
  ];
  return { title: `把 ${name} 标为有问题？`, lines: lines.filter((l) => l !== false), go: "标为有问题", stay };
}

function goingBack(v: KeptVersion, list: KeptVersions, done: VersionChanged): string[] {
  const from = list.versions.find((x) => is(x, "current"));
  // What one that does not read holds may be known all the same: its record says it.
  const known = from && from.last_trade_date !== null ? from : null;
  const stocks = (x: KeptVersion) => `${x.scope_label ?? "—"}，${show(x.stock_count)} 只`;
  const lines = [`选股、个股和今日页马上改用它${known ? "" : `，数据到 ${show(v.last_trade_date)}`}。`];
  const moves = known?.last_trade_date !== v.last_trade_date;
  if (known) {
    if (moves) lines.push(`数据到哪天：${show(known.last_trade_date)} → ${show(v.last_trade_date)}`);
    if (known.first_date !== v.first_date) lines.push(`数据从哪天：${show(known.first_date)} → ${show(v.first_date)}`);
    if (stocks(known) !== stocks(v)) lines.push(`股票：${stocks(known)} → ${stocks(v)}`);
  }
  lines.push(done.removed.length > 0 ? gone(done) : "现在不会删掉任何版本。");
  if (from) {
    const goes = among(done.removed_by_next_version, from);
    lines.push(
      from.readable
        ? `想反悔，随时可以回到 ${nameOf(from)}。${goes ? `${NEXT}，它会删掉，就回不去了。` : ""}`
        : `${nameOf(from)} 读不出来，退回以后回不去。${goes ? `${NEXT}，它会删掉。` : ""}`,
    );
  }
  // Of the same last day, no day is to be had again: the update goes on as it would have.
  if (moves) lines.push(`下次更新从${done.next_update_from ? ` ${done.next_update_from} ` : "那以后"}接着补，这几天重新下载。`);
  return lines;
}

const gone = (done: VersionChanged) => (done.removed.length > 0 ? `会马上删掉 ${and(done.removed)}，不能恢复。` : "不会删掉任何版本。");
const stillThere = (v: KeptVersion, list: KeptVersions) =>
  is(v, "current") ? "它正在使用，先留着。" : v.id === list.rolled_back_from ? "它是退回前的那一版，先留着。" : is(v, "previous") ? "它还是上一版，先留着。" : "先留着。";
const reliableNext = (done: VersionChanged) =>
  done.reliable_after
    ? `${nameOf(done.reliable_after)} 已经观察满 7 天，马上成为可靠版。`
    : done.candidate_after
      ? `暂时没有可靠版：${nameOf(done.candidate_after)} 到 ${day(done.candidate_after.full_at)} 才满 7 天。`
      : "暂时没有可靠版，要等以后的一版观察满 7 天。";

/** What is said once it is done. */
export function doneText(action: Action, v: KeptVersion, list: KeptVersions, done: VersionChanged): string {
  const name = nameOf(v);
  if (action === "use") return `已${newer(v, list) ? "回到" : "退回到"} ${name}，所有页面已经换成它的数据。`;
  if (action === "mark_reliable") return is(v, "reliable") ? `会一直留着 ${name}。` : `已把 ${name} 标为可靠，会一直留着。`;
  if (action === "clear_reliable") return done.reliable_after ? `已取消标记，${nameOf(done.reliable_after)} 现在是可靠版。` : "已取消标记，暂时没有可靠版。";
  return `已把 ${name} 标为有问题。`;
}

/** On every page, while the data are those gone back to. */
export function backText(s: DataStatus, from: RolledBackFrom): { title: string; text: string } {
  const after = !from.readable
    ? `原来的 ${nameOf(from)} 读不出来，回不去。`
    : from.kept
      ? ""
      : `更新、补历史或扩大范围以后，就回不到 ${nameOf(from)} 了。`;
  const next = s.next_trading_day ? `下次更新从 ${s.next_trading_day} 接着补。` : "";
  return { title: `正在使用退回后的数据 ${s.data_version_name}，到 ${show(s.last_trade_date)}`, text: `选股、个股和今日页都按它计算。${next}${after}` };
}

/** What a job that changes the data says while no version can be changed; pause: whether it can be paused for it. */
const HOLDS: Record<string, { text: string; pause?: boolean }> = {
  data_update: { text: "正在更新数据，做完才能换版本。" },
  data_build: { text: "正在首次建库，建好才能换版本。" },
  data_relocate: { text: "正在复制数据，做完才能换版本。" },
  data_backfill: { text: "正在补更早的历史。要换版本，请先暂停它。", pause: true },
  data_extend: { text: "正在扩大数据范围。要换版本，请先暂停它。", pause: true },
};
/** The job of these (the data folder in use's) that keeps the versions as they are, running or waiting; null: none. */
export function heldBy(jobs: JobInfo[]): { text: string; pause?: boolean } | null {
  const job = current(jobs.filter((j) => j.kind in HOLDS));
  return job ? HOLDS[job.kind]! : null;
}
