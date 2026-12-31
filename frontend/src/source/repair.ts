// 补齐缺的行情: what the pages say of the days the data lacks (data_fill_estimate) and of a fill that is done (data_fill).
// The days that may still come and those BaoStock does not have are two things: the second is a fact, nothing to repair.
import type { FillEstimate, FillResult, Missing } from "../api/types.gen";
import { show } from "../format.ts";
import { namesOf } from "./trouble.ts";

/** The days BaoStock does not have; "" where it had all it was asked for. also: others are missing besides. */
export const absentText = (absent: Missing | null | undefined, also = false) =>
  absent ? `${also ? "另外有" : "有"} ${show(absent.count)} 只股票缺了几天，那几天 BaoStock 自己也没有：${namesOf(absent)}。这不是下载出了错，更新时也不会再去问。` : "";

/** What the data lacks, once all of it was looked through. */
export function lacks({ missing, days, absent }: FillEstimate): { missing: string; absent: string } {
  return {
    missing: missing ? `有 ${show(missing.count)} 只股票一共缺 ${show(days)} 天的行情：${namesOf(missing)}。` : absent ? "BaoStock 有的行情都在。" : "从头到尾没有缺的行情。",
    absent: absentText(absent, !!missing),
  };
}

/** What a fill came to; what is still missing is what the estimate says afterwards. */
export function filledText({ status, filled, days, missing, data_version_name }: FillResult): string {
  const said = {
    filled: filled ? `补上了 ${show(filled.count)} 只股票一共 ${show(days)} 天的行情，存成了新版本 ${data_version_name}。` : "",
    whole: "从头到尾查了一遍，没有缺的行情。",
    nothing_came: "这次一天都没有补上，数据没有改动。",
  }[status];
  return `${said}${missing ? `还有 ${show(missing.count)} 只这次没有取到，过一会儿可以再补一次。` : ""}`;
}
