import { useEffect, useState } from "react";
import { justOpened, keepScroll } from "./kept.ts";

/** Hash routes keep every page's state in the URL, so the built files work from any path and back/forward restore it:
 * #/ (today), #/setup[?folder], #/data[?code&date&extend=1&scope=1&versions=1&changes=1&repair=1&stock], #/stock/CODE[?date&run&from], #/strategy[?id&view=list],
 * #/picks[?id&n&draft&date], #/backtest[?use&run&cmp=A,B&day]. */
export type Route =
  | { page: "today" }
  | { page: "setup"; folder: string | null }
  | { page: "data"; code: string | null; date: string | null; extend: boolean; scope: boolean; versions: boolean; changes: boolean; repair: boolean; stock: string | null }
  | { page: "stock"; code: string; date: string | null; run: string | null; from: string | null }
  | { page: "strategy"; id: string | null; list: boolean; fresh: boolean; pick: boolean }
  | { page: "picks"; id: string | null; n: number | null; draft: boolean; date: string | null }
  | { page: "backtest"; run: string | null; cmp: string[]; day: string | null; use: string | null };

export type Page = Route["page"];

const int = (v: string | null) => (v && /^\d+$/.test(v) ? Number(v) : null);

export function parse(hash: string): Route {
  const [path = "", query = ""] = hash.replace(/^#/, "").split("?");
  const q = new URLSearchParams(query);
  if (path === "/strategy") return { page: "strategy", id: q.get("id"), list: q.get("view") === "list", fresh: q.get("new") === "1", pick: q.get("new") === "pick" };
  if (path === "/picks") return { page: "picks", id: q.get("id"), n: int(q.get("n")), draft: q.get("draft") === "1", date: q.get("date") };
  if (path === "/backtest")
    return { page: "backtest", run: q.get("run"), cmp: (q.get("cmp") ?? "").split(",").filter(Boolean).slice(0, 3), day: q.get("day"), use: q.get("use") };
  const stock = path.match(/^\/stock\/([^/]+)$/);
  if (stock?.[1]) return { page: "stock", code: decodeURIComponent(stock[1]).toUpperCase(), date: q.get("date"), run: q.get("run"), from: q.get("from") };
  if (path === "/data") return { page: "data", code: q.get("code"), date: q.get("date"), extend: q.get("extend") === "1", scope: q.get("scope") === "1", versions: q.get("versions") === "1", changes: q.get("changes") === "1", repair: q.get("repair") === "1", stock: q.get("stock")?.toUpperCase() || null };
  if (path === "/setup") return { page: "setup", folder: q.get("folder") || null };
  return { page: "today" };
}

const qs = (params: Record<string, string | number | null | undefined | false>) => {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== null && v !== undefined && v !== false && v !== "") q.set(k, String(v));
  const s = q.toString();
  return s ? `?${s}` : "";
};

export const href = {
  today: () => "#/",
  /** The first-run setup (also run again from the data page); folder: fills in where a build's data goes, no more. */
  setup: (folder?: string | null) => `#/setup${qs({ folder })}`,
  strategy: (id?: string | null, list = false) => `#/strategy${qs({ id, view: list ? "list" : null })}`,
  /** Choose how to start: a blank strategy or a template. */
  newStrategy: () => "#/strategy?new=pick",
  /** The editor on the new-strategy draft (blank, or the template just chosen). */
  draftStrategy: () => "#/strategy?new=1",
  data: (code?: string | null, date?: string | null) => `#/data${qs({ code, date })}`,
  /** The data page with "扩大数据范围" open. */
  dataExtend: () => "#/data?extend=1",
  /** The data page at 数据范围. */
  dataScope: () => "#/data?scope=1",
  /** The data page at 版本历史. */
  dataVersions: () => "#/data?versions=1",
  /** The data page at 下载和修补; stock: the one to download again, filled in. */
  dataRepair: (stock?: string | null) => `#/data${qs({ repair: 1, stock })}`,
  /** The data page with 导入时的改动 open. */
  dataChanges: () => "#/data?changes=1",
  stock: (code: string, opts: { date?: string | null; run?: string | null; from?: string | null } = {}) =>
    `#/stock/${encodeURIComponent(code)}${qs({ date: opts.date, run: opts.run, from: opts.from })}`,
  picks: (opts: { id?: string | null; n?: number | null; draft?: boolean; date?: string | null } = {}) =>
    `#/picks${qs({ id: opts.id, n: opts.n, draft: opts.draft ? 1 : null, date: opts.date })}`,
  /** use: a strategy id, or "draft" for the strategy page's draft, preselected in "新建回测". */
  backtest: (opts: { run?: string | null; cmp?: string[]; day?: string | null; use?: string | null } = {}) =>
    `#/backtest${qs({ use: opts.use, run: opts.run, cmp: (opts.cmp ?? []).join(","), day: opts.day })}`,
};

/** What fills the page, as far as its top goes: another one opens at the top. A day of the backtest shown, or a run ticked
 * beside it, leaves the page where it is; the data page scrolls to what it was asked for. */
const place = (r: Route): string => {
  if (r.page === "strategy") return ["strategy", r.id, r.list, r.fresh, r.pick].join();
  if (r.page === "backtest") return ["backtest", r.run].join();
  return r.page === "stock" ? ["stock", r.code].join() : r.page;
};

/** The address of what is on the page already, which stays where it is: a strategy saved the first time. */
export function nowAt(to: string) {
  staying = location.hash !== to;
  location.hash = to;
}
let staying = false;

export function useRoute(): Route {
  const [route, setRoute] = useState(() => parse(location.hash));
  useEffect(() => {
    let shown = place(parse(location.hash));
    const scroll = keepScroll();
    justOpened();
    const onChange = () => {
      const next = parse(location.hash);
      if (!justOpened()) scroll.back();
      else if (place(next) !== shown && !staying) scrollTo(0, 0);
      staying = false;
      shown = place(next);
      setRoute(next);
    };
    window.addEventListener("hashchange", onChange);
    return () => {
      window.removeEventListener("hashchange", onChange);
      scroll.stop();
    };
  }, []);
  return route;
}
