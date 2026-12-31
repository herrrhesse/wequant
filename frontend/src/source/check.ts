// 检查连接: what the pages say of a look at whether BaoStock can be used now (source_check). It goes step by step and stops
// at the first that fails; what is wrong is said in the words of a download that was stopped by it (trouble.ts).
import type { SourceCheck, SourceState } from "../api/types.gen";
import { stops } from "./trouble.ts";

type Step = SourceCheck["steps"][number]["step"];

const NAMES: Record<Step, string> = { name: "找 BaoStock 的服务器", port: "连上服务器（端口 10030）", login: "登录", request: "问一个小问题" };
const ORDER: Step[] = ["name", "port", "login", "request"];
/** From here on an answer to the small question is slow, in seconds: it takes less than one. */
const SLOW = 5;

export interface CheckLine {
  name: string;
  state: "ok" | "failed" | "skipped";
  /** What came of it. */
  said: string;
}

/** Each step, also those not come to. */
export const checkLines = ({ steps }: SourceCheck): CheckLine[] =>
  ORDER.map((step) => {
    const done = steps.find((s) => s.step === step);
    if (!done) return { name: NAMES[step], state: "skipped", said: "前一步没有通过，没有查" };
    if (!done.ok) return { name: NAMES[step], state: "failed", said: "没有通过" };
    return { name: NAMES[step], state: "ok", said: step === "request" ? `${done.seconds.toFixed(1)} 秒答完` : "通过" };
  });

/** What a look says where a download that stopped says something else: it has nothing to go on with. */
const OWN: Partial<Record<SourceState["kind"], [happened: string, todo: string]>> = {
  blocked: ["BaoStock 把你的网络地址拉黑了{n}，现在下载不了。", "只能等 BaoStock 自动放开，在那以前不要反复检查；等不及，可以从它的官网进 QQ 群找管理员。有别的程序在用 BaoStock 的话，请先停掉：同一个网络里别的电脑、别的程序也算在一起。"],
  day_limit: ["今天问 BaoStock 的次数快到上限了，再多会被拉黑，所以没有再去问。", "明天再下载。今天别再用别的程序连 BaoStock。"],
  many_logins: ["刚才连了很多次，先歇一会儿，免得被 BaoStock 拉黑。", "过十分钟再点“检查连接”。"],
};

/** What it comes to; todo: "" where nothing is to be done. */
export function checkSays({ steps }: SourceCheck, now: Date): { ok: boolean; happened: string; todo: string; kind?: SourceState["kind"] | null } {
  const failed = steps.find((s) => !s.ok);
  if (failed) {
    const { kind } = failed;
    const own = kind && OWN[kind];
    if (own) return { ok: false, kind, happened: own[0].replace("{n}", failed.number ? `（${failed.number}）` : ""), todo: own[1] };
    const said = kind && stops({ kind, number: failed.number, next_at: null, until: null, tries: 1 }, null, now);
    // The words end in 继续, the button of a download that was stopped; here the way on is to look again.
    return said ? { ok: false, kind, happened: said.happened, todo: said.todo.replaceAll("“继续”", "“检查连接”") } : { ok: false, happened: failed.hint ?? `${NAMES[failed.step]}这一步没有通过。`, todo: "过一会儿再点“检查连接”。" };
  }
  const seconds = steps.find((s) => s.step === "request")?.seconds ?? 0;
  return seconds > SLOW ? { ok: true, happened: "BaoStock 现在能用，但是答得很慢。", todo: "可以现在下载，只是会比预计的久；不急的话，过几个小时再来。" } : { ok: true, happened: "BaoStock 现在能用，可以下载。", todo: "" };
}
