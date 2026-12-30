// 回测 → 试几组参数: one or two numbers of the chosen strategy, a few values each, every combination backtested by one job
// (the App's backtest_sweep). The table compares the groups; the page neither ranks them for the user nor calls one the
// best. No record is kept: the result is here until WeQuant is closed or others are tried, and a group worth keeping is
// backtested by itself or put into the strategy's draft, never saved over the strategy.
import { useEffect, useMemo, useState } from "react";
import { useCall, useCallMutation, type Request } from "../../api/client";
import { current, useJobs, useOwnJob } from "../../api/jobs";
import { jobView } from "../../api/jobstate";
import type { BacktestRequest, MetricOut, StrategySpec, SweepResult, SweepRow, Warning } from "../../api/types.gen";
import { ExportTable } from "../../components/ExportTable";
import { NumInput } from "../../components/NumInput";
import { Problem } from "../../components/Problem";
import { StopJob } from "../../components/StopJob";
import { WarningText } from "../../components/WarningText";
import { pct, tone } from "../../format";
import { useElapsed } from "../../hooks";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { metricShown } from "../../runs/display";
import { draftRunName, groupRunName } from "../../runs/names";
import { draftOf, hasChanges, writePageDraft } from "../../strategy/pageDraft";
import { groupWords, isNow, lineOf, MOST_GROUPS, range, readValues, renamed, shared, valueText, variables, within, type Variable } from "../../strategy/vary";
import { hundred, type Table } from "../../table/csv";
import { errorWords, failure } from "./shared";

/** The groups tried last, by the job that tries them, with what its request does not say. */
export interface Tried {
  job: number;
  /** The strategy as it was then: the saved one it is (null: a new one), its name, whether it is written as code. */
  id: string | null;
  name: string;
  code: boolean;
  /** As the backtest page chooses it: its id, or the draft; null: not known. */
  use: string | null;
  /** Its numbers then; null: known from the request alone. */
  spec: StrategySpec | null;
}

let last: Tried | null = null;

/** The groups tried last: also after the page was left, and one found at work that this window did not start. */
export function useTried(): [Tried | null, (tried: Tried | null) => void, boolean] {
  const [tried, set] = useState(last);
  const { here, mine } = useJobs();
  const live = current(mine.filter((j) => j.kind === "backtest_sweep"));
  const own = useOwnJob(tried?.job ?? null, null, here);
  const put = (next: Tried | null) => set((last = next));
  useEffect(() => {
    if (live && live.id !== last?.job && !jobView(own).active) put({ job: live.id, id: null, name: "", code: false, use: null, spec: null });
  }, [live, own]);
  return [tried, put, jobView(live ?? own).active];
}

type Choice = { key: string; text: string };

/** Choosing the numbers and their values. request: the backtest the form above would run. */
export function SweepForm({ request, id, use, name, busy, onStarted }: { request: BacktestRequest | null; id: string | null; use: string; name: string; busy: boolean; onStarted: (tried: Tried) => void }) {
  const saved = useCall("strategy_show", request?.saved ? { id: request.saved.id } : null);
  const spec = request?.strategy ?? saved.data?.strategy ?? null;
  const inside = useCall("strategy_numbers", spec ? { strategy: spec } : null);
  const vars = useMemo(() => (spec ? variables(spec, request?.execution, inside.data?.numbers) : []), [spec, request?.execution, inside.data]);
  const of = (key: string) => vars.find((v) => v.key === key);
  const start = (v: Variable | undefined): Choice => ({ key: v?.key ?? "", text: v ? valueText(v.now) : "" });
  const [chosen, setChosen] = useState<Choice[]>([]);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  if (!spec) return saved.isError ? <Problem error={saved.error} /> : null;
  // Another strategy may not have the number that was chosen: then its first one.
  const picks = (chosen.length > 0 ? chosen : [start(vars[0])]).map((c, i) => (of(c.key) ? c : start(vars[i])));
  const set = (i: number, c: Choice) => setChosen(picks.map((x, j) => (j === i ? c : x)));
  const read = picks.map((c) => readValues(c.text, of(c.key)!));
  const groups = read.reduce((n, r) => n * r.values.length, 1);
  const wrong = read.some((r) => r.wrong);
  const go = () => {
    const { save: _, saved: __, name: ___, ...rest } = request!;
    const vary = picks.map((c, i) => {
      const v = of(c.key)!;
      return { at: v.at, values: read[i]!.values.map((x) => (x === null ? null : v.toBackend(x))), ...(v.found && { now: v.found.value }) };
    });
    const asked = { ...rest, strategy: spec, vary } as unknown as Request<"backtest_sweep">;
    begin.mutateAsync({ kind: "backtest_sweep", request: { ...asked } }).then(
      (j) => onStarted({ job: j.id, id, use, name, code: saved.data?.mode === "code", spec }),
      () => undefined,
    );
  };
  return (
    <div className="sweep-form" role="group" aria-label="试几组参数">
      <span className="small sub">选一两个数字，各填几个值，每种搭配都用上面的日期、资金和设置回测一遍，放在一张表里比较。策略不会被改动。</span>
      {picks.map((c, i) => (
        <Values key={i} label={i === 0 ? "第一个数字" : "第二个数字"} vars={vars.filter((v) => v.key === c.key || !picks.some((p) => p.key === v.key))} of={of(c.key)!} text={c.text} wrong={read[i]!.wrong} onPick={(key) => set(i, start(of(key)))} onText={(text) => set(i, { ...c, text })} onDrop={i === 1 ? () => setChosen([picks[0]!]) : undefined} />
      ))}
      <div className="row">
        {picks.length === 1 && vars.length > 1 && (
          <button type="button" className="btn sm soft" onClick={() => setChosen([picks[0]!, start(vars.find((v) => v.key !== picks[0]!.key))])}>
            ＋ 再加一个数字
          </button>
        )}
        <span className={`push small ${groups > MOST_GROUPS ? "warn-text" : "sub"}`} role="status">
          {wrong ? "" : groups > MOST_GROUPS ? `一共 ${groups} 组，一次最多 ${MOST_GROUPS} 组，请少填几个值` : `一共 ${groups} 组`}
        </span>
        <button type="button" className="btn acc" disabled={!request || wrong || groups > MOST_GROUPS || busy || begin.isPending} title={busy ? "正在试的那几组做完以后再试" : undefined} onClick={go}>
          开始试
        </button>
      </div>
      {inside.isError && <Problem error={inside.error} />}
      {begin.isError && <Problem error={begin.error} />}
    </div>
  );
}

interface ValuesProps {
  label: string;
  vars: Variable[];
  of: Variable;
  text: string;
  wrong: string | null;
  onPick: (key: string) => void;
  onText: (text: string) => void;
  onDrop?: () => void;
}

function Values({ label, vars, of, text, wrong, onPick, onText, onDrop }: ValuesProps) {
  const [[from, to, step], setRange] = useState<(number | null)[]>([null, null, null]);
  const filled = range(from ?? null, to ?? null, step ?? null);
  const box = (i: number, name: string, value: number | null | undefined) => (
    <label className="row tight">
      {name}
      <NumInput aria-label={`${label}${name}`} style={{ width: 60 }} value={value ?? null} onValue={(v) => setRange(([a, b, c]) => [a!, b!, c!].map((x, j) => (j === i ? v : x)))} />
    </label>
  );
  const options = (used: boolean) => vars.filter((v) => v.used === used).map((v) => (
      <option key={v.key} value={v.key}>
        {v.name}
        {within(v) && `：${lineOf(within(v)!)}`}
      </option>
    ));
  return (
    <div className="sweep-values">
      <div className="row">
        <select className="select" aria-label={label} value={of.key} onChange={(e) => onPick(e.target.value)}>
          <optgroup label="这个策略在用的">{options(true)}</optgroup>
          <optgroup label="现在没有设的">{options(false)}</optgroup>
        </select>
        <input className="input grow" aria-label={`${label}的值`} aria-invalid={!!wrong} value={text} placeholder={of.optional ? "例如 5, 10, 20, 不设" : "例如 5, 10, 20"} onChange={(e) => onText(e.target.value)} />
        {onDrop && (
          <button type="button" className="btn sm ghost" onClick={onDrop}>
            去掉
          </button>
        )}
      </div>
      <div className="row small sub">
        <span>
          <Within of={of} />
          {of.now === null ? "现在没有设。" : `现在是 ${of.now}。`}
          {wrong && <span className="warn-text">{wrong}。</span>}
          {of.optional && !wrong && "可以写“不设”。"}
        </span>
        <span className="row tight push">
          {box(0, "从", from)}
          {box(1, "到", to)}
          {box(2, "每隔", step)}
          <button type="button" className="btn sm soft" disabled={!filled} onClick={() => onText(filled)}>
            填上
          </button>
        </span>
      </div>
    </div>
  );
}

/** The formula a number stands in, the number marked. */
function Within({ of }: { of: Variable }) {
  const n = within(of);
  return n && (
    <span className="sweep-within">
      {n.before}
      <b>{n.written}</b>
      {n.after}
    </span>
  );
}

/** The job at work, then what it found. onRun: the backtest started from a group. */
export function SweepCard({ tried, onClose, onRun }: { tried: Tried; onClose: () => void; onRun: (job: number, use: string | null) => void }) {
  const L = useLabels();
  const { here, mine, elsewhere } = useJobs();
  const job = useOwnJob(tried.job, null, here);
  const view = jobView(job);
  const since = job?.started_at ?? job?.created_at;
  const seconds = useElapsed(view.active && since ? Date.parse(since) : null);
  const result = useCall("jobs_result", job?.state === "succeeded" && job.kind === "backtest_sweep" ? { id: job.id } : null);
  if (!job || job.kind !== "backtest_sweep") return null;
  const title = `试几组参数${tried.name ? `：${tried.name}` : ""}`;
  const ahead = job.state === "queued" ? [...mine, ...elsewhere].find((j) => j.id !== job.id && j.state === "running") : undefined;
  const close = (
    <button type="button" className="btn sm ghost push" onClick={onClose}>
      关掉
    </button>
  );
  if (view.active)
    return (
      <section className="card running" aria-label="试几组参数的进度">
        <div className="row">
          <span className="b big">{title}</span>
          <span className="small sub">
            {L.stage(job.stage, job.params)}
            {ahead && `，等“${L.name("job_kinds", ahead.kind)}”做完或停下`}
          </span>
          <span className="push small muted num">已用 {seconds} 秒</span>
          <StopJob job={job} label="取消" className="btn sm ghost" />
        </div>
        <div className="progress">
          <span style={{ width: `${Math.round(job.fraction * 100)}%` }} />
        </div>
      </section>
    );
  if (job.state !== "succeeded" || result.isError)
    return (
      <section className={`card running ${job.state}`} aria-label="试几组参数的进度">
        <div className="row">
          <span className="b">{job.state === "cancelled" ? `已取消：${title}。没有留下结果。` : `${title}：没有完成`}</span>
          {close}
        </div>
        {job.state === "failed" && <span className="small">{failure(L, job)}</span>}
        {result.isError && <Problem error={result.error} />}
      </section>
    );
  const found = result.data as SweepResult | undefined;
  return (
    <section className="card" aria-label="试几组参数的结果">
      <div className="card-head">
        <h2>{title}</h2>
        {found && (
          <span className="small muted">
            {found.start} 至 {found.end} · {found.rows.length} 组
          </span>
        )}
        {close}
      </div>
      {found && <Groups found={found} asked={job.request as unknown as Request<"backtest_sweep">} tried={tried} onRun={onRun} />}
    </section>
  );
}

const METRICS = ["total_return", "annual_return", "max_drawdown", "sharpe", "turnover"] as const;

const num = (m: MetricOut | undefined): number | null => (typeof m?.value === "number" ? m.value : null);
/** Before the numbers: a group without one stands last, whichever way they are sorted. */
const order = (a: number | null, b: number | null, down: boolean) => (a === null || b === null ? Number(a === null) - Number(b === null) : down ? b - a : a - b);

function Groups({ found, asked, tried, onRun }: { found: SweepResult; asked: Request<"backtest_sweep">; tried: Tried; onRun: (job: number, use: string | null) => void }) {
  const L = useLabels();
  const base = (tried.spec ?? asked.strategy ?? {}) as StrategySpec;
  const inside = useCall("strategy_numbers", { strategy: base });
  const vars = useMemo(() => {
    const all = variables(base, asked.execution as BacktestRequest["execution"], inside.data?.numbers);
    return found.vary.map((v) => all.find((x) => x.at.join() === v.at.join())!);
  }, [found, base, asked.execution, inside.data]);
  const [sort, setSort] = useState<{ by: string; down: boolean } | null>(null);
  const [yearly, setYearly] = useState(false);
  const [ask, setAsk] = useState<SweepRow | null>(null);
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  // Being read, or numbers of another version of the page.
  if (vars.some((v) => !v)) return inside.isError ? <Problem error={inside.error} /> : null;
  const years = [...new Set(found.rows.flatMap((r) => r.yearly.map((y) => y.period)))].sort();
  const shown = (r: SweepRow, i: number) => (r.values[i] === null ? null : vars[i]!.toShown(r.values[i]!));
  const ofYear = (r: SweepRow, year: string) => r.yearly.find((y) => y.period === year)?.return ?? null;
  const by = (r: SweepRow): number | null => (!sort ? null : sort.by.startsWith("v") ? shown(r, Number(sort.by.slice(1))) : /^\d/.test(sort.by) ? ofYear(r, sort.by) : num(r.metrics?.[sort.by]));
  const rows = sort ? [...found.rows].sort((a, b) => order(by(a), by(b), sort.down)) : found.rows;
  const head = (key: string, text: string) => (
    <button type="button" className="sort" aria-pressed={sort?.by === key} title={`按${text}排序`} onClick={() => setSort({ by: key, down: sort?.by === key ? !sort.down : !key.startsWith("v") })}>
      {text}
      {sort?.by === key && (sort.down ? " ↓" : " ↑")}
    </button>
  );
  const everywhere = shared(found.rows.filter((r) => r.metrics).map((r) => r.warnings));
  const own = (r: SweepRow) => r.warnings.filter((w) => !everywhere.some((x) => x.w.code === w.code));
  const specOf = (r: SweepRow) => renamed(r.request!.strategy!, base, vars, vars.map((_, i) => shown(r, i)));
  // The draft holds the strategy; a cost of the backtest is no part of it.
  const drafts = found.vary.some((v) => v.at[0] === "strategy");
  /** A run of the numbers of now is one of the strategy as it is, named as from the form: a saved one's shows its name. */
  const nameOf = (r: SweepRow) => (isNow(r.values, vars) ? (tried.use === "draft" ? draftRunName(tried.name) : null) : groupRunName(tried.name, groupWords(vars, vars.map((_, i) => shown(r, i)), specOf(r))));
  const run = (r: SweepRow) =>
    begin.mutateAsync({ kind: "backtest", request: { ...r.request!, strategy: specOf(r), save: true, name: nameOf(r) } as Request<"jobs_start">["request"] }).then(
      (j) => onRun(j.id, tried.use),
      () => undefined,
    );
  const put = (r: SweepRow) => {
    const spec = specOf(r);
    writePageDraft({ id: tried.id, name: tried.name, spec, dirty: true, ...(tried.code ? { code: `${JSON.stringify(spec, null, 2)}\n` } : {}) });
    location.hash = tried.id ? href.strategy(tried.id) : href.draftStrategy();
  };
  const toDraft = (r: SweepRow) => {
    const there = draftOf(tried.id);
    // Unsaved changes other than those the groups were tried on would be lost.
    if (there && hasChanges(there) && JSON.stringify(there.spec) !== JSON.stringify(base)) setAsk(r);
    else put(r);
  };
  const table = (): Table => ({
    head: [...vars.map((v) => (within(v) ? `${v.name}：${lineOf(within(v)!)}` : v.name)), ...METRICS.map((k) => `${L.name("metrics", k)}${k === "sharpe" ? "" : "（%）"}`), ...years.map((y) => `${y}（%）`), "说明"],
    rows: rows.map((r) => [
      ...vars.map((_, i) => valueText(shown(r, i))),
      ...METRICS.map((k) => (k === "sharpe" ? num(r.metrics?.[k]) : hundred(num(r.metrics?.[k])))),
      ...years.map((y) => hundred(ofYear(r, y))),
      r.error ? errorWords(L, r.error) : isNow(r.values, vars) ? "现在的参数" : "",
    ]),
  });
  return (
    <>
      <span className="small warn-text" role="note" aria-label="怎么看">
        在过去的数据上，几组里最好的那组常常只是碰巧。先看相邻的几个值结果是不是差不多，再看每年是不是都行。
      </span>
      {everywhere.map(({ w, same }) => (
        <span key={w.code} className="small sub">
          {same ? <WarningText w={w} /> : `${L.warningName(w.code)}：每组的数字不一样，单独回测时列出。`}
        </span>
      ))}
      <div className="filters">
        <div className="seg" role="group" aria-label="看什么">
          {[false, true].map((of) => (
            <button key={String(of)} type="button" aria-pressed={yearly === of} onClick={() => (setYearly(of), setSort(null))}>
              {of ? "每年的收益" : "整段的指标"}
            </button>
          ))}
        </div>
        <span className="small muted">结果没有存下来，关掉 WeQuant 就没有了。</span>
        <ExportTable name={[tried.name, "试几组参数", found.start, found.end]} table={table} />
      </div>
      {begin.isError && <Problem error={begin.error} />}
      {ask && (
        <div className="row warnbox" role="group" aria-label="换掉草稿">
          <span className="small">策略页上，这个策略有没保存的改动，放进去会换掉它们。</span>
          <button type="button" className="btn sm" onClick={() => put(ask)}>
            换掉
          </button>
          <button type="button" className="btn sm ghost" onClick={() => setAsk(null)}>
            不换
          </button>
        </div>
      )}
      <div className="tbl-wrap" style={{ maxHeight: "none" }}>
        <table className="tbl" aria-label="每组的结果">
          <thead>
            <tr>
              {vars.map((v, i) => (
                <th key={v.key}>
                  {head(`v${i}`, v.name)}
                  <Within of={v} />
                </th>
              ))}
              {(yearly ? years : METRICS).map((k) => (
                <th key={k} className="r">
                  {head(k, yearly ? k : L.name("metrics", k))}
                </th>
              ))}
              <th />
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.values.join()} className={isNow(r.values, vars) ? "sweep-now" : undefined}>
                {vars.map((v, i) => (
                  <td key={v.key} className="num">
                    <b>{valueText(shown(r, i))}</b>
                    {i === vars.length - 1 && isNow(r.values, vars) && <span className="tag sweep-tag">现在的参数</span>}
                    {i === 0 && own(r).map((w) => <Own key={w.code} w={w} />)}
                  </td>
                ))}
                {!r.metrics ? (
                  <td colSpan={(yearly ? years : METRICS).length} className="small warn-text">
                    {r.error ? errorWords(L, r.error) : "没有跑出来"}
                  </td>
                ) : yearly ? (
                  years.map((y) => (
                    <td key={y} className={`r num ${tone(ofYear(r, y))}`}>
                      {pct(ofYear(r, y), 1, true)}
                    </td>
                  ))
                ) : (
                  METRICS.map((k) => {
                    const m = metricShown(r.metrics![k]);
                    return (
                      <td key={k} className="r num" title={m.reason ? L.name("metric_reasons", m.reason) : undefined}>
                        {m.text}
                      </td>
                    );
                  })
                )}
                <td className="r sweep-do">
                  {r.metrics && r.request && (
                    <>
                      <button type="button" className="btn sm soft" disabled={begin.isPending} title="单独回测这一组，存进回测记录" onClick={() => void run(r)}>
                        用这组参数回测
                      </button>
                      {drafts && (
                        <button type="button" className="btn sm ghost" title="把这组数字放进策略页的草稿，不会改动已保存的策略" onClick={() => toDraft(r)}>
                          放进草稿
                        </button>
                      )}
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {vars.length === 2 && <Grid found={found} vars={vars} />}
    </>
  );
}

/** What a group alone warns of, by its name; in full when pointed at. */
function Own({ w }: { w: Warning }) {
  const L = useLabels();
  return (
    <div className="tiny warn-text sweep-own" title={L.warning(w) || undefined}>
      {L.warningName(w.code) || <WarningText w={w} />}
    </div>
  );
}

/** Two numbers across and down, shaded by one figure: whether the neighbours of a good group are good too. */
function Grid({ found, vars }: { found: SweepResult; vars: Variable[] }) {
  const L = useLabels();
  const [metric, setMetric] = useState<(typeof METRICS)[number]>("annual_return");
  const [down, across] = found.vary.map((v) => v.values as (number | null)[]);
  const at = (a: number | null, b: number | null) => found.rows.find((r) => r.values[0] === a && r.values[1] === b)?.metrics?.[metric];
  const all = found.rows.map((r) => num(r.metrics?.[metric])).filter((v): v is number => v !== null);
  const [low, high] = [Math.min(...all), Math.max(...all)];
  const shade = (v: number | null) => (v === null || high === low ? undefined : { background: `color-mix(in srgb, var(--acc) ${Math.round(4 + 46 * ((v - low) / (high - low)))}%, transparent)` });
  const text = (i: number, v: number | null) => valueText(v === null ? null : vars[i]!.toShown(v));
  return (
    <div className="sweep-grid">
      <div className="row">
        <span className="b">两个数字搭配着看</span>
        <select className="select" aria-label="按哪个指标上色" value={metric} onChange={(e) => setMetric(e.target.value as typeof metric)}>
          {METRICS.map((k) => (
            <option key={k} value={k}>
              {L.name("metrics", k)}
            </option>
          ))}
        </select>
        <span className="small muted">颜色越深，数值越大</span>
      </div>
      <div className="tbl-wrap">
        <table className="tbl sweep-cells" aria-label="两个数字的搭配">
          <thead>
            <tr>
              <th>
                {vars[0]!.name} ＼ {vars[1]!.name}
              </th>
              {across!.map((b) => (
                <th key={String(b)} className="r num">
                  {text(1, b)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {down!.map((a) => (
              <tr key={String(a)}>
                <th className="num">{text(0, a)}</th>
                {across!.map((b) => (
                  <td key={String(b)} className="r num" style={shade(num(at(a, b)))}>
                    {metricShown(at(a, b)).text}
                    {isNow([a, b], vars) && <span className="tag sweep-tag">现在</span>}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
