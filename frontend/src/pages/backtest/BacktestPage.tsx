// 回测, top to bottom: "新建回测" (strategy, dates, cash and benchmark filled with what will be used; the strategy
// page's "回测" button opens it with that strategy chosen), the card of a running backtest (read from the backend's
// job list, so it survives leaving the page or reloading), the comparison of ticked runs, the shown run's results,
// and the run records at the bottom.
import { useEffect, useMemo, useRef, useState } from "react";
import { commandOf, modelDefaults, useCall, useCallMutation } from "../../api/client";
import { useAppBackend } from "../../api/app";
import { useIndexQuotes } from "../../api/indexQuotes";
import { Command } from "../../components/Command";
import { INDEX_CHOICES, indexName } from "../../components/IndexSeg";
import { NEWEST_RUNS, noRunOf } from "../../runs/latest";
import { NO_BENCHMARK, PRICE_NAMES, SETTING_NAMES } from "../../runs/compare";
import { draftRunName, runName, UNSAVED } from "../../runs/names";
import { current, useJobs, useOwnJob } from "../../api/jobs";
import { jobView } from "../../api/jobstate";
import type { BacktestRequest, DataSpec, ExecutionSpec, JobInfo, RunRow } from "../../api/types.gen";
import { Choice } from "../../components/Choice";
import { NumInput } from "../../components/NumInput";
import { Problem, ReadFailed } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { StopJob } from "../../components/StopJob";
import { useElapsed } from "../../hooks";
import { t } from "../../i18n";
import { useLabels } from "../../labels";
import { href, type Route } from "../../router";
import { activeOf, archivedOf, EVERY } from "../../strategy/archived";
import { lastOr } from "../../strategy/last";
import { draftGap, readPageDraft } from "../../strategy/pageDraft";
import { byNewer, countOf, strategyNames, unreadableName, unreadableOf } from "../../strategy/unreadable";
import { tx } from "../../text";
import { useUi } from "../../ui";
import { ResultView } from "./ResultView";
import { Compare, RunList, type NameOf } from "./RunList";
import { failure } from "./shared";
import { SweepCard, SweepForm, useTried, type Tried } from "./Sweep";

type BacktestRoute = Extract<Route, { page: "backtest" }>;
const DRAFT_NAME = "策略页的草稿";
const DRAFT_KEY = "__draft";

export function BacktestPage({ route }: { route: BacktestRoute }) {
  const runs = useCall("runs_list", NEWEST_RUNS);
  const list = useCall("strategy_list", EVERY);
  const names = useMemo(() => strategyNames(list.data), [list.data]);
  const nameOf: NameOf = (r) => runName(r, names);
  // The job started here last; again: with the settings of the run shown, not from the form.
  const [started, setStarted] = useState<{ id: number; again: boolean; use?: string | null } | null>(null);
  const app = useAppBackend();
  const [tried, setTried, trying] = useTried();
  // The run just made whose result opens out of sight: below the table of 试几组参数, or for one run again.
  const [bring, setBring] = useState<string | null>(null);
  // A run was just ticked in the list, far below the comparison, which then comes into view.
  const ticked = useRef(false);
  // The draft's content hash tells which runs were made from it (runs record the hash of what they ran).
  const draft = readPageDraft();
  // A draft not complete yet is not sent (the backend would refuse it); it has no runs either.
  const draftCheck = useCall("strategy_validate", draft && !draftGap(draft) ? { strategy: draft.spec } : null);
  const draftHash = draftCheck.data?.strategy_hash ?? null;
  const rows = runs.data?.rows ?? [];
  const keyOf = (r: Pick<RunRow, "saved_as" | "strategy_hash">): string | null => r.saved_as[0]?.id ?? (draftHash && r.strategy_hash === draftHash ? DRAFT_KEY : null);
  // The chosen strategy: as opened (?use), else the strategy of the run shown, else of the newest run; where those are
  // not saved, the one opened last on 策略.
  // A run asked for that is not among those read (an older one) is asked for by itself, as its result below is: the
  // form would else name another strategy than the result's.
  const listed = route.run ? rows.find((r) => r.id === route.run) : rows[0];
  const older = useCall("runs_show", route.run && !listed && !runs.isPending ? { id: route.run } : null);
  const shownRun = listed ?? older.data;
  const chosen =
    (route.use === "draft" ? (draft ? DRAFT_KEY : null) : route.use) ?? (shownRun ? keyOf(shownRun) : null) ?? lastOr(activeOf(list.data)) ?? (draft ? DRAFT_KEY : null);
  // The result shown: the run asked for, else the chosen strategy's latest run.
  const latest = chosen ? rows.find((r) => (chosen === DRAFT_KEY ? !!draftHash && r.strategy_hash === draftHash : r.saved_as.some((x) => x.id === chosen))) : undefined;
  const id = route.run ?? latest?.id ?? null;
  const noneReads = !!list.data && activeOf(list.data).length === 0 && unreadableOf(list.data).length > 0;
  const choose = (key: string) => (location.hash = href.backtest({ use: key === DRAFT_KEY ? "draft" : key }));
  return (
    <main className="page">
      <StatusBar />
      <NewBacktest use={route.use} chosen={chosen ?? ""} onChoose={choose} onStarted={(id) => setStarted({ id, again: false })} sweep={app ? { busy: trying, onStarted: setTried } : null} />
      <Running started={started?.id ?? null} again={started?.again ? started.id : null} use={started?.use ?? null} names={names} onOpen={(run) => setBring(started?.again || tried ? run : null)} />
      {app && tried && <SweepCard key={tried.job} tried={tried} onClose={() => setTried(null)} onRun={(id, use) => setStarted({ id, again: true, use })} />}
      {runs.isError && <Problem error={runs.error} />}
      {route.cmp.length >= 2 && <Compare ids={route.cmp} nameOf={nameOf} ticked={ticked} />}
      {id && <ResultView key={id} id={id} day={route.day} names={names} bring={bring === id} onBrought={() => setBring(null)} onAgain={(job) => setStarted({ id: job, again: true })} />}
      {!id && runs.isSuccess && (
        <section className="card" aria-label="回测结果">
          <div className="empty">{chosen ? `${noRunOf(runs.data)}，设好日期和资金后点开始回测。` : noneReads ? tx.unreadable.all(...countOf(unreadableOf(list.data))) : "还没有策略。先在策略页写一个策略，再回来回测。"}</div>
          {!chosen && noneReads && (
            <a className="btn" style={{ alignSelf: "flex-start" }} href={href.strategy(null, true)}>
              {tx.unreadable.why}
            </a>
          )}
          {!chosen && !noneReads && (
            <a className="btn" style={{ alignSelf: "flex-start" }} href={href.newStrategy()}>
              去策略页新建
            </a>
          )}
        </section>
      )}
      {runs.data && <RunList runs={runs.data} selected={id} cmp={route.cmp} use={route.use} useOf={(r) => (keyOf(r) ? null : chosen === DRAFT_KEY ? "draft" : chosen)} names={names} onTick={() => (ticked.current = true)} />}
    </main>
  );
}

interface NewProps {
  use: string | null;
  chosen: string;
  onChoose: (key: string) => void;
  onStarted: (id: number) => void;
  /** 试几组参数, the App's alone. */
  sweep: { busy: boolean; onStarted: (tried: Tried) => void } | null;
}

function NewBacktest({ use, chosen, onChoose, onStarted, sweep }: NewProps) {
  const ui = useUi();
  const app = useAppBackend();
  const defaults = modelDefaults("BacktestRequest");
  const list = useCall("strategy_list", EVERY);
  const calendar = useCall("data_calendar", {});
  const draft = readPageDraft();
  const gap = chosen === "__draft" ? draftGap(draft) : null;
  const active = activeOf(list.data);
  const archivedIn = archivedOf(list.data).find((s) => s.id === chosen);
  const unreadableIn = unreadableOf(list.data).find((u) => u.id === chosen);
  const [start, setStart] = useState("");
  const [end, setEnd] = useState("");
  const [cash, setCash] = useState(String(defaults.cash ?? ""));
  // The default is an index the data may have no quotes of (the user's own files): none then.
  const [picked, setPicked] = useState<string | null>(null);
  const { missing, waiting } = useIndexQuotes();
  // Not known yet whether the default one has quotes.
  const unsure = picked === null && waiting;
  const usual = typeof defaults.benchmark === "string" ? defaults.benchmark : "";
  const benchmark = picked ?? (missing?.includes(usual) ? "" : usual);
  const [execution, setExecution] = useState<ExecutionSpec>({ ...(defaults.execution as ExecutionSpec) });
  const [data] = useState<DataSpec>({ ...(defaults.data as DataSpec) });
  const [adv, setAdv] = useState(false);
  const [several, setSeveral] = useState(false);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const box = useRef<HTMLElement>(null);
  const go = useRef<HTMLButtonElement>(null);
  // Opened from the strategy page: bring the form into view with the start button focused (once, on opening).
  const opened = useRef(use);
  useEffect(() => {
    if (!opened.current) return;
    box.current?.scrollIntoView({ block: "start" });
    go.current?.focus({ preventScroll: true });
  }, []);
  const first = calendar.data?.first ?? "";
  const last = calendar.data?.last ?? "";
  const from = start || first;
  const to = end || last;
  // The backend ends with the data by itself; a start before them it refuses, so it is asked from their first day on.
  const outside =
    !first || !last || from > to
      ? ""
      : from > last || to < first
        ? `本地数据是 ${first} 至 ${last}，选的日期里一天也没有。`
        : [from < first && `本地数据从 ${first} 开始，回测也从这一天开始。`, to > last && `本地数据到 ${last}，回测也到这一天为止。`].filter(Boolean).join("");
  // A run of a saved strategy shows that one's name; the Python version keeps no other.
  const named = app && draft ? { name: draftRunName(draft.name) } : {};
  const subject = chosen === "__draft" ? (draft && !gap ? { strategy: draft.spec, ...named } : null) : chosen ? { saved: { id: chosen } } : null;
  // 1,000,000 is as good as 1000000.
  const money = cash.trim() ? Number(cash.replace(/[,，\s]/g, "")) : Number.NaN;
  const paid = Number.isFinite(money) && money > 0;
  const request: BacktestRequest | null = subject && from && to && paid ? { ...subject, start: from < first && first <= to ? first : from, end: to, cash: money, execution, data, benchmark: benchmark || null, save: true } : null;
  const command = commandOf("backtest", request);
  const ex = <K extends keyof ExecutionSpec>(k: K, v: ExecutionSpec[K]) => setExecution({ ...execution, [k]: v });
  // A number field as typed: "0." stays while typing (Number("0.") is 0, which rewrote the field), and an emptied
  // field means the default again.
  const exNum = (k: "commission_rate" | "min_commission" | "slippage_bps") => (v: number | null) => ex(k, v ?? (defaults.execution as ExecutionSpec)[k]);
  return (
    <section ref={box} className="card new-backtest" aria-label="新建回测">
      <div className="card-head">
        <h2>新建回测</h2>
      </div>
      <div className="row picks-bar">
        <label className="field">
          策略
          <select className="select" aria-label="策略" value={chosen} onChange={(e) => onChoose(e.target.value)}>
            {draft && (
              <option value="__draft">
                {DRAFT_NAME}：{draft.name}
              </option>
            )}
            {/* The strategy of the run shown (or of a link) that the list does not have, or not yet: named, or the
                selector would show another one than 开始回测 sends. */}
            {chosen && chosen !== DRAFT_KEY && !active.some((s) => s.id === chosen) && (
              <option value={chosen}>
                {archivedIn ? tx.archivedOption(archivedIn.name) : unreadableIn ? tx.unreadable.option(unreadableName(unreadableIn), byNewer(unreadableIn)) : list.data ? "（不在我的策略里）" : list.isError ? "（名字没有读出来）" : tx.app.loading}
              </option>
            )}
            {active.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          开始日
          <input className="input" type="date" aria-label="开始日" value={from} min={first || undefined} max={to || undefined} onChange={(e) => setStart(e.target.value)} />
        </label>
        <label className="field">
          结束日
          <input className="input" type="date" aria-label="结束日" value={to} min={from || undefined} max={last || undefined} onChange={(e) => setEnd(e.target.value)} />
        </label>
        <label className="field">
          初始资金（元）
          <input className="input num" inputMode="decimal" aria-label="初始资金" aria-invalid={!paid} value={cash} onChange={(e) => setCash(e.target.value)} />
        </label>
        <label className="field">
          {SETTING_NAMES.benchmark}
          <select className="select" aria-label={SETTING_NAMES.benchmark} value={benchmark} onChange={(e) => setPicked(e.target.value)}>
            <option value="">{NO_BENCHMARK}</option>
            {[...INDEX_CHOICES.filter((c): c is string => c !== null), ...(benchmark && !INDEX_CHOICES.includes(benchmark) ? [benchmark] : [])].map((c) => (
              <option key={c} value={c} disabled={missing?.includes(c)}>
                {indexName(c)}
                {missing?.includes(c) && "（没有行情）"}
              </option>
            ))}
          </select>
        </label>
        <div className="row nowrap push">
          <button
            ref={go}
            type="button"
            className="btn acc"
            disabled={!request || begin.isPending || unsure}
            onClick={() => {
              if (!request) return;
              void begin.mutateAsync({ kind: "backtest", request: { ...request } }).then(
                (j) => onStarted(j.id),
                () => undefined,
              );
            }}
          >
            开始回测
          </button>
          {sweep && (
            <button type="button" className="btn soft" aria-expanded={several} disabled={!request} onClick={() => setSeveral(!several)}>
              试几组参数
            </button>
          )}
        </div>
      </div>
      {outside && (
        <span className="small sub" role="note" aria-label="数据的日期">
          {outside}
        </span>
      )}
      {!paid && (
        <span className="small warn-text" role="note" aria-label="初始资金不对">
          初始资金要填一个大于 0 的数，例如 1000000。
        </span>
      )}
      {gap ? (
        <span className="row small" role="note" aria-label="为什么不能回测">
          <span className="warn-text">
            <b>{gap.title}</b>：{gap.text}
          </span>
          <a className="b" href={gap.fix}>
            去策略页 ›
          </a>
        </span>
      ) : (
        chosen === "__draft" && <span className="small warn-text">未保存的改动也会用于这次回测。</span>
      )}
      <span className="small sub">
        默认用全部数据（{first || "—"} 至 {last || "—"}）。决策日收盘后选股，下一交易日按{execution.price === "close" ? "收盘价" : "开盘价"}成交；涨跌停、停牌、不足一手的订单不成交。
        <button type="button" className="link small inline-btn" aria-expanded={adv} onClick={() => setAdv(!adv)}>
          高级 {adv ? "▾" : "▸"}
        </button>
      </span>
      {adv && (
        <div className="row">
          <label className="field">
            {SETTING_NAMES.price}
            <Choice label={SETTING_NAMES.price} value={execution.price ?? "open"} names={PRICE_NAMES} onChange={(v) => ex("price", v)} />
          </label>
          <label className="field">
            {SETTING_NAMES.commission_rate}
            <NumInput value={execution.commission_rate ?? null} onValue={exNum("commission_rate")} />
          </label>
          <label className="field">
            {SETTING_NAMES.min_commission}
            <NumInput value={execution.min_commission ?? null} onValue={exNum("min_commission")} />
          </label>
          <label className="field">
            {SETTING_NAMES.slippage_bps}
            <NumInput value={execution.slippage_bps ?? null} onValue={exNum("slippage_bps")} />
          </label>
          <label className="field">
            {SETTING_NAMES.delisting}
            <Choice label={SETTING_NAMES.delisting} value={execution.delisting ?? "auto"} names={t.runs.delistingModes} onChange={(v) => ex("delisting", v)} />
          </label>
        </div>
      )}
      {sweep && several && (
        <SweepForm
          key={chosen}
          request={unsure ? null : request}
          id={chosen === DRAFT_KEY ? (draft?.id ?? null) : chosen}
          use={chosen === DRAFT_KEY ? "draft" : chosen}
          name={chosen === DRAFT_KEY ? (draft?.name ?? DRAFT_NAME) : (active.find((s) => s.id === chosen)?.name ?? archivedIn?.name ?? "")}
          busy={sweep.busy}
          onStarted={sweep.onStarted}
        />
      )}
      {begin.isError && <Problem error={begin.error} />}
      <ReadFailed of={[list, calendar]} />
      {ui.dev && command && (
        <div className="dev-row">
          <Command command={command} label="复制回测命令" />
        </div>
      )}
    </section>
  );
}

/** The name of the strategy a backtest job runs; draft: that one not saved is the strategy page's. */
function jobName(job: JobInfo, names: Map<string, string>, draft: boolean): string {
  const { saved, name } = job.request as { saved?: { id?: string }; name?: string | null };
  if (name && !draft) return name;
  if (saved?.id) return names.get(saved.id) ?? "已保存的策略";
  return draft ? DRAFT_NAME : UNSAVED;
}

/** The backtest job in progress (or just ended): progress, time used and cancel; when it succeeds, its result opens, or
 * its strategy's latest run when what the job answered does not read. again: the job that repeats a run's settings,
 * or runs one of the groups tried (use: of this saved strategy, which stays the chosen one). */
function Running({ started, again, use: from, names, onOpen }: { started: number | null; again: number | null; use: string | null; names: Map<string, string>; onOpen: (run: string) => void }) {
  const L = useLabels();
  const { here, mine, elsewhere } = useJobs();
  const live = current(mine.filter((j) => j.kind === "backtest"));
  // Keep following the job seen running here, so its end (cancelled, failed) stays on the card.
  const [followed, setFollowed] = useState<number | null>(null);
  useEffect(() => {
    if (live) setFollowed(live.id);
  }, [live]);
  const job = useOwnJob(live?.id ?? started ?? followed, null, here);
  const view = jobView(job);
  const since = job?.started_at ? Date.parse(job.started_at) : job?.created_at ? Date.parse(job.created_at) : null;
  const seconds = useElapsed(view.active ? since : null);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "backtest" ? { id: job.id } : null);
  const opened = useRef<number | null>(null);
  useEffect(() => {
    const out = result.data;
    if (!job || opened.current === job.id || !(result.isError || (out && "run_id" in out))) return;
    opened.current = job.id;
    const use = (job.request as { saved?: { id?: string } }).saved?.id ?? (job.id === again ? from : "draft");
    if (out && "run_id" in out && out.run_id) onOpen(out.run_id);
    location.hash = href.backtest(out && "run_id" in out ? { run: out.run_id, use } : { use });
  }, [result.data, result.isError, job, again, from, onOpen]);
  // It was started far down the page.
  const card = useRef<HTMLElement>(null);
  const seen = !!job && job.id === again;
  useEffect(() => {
    if (seen) card.current?.scrollIntoView({ block: "center" });
  }, [seen]);
  if (!job || job.kind !== "backtest") return null;
  const name = jobName(job, names, job.id !== again);
  // What it waits for: the job at work, here or in another data folder.
  const ahead = job.state === "queued" ? [...mine, ...elsewhere].find((j) => j.id !== job.id && j.state === "running") : undefined;
  if (job.state === "succeeded")
    return result.isError ? (
      <section className="card" aria-label="回测做完了">
        <Problem error={result.error} />
        <span className="small sub">{name}：下面是它最近一次的回测，其他的在回测记录里。</span>
      </section>
    ) : null;
  return (
    <section ref={card} className={`card running ${job.state}`} aria-label="正在回测">
      {view.active ? (
        <>
          <div className="row">
            <span className="b big">正在回测：{name}</span>
            <span className="small sub">
              {L.stage(job.stage, job.params)}
              {ahead && `，等“${L.name("job_kinds", ahead.kind)}”做完或停下`}
            </span>
            <span className="push small muted num">已用 {seconds} 秒</span>
            <StopJob key={job.id} job={job} label="取消" className="btn sm ghost" />
          </div>
          <div className="progress">
            <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
          </div>
        </>
      ) : job.state === "cancelled" ? (
        <span className="b">已取消：{name}。没有留下结果。</span>
      ) : (
        <div className="col tight">
          <span className="b">回测没有完成：{name}</span>
          <span className="small">{failure(L, job) || "回测没有完成"}</span>
        </div>
      )}
    </section>
  );
}
