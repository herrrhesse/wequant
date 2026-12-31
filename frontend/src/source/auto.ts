// What the pages say of 打开时自动更新 while it is on and does not start: why, and what brings it back. When it starts is the
// backend's to say (data status auto_update).
import type { AutoUpdateRests } from "../api/types.gen";
import { clock, stops } from "./trouble.ts";

const NOW = "现在就要，点“更新到今天”。";

export function restsText(rests: AutoUpdateRests, now: Date): string {
  const { why, kind, number, next_at } = rests;
  const later = next_at ? `${clock(next_at, now)} 以后` : "过一阵";
  switch (why) {
    case "source": {
      const said = kind ? stops({ kind, number, next_at, until: null, tries: 0 }, null, now) : null;
      const happened = said?.happened ?? "BaoStock 现在用不了。";
      if (next_at) return `${happened}${later}会自动再更新。`;
      // There is 更新到今天 only while days are due; the check is always there, and never asks by itself.
      return `${happened}${said?.todo.replaceAll("“继续”", "“检查连接”") ?? ""}检查全部通过，自动更新就恢复。`;
    }
    case "not_published":
      return `最新一天的行情，BaoStock 还没有公布，${later}会自动再试。`;
    case "cancelled":
      return `你取消了这一次，等下一个交易日再自动更新。${NOW}`;
    case "unfinished":
      return `这一次自动更新没有做完，等下一个交易日再自动更新。${NOW}`;
    case "often":
      return `今天已经自动开始过 3 次，${later}再自动更新。${NOW}`;
    case "rolled_back":
      return `你退回过旧版本，自动更新先停着，免得又换成新的。点“更新到今天”，更新成功一次就恢复。`;
    case "damaged":
      return "有的数据版本读不出来，自动更新先停着，处理好以后自己恢复。";
    case "busy":
      return "有别的任务正在做，做完以后就会自动更新。";
    default:
      return "自动更新先停着。";
  }
}

/** Whether every page says so: without it the data would grow old with nobody told. Not what passes by itself soon, nor
 * what the user has just done. */
export const isToldEverywhere = ({ why }: Pick<AutoUpdateRests, "why">) => !["busy", "not_published", "cancelled"].includes(why);
