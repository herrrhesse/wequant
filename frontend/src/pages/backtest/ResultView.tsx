// One run's results: the header, metrics and the net value chart stay on top (a picked day opens under the chart);
// the rest is in tabs so the page stays two to three screens tall: periods, holdings, orders, delistings with
// anomalies and warnings (marked when there are warnings), and run information.
import { useEffect, useMemo, useRef, useState } from "react";
import { useAppBackend } from "../../api/app";
import { commandOf, useCall } from "../../api/client";
import type { RunDetail } from "../../api/types.gen";
import { cssVar, EChart } from "../../components/EChart";
import { useScopes } from "../../components/IndexSeg";
import { Problem, ReadFailedLine } from "../../components/Problem";
import { SCOPE_WARNINGS, WarningText } from "../../components/WarningText";
import { localTime, show } from "../../format";
import { href } from "../../router";
import { tx } from "../../text";
import { noVersionName } from "../../runs/records";
import { useUi } from "../../ui";
import { besideName, runName, strategyOf } from "../../runs/names";
import { runNote, type RunNote } from "../../runs/notes";
import { hundred } from "../../table/csv";
import { exportFile } from "../../api/files";
import { ExportTable } from "../../components/ExportTable";
import { useKept } from "../../kept";
import { useLabels } from "../../labels";
import { bands, runWords } from "../../strategy/market";
import { NavChart } from "./NavChart";
import { RunNameForm } from "./RunNameForm";
import { Anomalies, Day, Delisted, FEES_UNKNOWN, Info, Kpis, Orders, Periods, Report, Rerun } from "./RunResult";
import { RunMarks, WarningList } from "./shared";
import { Trades } from "./Trades";

type Tab = "periods" | "trades" | "holdings" | "orders" | "risks" | "info";

interface Props {
  id: string;
  day: string | null;
  /** The saved strategies' names. */
  names: Map<string, string>;
  /** It was just made, out of sight: it comes into view once it is read, and says so with onBrought. */
  bring: boolean;
  onBrought: () => void;
  /** The job of a new run with this one's settings. */
  onAgain: (job: number) => void;
}

export function ResultView({ id, day, names, bring, onBrought, onAgain }: Props) {
  const ui = useUi();
  const show = useCall("runs_show", { id });
  const run = show.data;
  const saved = run?.saved_as[0];
  const now = useCall("strategy_show", saved ? { id: saved.id } : null);
  const [tab, setTab] = useKept<Tab>("tab", "periods");
  const { name: scopeName } = useScopes();
  const app = useAppBackend();
  const market = run?.market ?? null;
  const shade = useMemo(() => (run && market ? { bands: bands(run.daily.map((d) => d.date), market.periods), name: "大盘条件不满足" } : null), [run, market]);
  const [naming, setNaming] = useState(false);
  // A tab shorter than the last must not pull the page down under the mouse: as much stays as is in view.
  const panel = useRef<HTMLDivElement>(null);
  const [least, setLeast] = useState(0);
  const open = (k: Tab) => {
    const page = document.documentElement;
    setLeast(Math.max(0, panel.current!.offsetHeight - (page.scrollHeight - page.clientHeight - page.scrollTop)));
    setTab(k);
  };
  const top = useRef<HTMLElement>(null);
  const arrives = bring && !!run;
  useEffect(() => {
    if (!arrives) return;
    top.current?.scrollIntoView({ block: "start" });
    onBrought();
  }, [arrives, onBrought]);
  if (show.isError) return <Problem error={show.error} />;
  if (!run)
    return (
      <section className="card">
        <span className="note">{tx.app.loading}</span>
      </section>
    );
  const name = runName(run, names);
  const beside = besideName(run, names);
  const changed = !!now.data && now.data.strategy_hash !== run.strategy_hash;
  const pick = (d: string) => (location.hash = href.backtest({ run: id, day: d }));
  const warnings = run.warnings.filter((w) => w.code !== FEES_UNKNOWN);
  const warned = warnings.length > 0 || (run.anomalies?.cells ?? 0) > 0;
  // The benchmark line starts on the benchmark's first close, at the strategy's nav that day: the first day with a
  // benchmark value. Later than the run's first day, the note says from when; with none at all, that there is no line.
  const benchFrom = run.benchmark ? (run.daily.find((d) => d.benchmark_nav !== null)?.date ?? null) : undefined;
  const tabs: [Tab, string, boolean][] = [
    ["periods", "年度月度", false],
    // The Python version does not pair the orders into trades.
    ...(app ? ([["trades", "交易", false]] as [Tab, string, boolean][]) : []),
    ["holdings", "持仓", false],
    ["orders", "订单", false],
    ["risks", "退市与异常", warned],
    ["info", "运行信息", false],
  ];
  return (
    <>
      <section ref={top} className="card" aria-label="回测结果">
        <div className="card-head">
          <h2>
            {name}
            <RunMarks run={run} />
          </h2>
          {beside && <span className="small sub">{beside}</span>}
          {app && !naming && (
            <button type="button" className="btn sm ghost" onClick={() => setNaming(true)}>
              改名
            </button>
          )}
          <span className="small muted">
            {run.start} 至 {run.end} · 基准 {run.benchmark ? scopeName(run.benchmark) : "无"} · 数据版本 {run.data_version_name ?? noVersionName(app)} · {localTime(run.created_at)}
          </span>
          {saved && (
            <a className="link small push" href={href.strategy(saved.id)}>
              打开策略 ›
            </a>
          )}
        </div>
        {naming && <RunNameForm run={run} without={strategyOf(run.saved_as, names)} onDone={() => setNaming(false)} />}
        {changed && <span className="warnbox">这次回测之后策略改过，结果按回测时的策略。</span>}
        {/* Whether it changed is then not known. */}
        <ReadFailedLine of={[now]} what="现在保存的策略" />
        {benchFrom === null && run.daily.length > 0 && (
          <span className="warnbox" role="note" aria-label="基准线">
            {scopeName(run.benchmark!)}在回测期间没有数据，所以画不出基准线和超额。
          </span>
        )}
        {!!benchFrom && benchFrom > (run.daily[0]?.date ?? "") && (
          <span className="warnbox" role="note" aria-label="基准线">
            {scopeName(run.benchmark!)}从 {benchFrom} 起才有数据，基准线和超额从这天画起，起点对齐到当天的策略净值。
          </span>
        )}
        {/* The scope went beyond the stocks the data holds, or on an index it has no member list of: said where the result is read. */}
        {run.warnings
          .filter((w) => SCOPE_WARNINGS.has(w.code))
          .map((w, i) => (
            <span key={i} className="warnbox" role="note" aria-label="数据范围提示">
              <WarningText w={w} />
            </span>
          ))}
        <WhatHappened run={run} />
        <Kpis run={run} />
        {market && (
          <span className="small sub" role="note" aria-label="大盘条件">
            {runWords(market)}
          </span>
        )}
        <NavChart
          shade={shade}
          daily={run.daily}
          look={ui.look}
          selected={day}
          onPick={pick}
          extra={
            <ExportTable
              name={[name, "每日净值", run.start, run.end]}
              table={() => ({
                head: ["日期", "净值", "基准净值", "超额（%）", "回撤（%）", "总资产（元）", "现金（元）", "持仓数", "仓位（%）", "当天买入（元）", "当天卖出（元）"],
                rows: run.daily.map((d) => [d.date, d.nav, d.benchmark_nav, hundred(d.excess), hundred(d.drawdown), d.equity, d.cash, d.positions, hundred(d.exposure), d.bought, d.sold]),
              })}
            />
          }
        />
      </section>
      {day && <Day run={run} day={day} onPick={pick} />}
      <section className="card result-tabs" aria-label="更多结果">
        <div className="seg tabs" role="tablist" aria-label="更多结果">
          {tabs.map(([k, label, mark]) => (
            <button key={k} type="button" role="tab" aria-selected={tab === k} aria-pressed={tab === k} onClick={() => open(k)}>
              {label}
              {mark && <span className="tab-dot" role="img" aria-label="有提示" />}
            </button>
          ))}
        </div>
        <div role="tabpanel" className="col" ref={panel} style={{ minHeight: least }}>
          {tab === "periods" && <Periods run={run} look={ui.look} conv={ui.conv} name={name} />}
          {tab === "trades" && app && <Trades run={run} name={name} />}
          {tab === "holdings" && <Holdings run={run} name={name} />}
          {tab === "orders" && <Orders run={run} name={name} />}
          {tab === "risks" && (
            <>
              <section className="card inset" aria-label="提示">
                <div className="card-head">
                  <h2>提示</h2>
                </div>
                <WarningList warnings={warnings} empty="没有提示。" />
              </section>
              <Delisted run={run} />
              <Anomalies run={run} />
            </>
          )}
          {tab === "info" && (
            <>
              <Rerun run={run} onStarted={onAgain} />
              {ui.dev && <Info run={run} command={commandOf("runs_show", { id: run.id })} />}
              {ui.dev && <Report id={run.id} />}
            </>
          )}
        </div>
      </section>
    </>
  );
}

/** What runs/notes.ts found, in words. reason: an order_reasons name. */
function noteText(note: RunNote, cash: number, reason: (code: string) => string): string {
  const poor = (stocks: string) => `初始资金是 ${show(cash)} 元，分到${stocks}股票上不够买一手。`;
  switch (note.kind) {
    case "market_never":
      return "大盘条件在每个调仓日都不满足或算不出来，所以从头到尾没有买过，一直是现金。把条件放宽，或者换一段回测日期。";
    case "none_picked":
      return "这次回测从头到尾没有选出一只股票，一直是现金，所以下面的收益和回撤都是 0。去选股页看漏斗里哪一级剔除得最多，再去策略页放宽那一条。";
    case "no_orders":
      return `选出过股票，但一单也没有下，一直是现金。多半是钱太少：${poor("每只")}`;
    case "nothing_filled":
      return `下了 ${show(note.orders)} 单，一单也没有成交，一直是现金。最多的原因是“${reason(note.reason)}”。${note.reason === "lot" ? poor("每只") : ""}`;
    case "most_rejected":
      return `下了 ${show(note.orders)} 单，${show(note.rejected)} 单没有成交，最多的原因是“${reason(note.reason)}”（${show(note.count)} 单）。${note.reason === "lot" ? poor("很多") : ""}结果和策略本来的样子会差得比较多。`;
    case "late_start":
      return `${note.from} 才开始有持仓，之前 ${show(note.days)} 个交易日一直是现金，年化收益也把这段算在内。${note.market ? "这段里有大盘条件不满足或算不出来的日子。" : ""}条件或因子要用到前面一段时间的数据时，数据开头那段选不出股票；把开始日往后挪，就没有这段空档。`;
  }
}

/** Above the figures: what they do not tell by themselves. */
function WhatHappened({ run }: { run: RunDetail }) {
  const L = useLabels();
  const note = runNote(run);
  if (!note) return null;
  return (
    <span className="warnbox" role="note" aria-label="这次回测要注意">
      {noteText(note, run.cash, (code) => L.name("order_reasons", code))}
    </span>
  );
}

function Holdings({ run, name }: { run: RunDetail; name: string }) {
  const ui = useUi();
  const option = useMemo(() => {
    const ink = cssVar("--muted");
    const line = cssVar("--line");
    return {
      animation: false,
      grid: { left: 50, right: 50, top: 24, bottom: 28 },
      legend: { top: 0, textStyle: { color: ink } },
      tooltip: { trigger: "axis" },
      xAxis: { type: "category", data: run.daily.map((d) => d.date), axisLabel: { color: ink }, axisLine: { lineStyle: { color: line } } },
      yAxis: [
        { type: "value", axisLabel: { color: ink }, splitLine: { lineStyle: { color: line } } },
        { type: "value", max: 1, axisLabel: { color: ink, formatter: (v: number) => `${Math.round(v * 100)}%` }, splitLine: { show: false } },
      ],
      series: [
        { name: "持仓数", type: "bar", data: run.daily.map((d) => d.positions), itemStyle: { color: cssVar("--track") } },
        { name: "仓位", type: "line", yAxisIndex: 1, data: run.daily.map((d) => d.exposure), showSymbol: false, lineStyle: { color: cssVar("--acc") }, itemStyle: { color: cssVar("--acc") } },
      ],
    };
    // look: re-read the theme colours.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [run.daily, ui.look]);
  return (
    <section className="card" aria-label="持仓数与仓位">
      <div className="card-head">
        <h2>持仓数与仓位</h2>
        <ExportTable
          name={[name, "每日持仓", run.start, run.end]}
          title="每天收盘时持有的每只股票，存成 CSV 文件，Excel 能直接打开"
          write={(file) => exportFile("runs_table_export", { id: run.id, table: "positions" }, file)}
        />
      </div>
      <EChart option={option} height={200} look={ui.look} label="持仓数与仓位" />
    </section>
  );
}

