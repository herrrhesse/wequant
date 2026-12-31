// What the pages say when BaoStock cannot be asked: while a job waits to ask it again, and once one has stopped. The
// backend says which kind of trouble it is (JobInfo.source); each has its own words here, what happened and what the
// user can do. BaoStock's own number is the only one shown, in brackets. A kind that is not known here (from a newer
// backend) is said in the backend's words.
import type { JobInfo, Kept, Missing, SourceState } from "../api/types.gen";
import { localTime, show } from "../format.ts";

interface Words {
  /** Why a job waits, without a full stop; and what the user can do meanwhile. */
  waits?: [why: string, meanwhile: string];
  /** What happened, once it has stopped. */
  happened?: string;
  todo?: string;
}

const SOMEONE = "同一个网络里别的电脑、别的程序也算在一起";
const REPORT = "请在“关于”里打开反馈页，把日志发给我们";

/** {n}: BaoStock's number in brackets, or nothing. */
const WORDS: Record<SourceState["kind"], Words> = {
  no_network: {
    waits: ["找不到 BaoStock 的服务器，这台电脑多半没有联网", "连上网以后，可以点“现在就试”"],
    happened: "找不到 BaoStock 的服务器，这台电脑多半没有联网。",
    todo: "随便打开一个网站看看。打不开，先把网络接好；打得开，就关掉 VPN 或代理。然后点“继续”。",
  },
  no_connection: {
    waits: ["连不上 BaoStock 的服务器", "开着 VPN 的话，先关掉，再点“现在就试”"],
    happened: "找得到 BaoStock 的服务器，但是连不上。",
    todo: "VPN、防火墙、公司或学校的网络都可能挡住它：关掉 VPN，或者换成手机热点，再点“继续”。换了网络也连不上，多半是 BaoStock 在维护，过几个小时再来。",
  },
  no_answer: {
    waits: ["BaoStock 没有回答", "不用管它，到时候会自己再试"],
    happened: "连上了 BaoStock，但是它不回答，或者答到一半就断了。",
    todo: "多半是 BaoStock 太忙或者在维护，过一两个小时再点“继续”。一直这样，就换个网络试试。",
  },
  garbled: {
    waits: ["BaoStock 的回答读不出来", "正在用的 Wi-Fi 要先登录网页的话，登录以后点“现在就试”"],
    happened: "BaoStock 的回答读不出来，可能在路上被改动了。",
    todo: `有的 Wi-Fi 要先登录网页，有的代理会改动内容：换个网络，再点“继续”。还是这样，${REPORT}。`,
  },
  server_error: {
    waits: ["BaoStock 自己出了错{n}", "不用管它，到时候会自己再试"],
    happened: "BaoStock 自己出了错{n}，不是这台电脑的问题。",
    todo: "过一两个小时再点“继续”。",
  },
  login_full: {
    waits: ["BaoStock 说同时登录的已经满了{n}", "还有别的程序在用 BaoStock 的话，请先关掉"],
    happened: "BaoStock 说同时登录的已经满了{n}。",
    todo: `把别的在用 BaoStock 的程序关掉，过十几分钟再点“继续”。${SOMEONE}。`,
  },
  many_logins: {
    waits: ["刚才重连了很多次，先歇一会儿再连，免得被 BaoStock 拉黑", "不用管它，到时候会自己接着下载"],
  },
  blocked: {
    happened: "BaoStock 把你的网络地址拉黑了{n}。WeQuant 已经停下，不会自己再去连。",
    todo: `等 BaoStock 自动放开以后再点“继续”，在那以前不要反复点；等不及，可以从它的官网进 QQ 群找管理员。有别的程序在用 BaoStock 的话，请先停掉：${SOMEONE}。`,
  },
  login_refused: {
    happened: "BaoStock 不让 WeQuant 登录{n}。",
    todo: `先看看 WeQuant 有没有新版本。已经是最新版的话，过一天再点“继续”；还是不行，${REPORT}。`,
  },
  outdated: {
    happened: "BaoStock 换了新的连接方式，这个版本的 WeQuant 连不上了{n}。",
    todo: "把 WeQuant 更新到最新版，再点“继续”。",
  },
  taken_over: {
    waits: ["别的程序也在用 BaoStock，WeQuant 的登录被它挤掉了", "把那个程序关掉，再点“现在就试”"],
    happened: "别的程序也在用 BaoStock，WeQuant 的登录被它挤掉了。",
    todo: `把那个程序停掉，再点“继续”。BaoStock 一次只让一个程序用，${SOMEONE}。`,
  },
  day_limit: {
    happened: "今天问 BaoStock 的次数快到上限了，再多会被拉黑，所以先停在这里。",
    todo: "{when}再点“继续”，会接着下载。今天别再用别的程序连 BaoStock。",
  },
  too_many_missing: {
    happened: "缺的股票太多，没有做成数据。",
    todo: `过一会儿再点“继续”，只会去取缺的这些。几次都是这样，${REPORT}。`,
  },
  bad_request: {
    happened: "BaoStock 不认 WeQuant 的请求{n}，多半是 WeQuant 的问题。",
    todo: `先看看 WeQuant 有没有新版本。已经是最新版的话，${REPORT}。`,
  },
};

const numbered = (text: string, number: string | null | undefined) => text.replace("{n}", number ? `（${number}）` : "");

/** When something is next, as said today: 10:35, 明天 00:05, 01-02 09:30. */
export function clock(iso: string, now: Date): string {
  const [day, time] = localTime(iso).split(" ") as [string, string];
  const on = (days: number) => localTime(new Date(now.getFullYear(), now.getMonth(), now.getDate() + days).toISOString()).slice(0, 10);
  return day === on(0) ? time : day === on(1) ? `明天 ${time}` : `${day.slice(5)} ${time}`;
}

type Waiting = Pick<JobInfo, "stage" | "source">;

/** Whether a job only pauses for some seconds between two tries, and stays at the stage it is at: too short for a time of
 * day, or for the user to do something about it. */
export const isBrief = (job: Waiting) => !!job.source && job.stage !== "source_wait";

/** How long after its time a first try that is still going on is said, in milliseconds. */
const LATE = 3000;
/** When a job that has just begun to wait is said to, unless it goes on before: at once, but for a first pause of some
 * seconds. Most often the next try does it, and the page would only flicker. null: at once. */
export const heardAt = (job: Waiting) => (isBrief(job) && job.source!.tries <= 1 && job.source!.next_at ? Date.parse(job.source!.next_at) + LATE : null);

/** Why a job waits, when it asks again, and what the user can do meanwhile; null: the backend's words. brief: for some
 * seconds only. */
export function waits({ kind, number, next_at, until, tries }: SourceState, now: Date, brief = false): { why: string; when: string; meanwhile: string } | null {
  const words = (WORDS[kind] as Words | undefined)?.waits;
  if (!words) return null;
  const next = next_at && Date.parse(next_at) > now.getTime() ? clock(next_at, now) : null;
  const tried = tries > 1 ? `（已经试了 ${tries} 次）` : "";
  return {
    why: numbered(words[0], number),
    when: !next ? "正在再试一次…" : brief ? `马上再试${tried}` : triesNow(kind) ? `${next} 再试${tried}${until ? `，最晚试到${clock(until, now).replace(/^\d/, " $&")}` : ""}` : `${next} 接着连`,
    meanwhile: brief ? "" : words[1],
  };
}

/** Whether a newer WeQuant may be the way out: 检查更新 is offered. */
export const wantsUpdate = (kind: string) => ["outdated", "login_refused", "bad_request"].includes(kind);

/** Whether trying at once helps: not while WeQuant itself holds back. */
export const triesNow = (kind: string) => kind !== "many_logins";

/** What happened and what the user can do, once BaoStock has stopped a job; null: a kind that is not known here. */
export function stops({ kind, number, next_at, missing }: SourceState, kept: Kept | null | undefined, now: Date): { happened: string; todo: string } | null {
  const { happened, todo } = (WORDS[kind] as Words | undefined) ?? {};
  if (!happened || !todo) return null;
  return {
    happened: missing ? `${kept?.of ? `${show(kept.of)} 只股票里` : ""}有 ${show(missing.count)} 只没有取到行情，缺得太多，没有做成数据。` : numbered(happened, number),
    todo: todo.replace("{when}", next_at ? `${clock(next_at, now)} 以后` : "明天"),
  };
}

/** What stopped a job, and what there is all the same. */
export interface Stop {
  source: SourceState;
  kept?: Kept | null;
}

/** What stopped a job that failed, where BaoStock did. */
export const stoppedBy = (job: JobInfo | null | undefined): Stop | null => (job?.state === "failed" && job.source ? { source: job.source, kept: job.kept } : null);

/** What there is all the same, once a job has stopped. */
export function keptText(kind: JobInfo["kind"], kept: Kept | null | undefined): string {
  const { stocks, of, first_day, last_day } = kept ?? {};
  const data = first_day && last_day ? `数据从 ${first_day} 到 ${last_day} 都在，照常能用` : "";
  if (data && (kind === "data_update" || kind === "data_refetch")) return `${data}。`;
  const stock = !stocks ? "" : stocks === of ? `${show(of)} 只股票的行情都已经下载好` : `已经下载好 ${show(stocks)} 只股票${of ? `（一共 ${show(of)} 只）` : ""}`;
  if (!data && stocks === 0) return "还没有下载好的股票。";
  return `${[data, stock || "已经下载的"].filter(Boolean).join("；")}${stock ? "，" : "都在，"}接着下载时不用重下。`;
}

/** How many stocks a sentence names. */
const NAMED = 5;

/** 甲（600001.SH）、乙（600002.SH） 等: the first of them. */
export function namesOf(missing: Missing): string {
  const named = missing.stocks.slice(0, NAMED).map(({ code, name }) => (name ? `${name}（${code}）` : code));
  return `${named.join("、")}${missing.count > named.length ? " 等" : ""}`;
}

/** The stocks whose bars could not be had, in one sentence; "" without any. */
export const missingText = (missing: Missing | null | undefined) =>
  missing?.count ? `有 ${show(missing.count)} 只股票的行情没有取全：${namesOf(missing)}。以后每次更新都会自动再取。` : "";

/** Under an estimate, where BaoStock's daily limit makes it take days; "" where it does not. */
export const daysText = (days: number | null | undefined) =>
  days && days > 1 ? `BaoStock 每天能问的次数有限，这次大约要分 ${days} 天下载：当天的次数用完会停下，第二天点“继续”就接着下。` : "";

/** Before a download starts. */
export const ALONE = "下载期间，别的程序不要连 BaoStock，家里别的电脑也不要：几个程序一起连，BaoStock 会把这个网络地址拉黑。";

/** Where BaoStock says which addresses it blocks and why. */
export const BLOCKED_PAGE = "https://www.baostock.com/blacklist";
