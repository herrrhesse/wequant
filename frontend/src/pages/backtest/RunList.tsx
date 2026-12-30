// The run records (recent first; the shown run is marked; keep, export, delete and import) and the comparison of
// 2 to 3 ticked runs (overlaid net values; for 2, the differing metrics and settings).
import { useQueryClient } from "@tanstack/react-query";
import { askAgain } from "../../api/again";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { useAppBackend } from "../../api/app";
import { useCall, useCallMutation } from "../../api/client";
import { EXPORTED, exportFile, importFile, size } from "../../api/files";
import type { Operation } from "../../api/operations.gen";
import type { RunDetail, RunRow, RunsPage, UnreadableRun } from "../../api/types.gen";
import { cssVar, EChart } from "../../components/EChart";
import { confirmed } from "../../components/confirmed";
import { ImportButton } from "../../components/FileButton";
import { indexName } from "../../components/IndexSeg";
import { join } from "../../components/paths";
import { Problem, ReadFailed } from "../../components/Problem";
import { localTime, pct, sum, tone } from "../../format";
import { t } from "../../i18n";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { recordDiff, sellDiff, settingsDiff, type DiffRow, type Words } from "../../runs/compare";
import { metricShown } from "../../runs/display";
import { olderLeft } from "../../runs/latest";
import { besideName, runName, strategyOf, type Named } from "../../runs/names";
import { deletable, noVersionName, unreadableRuns } from "../../runs/records";
import { useUi } from "../../ui";
import { RunNameForm } from "./RunNameForm";
import { RunMarks } from "./shared";

export type NameOf = (r: Named) => string;
const COLORS = ["--acc", "--ink", "--warn"];
/** The ticked runs' letters, in the order ticked: beside each ticked run, in the legend, and in the differences and the
 * summaries. */
const LETTERS = ["A", "B", "C"];
const RECENT = 5;

/** use: the strategy the page was opened with; useOf: the one that stays chosen above when a run without a saved
 * strategy is shown. */
export function RunList({ runs, selected, cmp, use, useOf, names, onTick }: { runs: RunsPage; selected: string | null; cmp: string[]; use: string | null; useOf: (r: RunRow) => string | null; names: Map<string, string>; onTick: () => void }) {
  const rows = runs.rows;
  const unreadable = unreadableRuns(runs);
  const app = useAppBackend();
  const client = useQueryClient();
  const pin = useCallMutation("runs_pin", ["runs_list", "settings_show", "storage_usage"]);
  const del = useCallMutation("runs_delete");
  const [note, setNote] = useState("");
  const [err, setErr] = useState<unknown>(null);
  const [all, setAll] = useState(false);
  const [naming, setNaming] = useState<string | null>(null);
  // The recent runs, plus the shown one when it is older.
  const shown = all ? rows : rows.filter((r, i) => i < RECENT || r.id === selected);
  const reread = (ops: Operation[]) => Promise.all(ops.map((op) => askAgain(client, { queryKey: [op] })));
  // What an action says when done can depend on its result.
  const act = async <T,>(fn: () => Promise<T>, done: string | ((result: T) => string)) => {
    setErr(null);
    setNote("");
    try {
      const result = await fn();
      setNote(typeof done === "function" ? done(result) : done);
    } catch (e) {
      setErr(e);
      // Refused, perhaps for a record that is gone or damaged since the list was read.
      void reread(["runs_list"]);
    }
  };
  // A deleted run is neither shown nor compared any more: the page has it still, as it was read.
  const remove = (id: string) =>
    act(async () => {
      await del.mutateAsync({ id });
      if (id === selected || cmp.includes(id)) location.hash = href.backtest({ run: id === selected ? null : selected, cmp: cmp.filter((x) => x !== id), use });
      await reread(["runs_list", "settings_show", "storage_usage"]);
    }, t.runs.deleted);
  const toggle = (id: string) => {
    const next = cmp.includes(id) ? cmp.filter((x) => x !== id) : [...cmp, id].slice(-3);
    if (next.includes(id)) onTick();
    location.hash = href.backtest({ run: selected, cmp: next, use });
  };
  return (
    <>
      <section className="card" aria-label="回测记录">
        <div className="card-head">
          <h2>回测记录</h2>
          <span className="small muted">勾选 2 到 3 条：叠加净值；勾选 2 条时列出差别。点了“保留”的记录不会被自动清理。</span>
          <span className="push" />
          <ImportButton
            accept=".wqrun"
            onFile={(f) =>
              void act(async () => {
                const r = await importFile("runs_import", f);
                await reread(["runs_list", "storage_usage"]);
                location.hash = href.backtest({ run: r.id });
                return r;
              }, (r) => (r.added ? t.runs.imported : t.runs.importedBefore))
            }
          >
            导入回测记录
          </ImportButton>
        </div>
        {note && (
          <span role="status" className="small ok b">
            {note}
          </span>
        )}
        {err !== null && <Problem error={err} />}
        {app && <NotCleaned />}
        {rows.length === 0 && unreadable.length === 0 && <span className="note">还没有回测过。</span>}
        {rows.length > 0 && (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr>
                  <th />
                  <th>策略</th>
                  <th>区间 · 初始资金（元）</th>
                  <th className="r">年化</th>
                  <th className="r">最大回撤</th>
                  <th className="r">夏普</th>
                  <th>数据版本</th>
                  <th>运行时间</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {shown.map((r) => (
                  <tr key={r.id} className="clickable" aria-selected={r.id === selected} onClick={() => (location.hash = href.backtest({ run: r.id, cmp, use: useOf(r) }))}>
                    <td onClick={(e) => e.stopPropagation()}>
                      <input type="checkbox" aria-label="勾选比较" checked={cmp.includes(r.id)} onChange={() => toggle(r.id)} />
                      {cmp.includes(r.id) && <span className="cmp-letter">{LETTERS[cmp.indexOf(r.id)]}</span>}
                    </td>
                    {naming === r.id ? (
                      <td onClick={(e) => e.stopPropagation()}>
                        <RunNameForm run={r} without={strategyOf(r.saved_as, names)} onDone={() => setNaming(null)} />
                      </td>
                    ) : (
                      <td className="b">
                        {runName(r, names)}
                        <RunMarks run={r} />
                        {r.id === selected && <span className="tag acc current-tag">当前显示</span>}
                        {besideName(r, names) && <div className="tiny muted">{besideName(r, names)}</div>}
                      </td>
                    )}
                    <td className="sub small">
                      {r.start} 至 {r.end} · {sum(r.cash)}
                    </td>
                    <td className={`num r b ${tone(r.annual_return)}`}>{pct(r.annual_return, 1, true)}</td>
                    <td className="num r">{pct(r.max_drawdown, 1)}</td>
                    <td className="num r">{r.sharpe === null ? "—" : r.sharpe.toFixed(2)}</td>
                    <td className="small">{r.data_version_name ?? <span className="muted">{app ? noVersionName(app) : "数据版本已清理"}</span>}</td>
                    <td className="small muted">{localTime(r.created_at)}</td>
                    <td onClick={(e) => e.stopPropagation()}>
                      <div className="run-do">
                        {app && (
                          <button type="button" className="btn sm soft" disabled={naming === r.id} onClick={() => setNaming(r.id)}>
                            改名
                          </button>
                        )}
                        <button type="button" className="btn sm soft" aria-pressed={r.pinned} onClick={() => void act(() => pin.mutateAsync({ id: r.id, pinned: !r.pinned }), r.pinned ? t.runs.unpinned : app ? t.runs.pinnedApp(r.rerunnable) : t.runs.pinned)}>
                          {r.pinned ? "已保留" : "保留"}
                        </button>
                        <button type="button" className="btn sm soft" onClick={() => void act(() => exportFile("runs_export", { id: r.id }), EXPORTED)}>
                          导出
                        </button>
                        <button
                          type="button"
                          className="btn sm ghost"
                          disabled={r.pinned}
                          title={r.pinned ? t.runs.unpinFirst : undefined}
                          onClick={async () => {
                            if (await confirmed(`删除这次回测（${runName(r, names)}，${r.start} 至 ${r.end}）？删除后不能恢复。`)) void remove(r.id);
                          }}
                        >
                          删除
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {rows.length > RECENT && (
          <button type="button" className="link small inline-btn" style={{ alignSelf: "flex-start", marginLeft: 0 }} onClick={() => setAll(!all)}>
            {all ? "只看最近 5 条" : olderLeft(runs) ? `最近 ${rows.length} 条（共 ${runs.total} 条）` : `全部 ${rows.length} 条`}
          </button>
        )}
        {unreadable.length > 0 && <UnreadableRuns files={unreadable} remove={remove} />}
      </section>
    </>
  );
}

/** Why no run is cleaned up for now, in the backend's words, where runs are kept (the desktop app's list only): its
 * settings do not say which are to stay. The folder is counted only when something is wrong with them. */
function NotCleaned() {
  const settings = useCall("settings_show", {});
  const why = useCall("storage_usage", settings.data?.problem_hints?.length ? {} : null, { staleTime: 0 }).data?.runs_kept;
  return why ? (
    <span role="note" aria-label={t.runs.notCleaned} className="small warn-text">
      {why}
    </span>
  ) : null;
}

/** The files among the records that do not open (the desktop app's list only), folded at first: each with its size and
 * name, by which the user finds it in the folder, and why, in the backend's words; a damaged one can be deleted. */
function UnreadableRuns({ files, remove }: { files: UnreadableRun[]; remove: (id: string) => Promise<void> }) {
  const home = useCall("data_status", {}).data?.home;
  return (
    <details className="unreadable small">
      <summary className="b warn-text">{t.runs.unreadable(files.length)}</summary>
      {home && (
        <p className="sub">
          {t.runs.unreadableIn}{" "}
          <span className="path" translate="no">
            {join(home, "runs")}
          </span>
        </p>
      )}
      <ul aria-label={t.runs.unreadableList}>
        {files.map((u) => {
          const id = deletable(u);
          const when = u.modified_at ? localTime(u.modified_at) : null;
          return (
            <li key={u.file}>
              <span className="b">
                {when && `${t.runs.unreadableSaved(when)} · `}
                {size(u.bytes)} ·{" "}
                <span className="path" translate="no">
                  {u.file}
                </span>
              </span>
              <span className="sub">{u.hint}</span>
              {id && (
                <button
                  type="button"
                  className="btn sm ghost"
                  onClick={async () => {
                    if (await confirmed(t.runs.unreadableDelete(when, u.file, u.hint))) void remove(id);
                  }}
                >
                  删除
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </details>
  );
}

/** ticked: whether the ids changed by a tick in the list; the comparison comes into view then, and not for a link. */
export function Compare({ ids, nameOf, ticked }: { ids: string[]; nameOf: NameOf; ticked: RefObject<boolean> }) {
  const box = useRef<HTMLElement>(null);
  const shown = ids.join();
  useEffect(() => {
    if (ticked.current) box.current?.scrollIntoView({ block: "start" });
    ticked.current = false;
  }, [shown, ticked]);
  const ui = useUi();
  const L = useLabels();
  const a = useCall("runs_show", ids[0] ? { id: ids[0] } : null);
  const b = useCall("runs_show", ids[1] ? { id: ids[1] } : null);
  const c = useCall("runs_show", ids[2] ? { id: ids[2] } : null);
  const diff = useCall("runs_diff", ids.length === 2 ? { a: ids[0]!, b: ids[1]! } : null);
  // Each run keeps its place (letter, colour) while the others are still loading; the chart's label names them too,
  // since its legend is drawn.
  // Figures alike as shown are no difference to be seen.
  const metrics = (diff.data?.metrics ?? []).map((m) => ({ name: m.name, a: metricShown({ value: m.a, unit: m.unit, reason: null }).text, b: metricShown({ value: m.b, unit: m.unit, reason: null }).text })).filter((m) => m.a !== m.b);
  const names = [a.data, b.data, c.data].map((r, i) => (r ? `${LETTERS[i]} · ${nameOf(r)} · ${localTime(r.created_at)}` : null));
  const option = useMemo(() => {
    const shown = [a.data, b.data, c.data].flatMap((r, i) => (r ? [{ r, i }] : []));
    const ink = cssVar("--muted");
    const line = cssVar("--line");
    const dates = [...new Set(shown.flatMap(({ r }) => r.daily.map((d) => d.date)))].sort();
    return {
      animation: false,
      grid: { left: 50, right: 20, top: 28, bottom: 28 },
      legend: { top: 0, textStyle: { color: ink } },
      tooltip: { trigger: "axis" },
      xAxis: { type: "category", data: dates, axisLabel: { color: ink }, axisLine: { lineStyle: { color: line } } },
      yAxis: { type: "value", scale: true, axisLabel: { color: ink }, splitLine: { lineStyle: { color: line } } },
      series: shown.map(({ r, i }) => {
        const by = new Map(r.daily.map((d) => [d.date, d.nav]));
        const color = cssVar(COLORS[i]!);
        return { name: names[i], type: "line", data: dates.map((d) => by.get(d) ?? null), showSymbol: false, lineStyle: { width: 1.6, color }, itemStyle: { color } };
      }),
    };
    // look: re-read the theme colours.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [a.data, b.data, c.data, ui.look]);
  return (
    <section ref={box} className="card" aria-label="比较">
      <div className="card-head">
        <h2>比较 {ids.length} 次回测</h2>
      </div>
      <EChart option={option} height={240} look={ui.look} label={`叠加净值：${names.filter(Boolean).join("；")}`} />
      <ReadFailed of={[a, b, c, diff]} />
      {ids.length === 2 && diff.data && (
        <div className="col">
          {a.data && b.data && <Differences a={a.data} b={b.data} />}
          {metrics.length > 0 ? (
            <>
              <span className="small b">不同的指标</span>
              <table className="tbl">
                <thead>
                  <tr>
                    <th>指标</th>
                    <th className="r">A</th>
                    <th className="r">B</th>
                  </tr>
                </thead>
                <tbody>
                  {metrics.map((m) => (
                    <tr key={m.name}>
                      <td>{L.name("metrics", m.name)}</td>
                      <td className="r num">{m.a}</td>
                      <td className="r num">{m.b}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          ) : (
            <span className="small">两次的指标都一样</span>
          )}
          {ui.dev && diff.data.inputs.length > 0 && <pre className="code-pre">{diff.data.inputs.join("\n")}</pre>}
        </div>
      )}
    </section>
  );
}

/** What else two runs differ in, their inputs: the settings with the data and the rules, and for two strategies the backend's sentences and the
 * sell rules (which the sentences leave out), each listing only what differs; alike, said so. */
function Differences({ a, b }: { a: RunDetail; b: RunDetail }) {
  const L = useLabels();
  const words: Words = { of: L.name, index: indexName };
  const app = useAppBackend();
  const settings = [...settingsDiff(a, b, words), ...recordDiff(a, b, app)];
  const strategies = a.strategy_hash !== b.strategy_hash;
  const sell = strategies ? sellDiff(a.strategy.sell, b.strategy.sell, words) : [];
  if (!settings.length && !strategies) return <span className="small">两次的设置和策略都一样</span>;
  return (
    <>
      {settings.length > 0 && <DiffTable title="设置不同" rows={settings} />}
      {strategies && <CompareSummaries a={a} b={b} sellDiffers={sell.length > 0} />}
      {sell.length > 0 && <DiffTable title="卖出规则不同" rows={sell} />}
    </>
  );
}

function DiffTable({ title, rows }: { title: string; rows: DiffRow[] }) {
  return (
    <section className="col" aria-label={title}>
      <span className="small b">{title}</span>
      <table className="tbl">
        <thead>
          <tr>
            <th>项目</th>
            <th>A</th>
            <th>B</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.name}>
              <td>{row.name}</td>
              <td>{row.a}</td>
              <td>{row.b}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** The backend's sentence for each strategy, when they say different things; alike, they are left out when the sell
 * rules show the difference, and kept otherwise (the difference is then somewhere the sentences do not cover). */
function CompareSummaries({ a, b, sellDiffers }: { a: RunDetail; b: RunDetail; sellDiffers: boolean }) {
  const sa = useCall("strategy_summary", { strategy: a.strategy });
  const sb = useCall("strategy_summary", { strategy: b.strategy });
  if (sa.isError || sb.isError) return <ReadFailed of={[sa, sb]} />;
  if (!sa.data || !sb.data || (sa.data.text === sb.data.text && sellDiffers)) return null;
  return (
    <section className="col tight small" aria-label="策略不同">
      <span className="b">策略不同</span>
      {sa.data.text === sb.data.text ? (
        <span>两个策略的说明读起来一样，不同的是说明里没写的地方，比如公式里的数字。</span>
      ) : (
        <>
          <span>A：{sa.data.text}</span>
          <span>B：{sb.data.text}</span>
        </>
      )}
    </section>
  );
}
