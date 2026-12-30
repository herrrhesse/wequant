// 回测 → 运行详情: runs show, orders, anomalies, a day, rerun and the report, each a backend request. Every number and
// curve is a backend column (daily, periods, metrics); the page converts units and lays out, nothing more.
import { Stock } from "../../components/Stock";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, useState } from "react";
import { commandOf, useCall, useCallMutation, type Request, type Result } from "../../api/client";
import { useAppBackend } from "../../api/app";
import { current, newest, useJobs, useJustEnded, useOwnJob } from "../../api/jobs";
import { jobView } from "../../api/jobstate";
import type { OrderRow, PeriodRow, RunDetail } from "../../api/types.gen";
import { MarketNote } from "../../components/MarketNote";
import { Problem, ReadFailed } from "../../components/Problem";
import { Card } from "../../components/Card";
import { Command } from "../../components/Command";
import { JobBar } from "../../components/JobBar";
import { StopJob } from "../../components/StopJob";
import { cssVar, EChart, type ChartOption } from "../../components/EChart";
import { exportFile } from "../../api/files";
import { ExportTable } from "../../components/ExportTable";
import { Help } from "../../components/Help";
import { VirtualTable } from "../../components/VirtualTable";
import { hundred, type Table } from "../../table/csv";
import { useKept } from "../../kept";
import { WarningText } from "../../components/WarningText";
import { localTime, show } from "../../format";
import { useRunningSeconds } from "../../hooks";
import { t } from "../../i18n";
import { lb, useLabels } from "../../labels";
import { href } from "../../router";
import { useUi } from "../../ui";
import { sameSettings } from "../../runs/again";
import { noRerun, type NoRerun } from "../../runs/records";
import { moreMetrics } from "../../local";
import { around, metricShown, percent, rounded, shares, type MetricShown } from "../../runs/display";
import { ChainView } from "../../components/ChainView";
import { named } from "../../runs/compare";
import { AnomalyTable, failure } from "./shared";
import { stepName } from "../strategy/Preview";
import { st } from "../strategy/text";
import { useScopes } from "../../components/IndexSeg";

type RerunResult = Result<"runs_rerun">;

const r = t.runs;
const pct = (v: number | null | undefined) => (typeof v === "number" ? percent(v) : t.common.none);
const yuan = (v: number | null | undefined) => (typeof v === "number" ? v.toLocaleString("zh-CN", { maximumFractionDigits: 2 }) : t.common.none);

/** The warning of a record without the rates of its day: said where they would be, for developers only, not among the
 * run's warnings, as it changes nothing in the result. */
export const FEES_UNKNOWN = "fees_unknown";

/** The figures always shown; excess: the net value's lead over the benchmark at the end, which without one gives its
 * place to 年化波动. The others are folded under 其他指标, those of the first list first. */
const MAIN = ["total_return", "annual_return", "excess", "max_drawdown", "sharpe", "turnover"];
const NEXT = [
  "annual_volatility",
  "annual_return_ex_best",
  "max_drawdown_days",
  "max_drawdown_peak",
  "max_drawdown_trough",
  "max_drawdown_recovery",
  "max_days_without_new_high",
  "information_ratio",
  "tracking_error",
  "executable_order_share",
  "capacity_p95",
  "capacity_max",
  "capacity_unknown_fills",
];

export function Info({ run, command }: { run: RunDetail; command: string }) {
  const { name: scopeName } = useScopes();
  const ex = run.execution;
  const why = noRerun(run);
  const noFees = run.warnings.find((w) => w.code === FEES_UNKNOWN);
  return (
    <Card title={r.info} version={run.store_version} command={command}>
      <dl className="info-grid">
        <Item k="ID" v={<span className="mono">{run.id}</span>} />
        <Item k={r.engine} v={run.engine} />
        <Item k={r.cols.code} v={<span className="mono">{run.code_version}</span>} />
        <Item k={r.cols.store} v={`v${run.store_version}`} />
        <Item k={r.cols.range} v={`${run.start} ~ ${run.end}`} />
        <Item k={r.anchor} v={run.anchor} />
        <Item k={r.cols.created} v={localTime(run.created_at)} />
        <Item k={r.cols.rerunnable} v={why ? r.noShort[why] : r.yes} />
        <Item
          k={r.strategy}
          v={
            <>
              <span className="mono">{run.strategy_hash}</span>
              {run.saved_as.length > 0 && <span className="code-sub"> {run.saved_as.map((s) => `${s.id} v${s.n}`).join("、")}</span>}
            </>
          }
        />
        <Item k={r.cash} v={`${yuan(run.cash)} 元`} />
        <Item k={r.benchmark} v={run.benchmark ? scopeName(run.benchmark) : t.common.none} />
        <Item k={r.data} v={`${named(r.dataModes, run.data.anomalies ?? "flag")}${run.data.exclude_suspicious ? " · exclude_suspicious" : ""}`} />
      </dl>
      <details className="sources">
        <summary>{r.strategyView}</summary>
        <pre className="code-pre">{JSON.stringify(run.strategy, null, 2)}</pre>
        <span className="note">
          <a className="link" href={href.strategy()}>
            {t.nav.strategy}
          </a>
        </span>
      </details>
      <h3 className="sub-h">{r.execution}</h3>
      <span className="note">{r.executionNote}</span>
      <dl className="info-grid">
        <Item k={r.exec.priceLabel} v={named(r.exec.price, ex.price ?? "open")} />
        <Item k={r.exec.commission_rate} v={String(ex.commission_rate)} />
        <Item k={r.exec.min_commission} v={String(ex.min_commission)} />
        <Item k={r.exec.slippage_bps} v={String(ex.slippage_bps)} />
        <Item k={r.exec.delisting} v={named(r.delistingModes, ex.delisting ?? "auto")} />
        <Item k={r.exec.failure_recovery} v={String(ex.failure_recovery)} />
      </dl>
      <h3 className="sub-h">{r.versions}</h3>
      <p className="note mono">
        {Object.entries(run.versions)
          .map(([k, v]) => `${k} ${v}`)
          .join(" · ")}
      </p>
      <h3 className="sub-h">{r.fees}</h3>
      {/* No rates: not that there were none, only that the record does not have them. */}
      {run.fees.length === 0 && <span className="note">{noFees ? <WarningText w={noFees} /> : t.common.none}</span>}
      <table className="tbl">
        <tbody>
          {run.fees.map((f) => (
            <tr key={f.id}>
              <td className="mono">{f.id}</td>
              <td className="num">
                {f.since} ~ {f.until ?? ""}
              </td>
              <td className="num">
                买 {f.buy_rate} · 卖 {f.sell_rate}
                {f.basis && ` · ${f.basis}`}
              </td>
              <td className="note">
                {f.exchanges?.join("、") ?? ""} {f.note ?? ""}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  );
}

function Item({ k, v }: { k: string; v: React.ReactNode }) {
  return (
    <div>
      <dt>{k}</dt>
      <dd>{v}</dd>
    </div>
  );
}

export function Kpis({ run }: { run: RunDetail }) {
  const open = moreMetrics.use();
  const main = MAIN.map((k) => (k === "excess" && !run.daily.some((d) => d.benchmark_nav !== null) ? "annual_volatility" : k));
  const has = Object.keys(run.metrics).filter((k) => !main.includes(k));
  const others = [...NEXT.filter((k) => has.includes(k)), ...has.filter((k) => !NEXT.includes(k))];
  const tile = (name: string, help: string, { text, reason }: MetricShown) => (
    <div key={name} className="stat" tabIndex={0} data-tip={[name, help].filter(Boolean).join("：")}>
      <span className="stat-l">{name}</span>
      <span className="stat-v num">{text}</span>
      {reason && <span className="stat-s">{reason}</span>}
    </div>
  );
  const of = (k: string) => {
    if (k === "excess") {
      const value = run.daily.at(-1)?.excess ?? null;
      return tile(r.excessReturn, r.excessReturnHelp, value === null ? { text: "—", reason: r.excessReturnNone } : { text: percent(value), reason: null });
    }
    const m = metricShown(run.metrics[k]);
    return tile(lb().name("metrics", k), lb().help("metrics", k), { text: m.text, reason: m.reason && lb().name("metric_reasons", m.reason) });
  };
  return (
    <Card title={r.kpi}>
      <div className="grid kpis">{main.map(of)}</div>
      <details className="sources" open={open} onToggle={(e) => e.currentTarget.open !== open && moreMetrics.write(e.currentTarget.open)}>
        <summary>{r.otherMetrics}</summary>
        <div className="grid kpis">{others.map(of)}</div>
      </details>
    </Card>
  );
}

const periodTable = (first: string, rows: PeriodRow[]): Table => ({
  head: [first, `${r.ret}（%）`, `${r.bench}（%）`, `${r.excess}（%）`, `${r.periodMdd}（%）`],
  rows: rows.map((p) => [p.period, hundred(p.return), hundred(p.benchmark_return), hundred(p.excess), hundred(p.max_drawdown)]),
});

export function Periods({ run, look, conv, name }: { run: RunDetail; look: string; conv: "cn" | "intl"; name: string }) {
  const option = useMemo<ChartOption>(() => {
    const months = run.periods.month;
    // Layout only: "2024-03" is placed at row 2024, column 03.
    const years = [...new Set(months.map((m) => m.period.slice(0, 4)))];
    const up = cssVar("--red");
    const down = cssVar("--green");
    const ink = cssVar("--sub");
    const values = months.map((m) => Math.abs(m.return));
    const top = Math.max(...values, 0.0001);
    return {
      animation: false,
      grid: { left: 50, right: 70, top: 10, bottom: 30 },
      tooltip: { formatter: (p: { data: [number, number, number] }) => `${years[p.data[1]]}-${String(p.data[0] + 1).padStart(2, "0")} ${percent(p.data[2])}` },
      xAxis: { type: "category", data: Array.from({ length: 12 }, (_, i) => `${i + 1}月`), axisLabel: { color: ink } },
      yAxis: { type: "category", data: years, axisLabel: { color: ink } },
      // The legend sits right of the grid, clear of the month axis.
      visualMap: { min: -top, max: top, calculable: false, orient: "vertical", right: 0, top: "middle", itemHeight: 100, textStyle: { color: ink }, inRange: { color: conv === "cn" ? [down, cssVar("--card"), up] : [up, cssVar("--card"), down] }, formatter: (v: number) => percent(v, 0) },
      series: [
        {
          type: "heatmap",
          data: months.map((m) => [Number(m.period.slice(5, 7)) - 1, years.indexOf(m.period.slice(0, 4)), m.return]),
          label: { show: true, color: cssVar("--ink"), fontSize: 10, formatter: (p: { data: [number, number, number] }) => rounded(p.data[2]) },
        },
      ],
    };
  }, [run.periods.month, look, conv]);
  return (
    <Card title={r.periods}>
      <div className="row2">
        <div>
          <div className="card-head">
            <h3 className="sub-h">{r.year}</h3>
            <ExportTable name={[name, "年度收益", run.start, run.end]} table={() => periodTable(r.year, run.periods.year)} />
          </div>
          <table className="tbl">
            <thead>
              <tr>
                <th>{r.year}</th>
                <th className="r">{r.ret}</th>
                <th className="r">{r.bench}</th>
                <th className="r">{r.excess}</th>
                <th className="r">{r.periodMdd}</th>
              </tr>
            </thead>
            <tbody>
              {run.periods.year.map((y) => (
                <tr key={y.period}>
                  <td className="num">{y.period}</td>
                  <td className="r num">{pct(y.return)}</td>
                  <td className="r num">{pct(y.benchmark_return)}</td>
                  <td className="r num">{pct(y.excess)}</td>
                  <td className="r num">{pct(y.max_drawdown)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div>
          <div className="card-head">
            <h3 className="sub-h">{r.monthHeat}</h3>
            <ExportTable name={[name, "月度收益", run.start, run.end]} table={() => periodTable("月份", run.periods.month)} />
          </div>
          <EChart option={option} height={Math.max(160, 40 * new Set(run.periods.month.map((m) => m.period.slice(0, 4))).size + 70)} look={`${look}/${conv}`} label={r.monthHeat} />
        </div>
      </div>
    </Card>
  );
}

/** Why an order was placed (labels.order_causes) and, when it did not fill, why not. */
function orderWhy(o: OrderRow): string {
  const cause = lb().cause(o.cause, o.cause_params);
  const miss = o.reason ? `${o.status === "partial" ? "没有全部成交" : "没成交"}：${lb().name("order_reasons", o.reason)}` : "";
  return [cause, miss].filter(Boolean).join("；");
}

type OrderFilter = { status: "all" | "rejected"; reason: string };

/** Rows per page of runs orders (its limit is at most 500). */
const ORDERS_PAGE = 500;

export function Orders({ run, name }: { run: RunDetail; name: string }) {
  const counts = run.orders;
  const [filter, setFilter] = useKept<OrderFilter>("orders", { status: "all", reason: "" });
  const [offset, setOffset] = useKept("orders/offset", 0);
  const request: Request<"runs_orders"> = { id: run.id, status: filter.status === "rejected" ? "rejected" : null, limit: ORDERS_PAGE, offset };
  const page = useCall("runs_orders", request, { placeholderData: (prev) => prev });
  const failed = page.isError && !page.data;
  const total = page.data?.total ?? 0;
  // Selection only: the page's backend rows with that reason (runs orders filters by status, not by reason).
  const rows = useMemo(() => (page.data?.rows ?? []).filter((o) => !filter.reason || o.reason === filter.reason), [page.data, filter.reason]);
  const columns = useMemo<ColumnDef<OrderRow, unknown>[]>(
    () => [
      { header: r.ocols.date, accessorKey: "date", meta: { className: "num" } },
      {
        header: r.ocols.code,
        id: "code",
        // The row opens the stock page too; the link is what the keyboard reaches.
        cell: (c) => <Stock code={c.row.original.code} name={c.row.original.name} to={href.stock(c.row.original.code, { date: c.row.original.date, run: run.id, from: "run" })} />,
      },
      { header: r.ocols.side, id: "side", cell: (c) => named(r.sides, c.row.original.side) },
      { header: r.ocols.status, id: "status", cell: (c) => <span className={c.row.original.status === "rejected" ? "badge warn" : "badge"}>{lb().name("order_statuses", c.row.original.status)}</span> },
      { header: () => <>{r.ocols.requested} <Help text={r.requestedHelp} /></>, id: "requested", meta: { className: "r num" }, cell: (c) => (c.row.original.requested === null ? r.wholeHolding : c.row.original.requested.toLocaleString("zh-CN")) },
      { header: r.ocols.shares, id: "shares", meta: { className: "r num" }, cell: (c) => c.row.original.shares.toLocaleString("zh-CN") },
      { header: r.ocols.price, id: "price", meta: { className: "r num" }, cell: (c) => yuan(c.row.original.price) },
      { header: r.ocols.value, id: "value", meta: { className: "r num" }, cell: (c) => yuan(c.row.original.value) },
      {
        header: r.ocols.fees,
        id: "fees",
        meta: { className: "r num" },
        cell: (c) => {
          const o = c.row.original;
          return <span title={`佣金 ${o.commission} · 印花税 ${o.stamp_tax} · 过户费 ${o.transfer_fee} · 滑点 ${o.slippage}`}>{`${o.commission} / ${o.stamp_tax} / ${o.transfer_fee} / ${o.slippage}`}</span>;
        },
      },
      { header: r.ocols.reason, id: "reason", cell: (c) => orderWhy(c.row.original) },
    ],
    [],
  );
  return (
    <Card title={r.orders} command={commandOf("runs_orders", request)}>
      <p className="lead">{r.ordersCounts(counts.total, counts.filled, counts.partial, counts.rejected)}</p>
      <p className="note">
        {r.rejectedBy}：
        {Object.entries(counts.rejected_by_reason)
          .map(([k, n]) => `${lb().name("order_reasons", k)} ${show(n)}`)
          .join(" · ") || t.common.none}
      </p>
      <p className="note">
        {r.forced}：
        {Object.entries(counts.forced)
          .map(([k, n]) => `${lb().name("order_reasons", k)} ${show(n)}`)
          .join(" · ") || r.noForced}
      </p>
      <div className="filters">
        <div className="seg" role="group" aria-label={r.ordersFilter}>
          {(["all", "rejected"] as const).map((s) => (
            <button
              key={s}
              type="button"
              aria-pressed={filter.status === s}
              onClick={() => {
                setFilter({ ...filter, status: s });
                setOffset(0);
              }}
            >
              {s === "all" ? r.allOrders : r.rejectedOnly}
            </button>
          ))}
        </div>
        <label className="field">
          <select
            value={filter.reason}
            onChange={(e) => {
              // A rejection reason is only found among the rejected orders: ask for those alone (fewer pages).
              const reason = e.target.value;
              setFilter({ status: reason in counts.rejected_by_reason ? "rejected" : filter.status, reason });
              setOffset(0);
            }}
            aria-label={r.ocols.reason}
            className="select"
          >
            <option value="">{r.reasonAll}</option>
            {[...Object.keys(counts.rejected_by_reason), ...Object.keys(counts.forced)].map((k) => (
              <option key={k} value={k}>
                {lb().name("order_reasons", k)}
              </option>
            ))}
          </select>
        </label>
        <ExportTable
          name={[name, filter.reason ? `订单（${lb().name("order_reasons", filter.reason)}）` : filter.status === "rejected" ? "没成交的订单" : "订单", run.start, run.end]}
          write={(file) => exportFile("runs_table_export", { id: run.id, table: "orders", status: request.status, reason: (filter.reason || null) as Request<"runs_table_export">["reason"] }, file)}
        />
      </div>
      {page.error && <Problem error={page.error} />}
      {/* A page that did not read shows none of its own, only the way back to the one before. */}
      {!(failed && offset === 0) && (
        <div className="cond-row">
          <span className="note" aria-label={r.ordersPager}>
            {!page.data
              ? !failed && t.app.loading
              : filter.reason
                ? r.ordersPageReason(offset + 1, Math.min(offset + ORDERS_PAGE, total), total, rows.length, lb().name("order_reasons", filter.reason), counts.rejected_by_reason[filter.reason] ?? counts.forced[filter.reason] ?? 0)
                : r.ordersPage(offset + 1, Math.min(offset + ORDERS_PAGE, total), total)}
          </span>
          <button type="button" className="cmd" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - ORDERS_PAGE))}>
            {r.prevPage}
          </button>
          <button type="button" className="cmd" disabled={!page.data || offset + ORDERS_PAGE >= total} onClick={() => setOffset(offset + ORDERS_PAGE)}>
            {r.nextPage}
          </button>
        </div>
      )}
      {!failed && (
        <div className={page.isPlaceholderData ? "pending" : undefined}>
          <VirtualTable
            rows={rows}
            columns={columns}
            rowKey={(o, i) => `${o.date}/${o.code}/${o.side}/${i}`}
            onRow={(o) => (location.hash = href.stock(o.code, { date: o.date, run: run.id, from: "run" }))}
            height={420}
            label={r.orders}
            keep={`${filter.status}/${filter.reason}/${offset}`}
          />
        </div>
      )}
    </Card>
  );
}

export function Delisted({ run }: { run: RunDetail }) {
  const approx = run.warnings.some((w) => w.code === "delisting_approximate");
  return (
    <Card title={r.delisted}>
      {approx && <p className="approx-note">{r.delistedApprox}</p>}
      {run.delisted.length === 0 ? (
        <span className="note">{r.delistedNone}</span>
      ) : (
        <table className="tbl">
          <thead>
            <tr>
              <th>{r.dcols.date}</th>
              <th>{r.dcols.code}</th>
              <th>{r.dcols.treatment}</th>
              <th className="r">{r.dcols.shares}</th>
              <th className="r">{r.dcols.value}</th>
              <th className="r">{r.dcols.cash}</th>
            </tr>
          </thead>
          <tbody>
            {run.delisted.map((d) => (
              <tr key={`${d.date}/${d.code}`} className={approx ? "approx-row" : undefined}>
                <td className="num">
                  {d.date}
                  {approx && <span className="badge approx">{t.data.delistings.approximate}</span>}
                </td>
                <td>{d.code}</td>
                <td>{lb().name("delisting_treatments", d.treatment)}</td>
                <td className="r num" title={String(d.shares)}>{shares(d.shares).text}</td>
                <td className="r num">{yuan(d.value)}</td>
                <td className="r num">{yuan(d.cash)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}

export function Anomalies({ run }: { run: RunDetail }) {
  const a = run.anomalies;
  const request: Request<"runs_anomalies"> = { id: run.id, limit: 500 };
  const page = useCall("runs_anomalies", a ? request : null);
  const rows = page.data?.rows ?? a?.sample ?? [];
  return (
    <Card title={r.anomalies} command={a ? commandOf("runs_anomalies", request) : undefined}>
      <span className="note">{r.anomaliesNote}</span>
      {a ? (
        <>
          <div className="grid">
            {(["error", "suspicious", "notice"] as const).map((lv) => (
              <div key={lv} className={`stat level-${lv}`}>
                <span className="stat-l">{lb().name("anomaly_levels", lv)}</span>
                <span className="stat-v num">{a.levels[lv]}</span>
              </div>
            ))}
          </div>
          <p className="note">
            {r.anomalySummary(a.codes, a.cells, a.decisions, a.fills)} ·{" "}
            {Object.entries(a.kinds)
              .map(([k, n]) => `${lb().name("issue_kinds", k)} ${n}`)
              .join(" · ")}
          </p>
          <AnomalyTable rows={rows} />
          {page.data && <span className="note">{r.ordersShown(page.data.rows.length, page.data.total)}</span>}
          {page.isPending && <span className="note">{t.app.loading}</span>}
          {page.isError && <span className="small warn-text">{r.anomaliesPart(rows.length)}</span>}
          <ReadFailed of={[page]} />
        </>
      ) : (
        <span className="note">{r.anomaliesNone}</span>
      )}
    </Card>
  );
}

/** What a stock to be sold did not pass: the record has a code for an item of the pool and for the weight formula. */
function failedAt(kind: string, step: string): string {
  if (kind === "universe") return stepName(step, "pool", lb().name);
  return step === "formula" ? st.trade.formulaLabel : step;
}

export function Day({ run, day, onPick }: { run: RunDetail; day: string | null; onPick: (d: string) => void }) {
  const { dev } = useUi();
  const id = run.id;
  const shown = day;
  // A day that is not one of the run's is said here, with its neighbours, and never asked for.
  const days = useMemo(() => run.daily.map((d) => d.date), [run.daily]);
  const near = shown ? around(days, shown) : null;
  const request: Request<"runs_day"> | null = shown && near?.traded ? { id, date: shown } : null;
  const q = useCall("runs_day", request);
  // The stock whose judgment chain is open. It stays chosen from day to day, and is asked for on the days that decided
  // on it only: the backend has no chain for another.
  const [explained, setExplained] = useState<string | null>(null);
  const first = run.daily[0]?.date;
  const last = run.daily[run.daily.length - 1]?.date;
  return (
    <section className="card" aria-label={r.day} data-testid="day">
      <div className="card-head">
        <h2>{`${r.day}${shown ? ` · ${shown}` : ""}`}</h2>
        {/* The command behind the card, in developer mode only (as Card shows it). */}
        <div className="card-meta">{dev && request && <Command command={commandOf("runs_day", request)} />}</div>
      </div>
      <div className="cond-row">
        <span className="note">{r.dayPick}</span>
        <input type="date" aria-label={r.day} value={shown ?? ""} min={first} max={last} onChange={(e) => e.target.value && onPick(e.target.value)} />
      </div>
      {q.error && <Problem error={q.error} />}
      {!shown && <span className="note">{r.dayHint}</span>}
      {near && !near.traded && (
        <div className="cond-row" role="note" aria-label={r.offDay}>
          <span className="note">{r.offDay}</span>
          {near.before && (
            <button type="button" className="cmd" onClick={() => onPick(near.before!)}>
              {r.dayBefore(near.before)}
            </button>
          )}
          {near.after && (
            <button type="button" className="cmd" onClick={() => onPick(near.after!)}>
              {r.dayAfter(near.after)}
            </button>
          )}
        </div>
      )}
      {q.data && (
        <>
          <span className="note">
            {r.dayEquity(yuan(q.data.equity), yuan(q.data.cash))}
            {!q.data.decision_day && ` · ${r.dayNotDecision}`}
          </span>
          <MarketNote of={q.data} />
          <div className="row2">
            <div>
              <h3 className="sub-h">{r.dayPositions}</h3>
              <span className="note">{r.sharesNote}</span>
              <table className="tbl">
                <thead>
                  <tr>
                    <th>{r.pcols.code}</th>
                    <th className="r">{r.pcols.shares}</th>
                    <th className="r">{r.pcols.value}</th>
                    <th className="r">{r.pcols.weight}</th>
                  </tr>
                </thead>
                <tbody>
                  {q.data.positions.map((p) => {
                    const s = shares(p.shares);
                    return (
                      <tr key={p.code}>
                        <td>
                          <a className="link" href={href.stock(p.code, { date: shown, run: id, from: "day" })}>
                            <Stock code={p.code} name={p.name} />
                          </a>
                        </td>
                        <td className="r num" title={s.title}>
                          {s.text}
                        </td>
                        <td className="r num">{yuan(p.value)}</td>
                        <td className="r num">{pct(p.weight)}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {q.data.decision_day && (
              <div>
                <h3 className="sub-h">{r.dayDecisions}</h3>
                <span className="note">{r.explainHint}</span>
                <span className="note">{r.scoreNone}</span>
                <table className="tbl">
                  <thead>
                    <tr>
                      <th>{r.dcols2.code}</th>
                      <th>{r.dcols2.role}</th>
                      <th className="r">{r.dcols2.rank}</th>
                      <th className="r">{r.dcols2.score}</th>
                      <th className="r">{r.dcols2.weight}</th>
                      <th>{r.dcols2.held}</th>
                      <th>{r.dcols2.action}</th>
                      <th>{r.dcols2.sell}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {q.data.decisions.map((d) => (
                      <tr key={d.code} className="clickable" aria-selected={explained === d.code || undefined} onClick={() => setExplained(d.code)}>
                        <td>
                          <Stock code={d.code} name={d.name} to={href.stock(d.code, { date: shown, run: id, from: "day" })} />
                        </td>
                        <td>{d.role === "none" ? (d.rank === null ? r.notScored : r.notPicked) : lb().name("funnel_kinds", d.role === "target" ? "targets" : "backups")}</td>
                        <td className="r num">{d.rank ?? "—"}</td>
                        <td className="r num">{d.score === null ? "—" : d.score.toFixed(3)}</td>
                        <td className="r num">{pct(d.weight)}</td>
                        <td>{d.held ? r.yes : ""}</td>
                        <td>{named(r.actions, d.action)}</td>
                        <td>
                          {d.sell_reason &&
                            `${lb().name("sell_kinds", d.sell_reason.kind)}${d.sell_reason.step ? ` · ${failedAt(d.sell_reason.kind, d.sell_reason.step)}` : ""}${d.sell_reason.rank !== null ? ` · ${d.sell_reason.rank}/${d.sell_reason.limit ?? ""}` : ""}`}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
          <h3 className="sub-h">{r.dayOrders}</h3>
          {q.data.orders.length ? (
            <table className="tbl">
              <thead>
                <tr>
                  <th>{r.ocols.code}</th>
                  <th>{r.ocols.side}</th>
                  <th>{r.ocols.status}</th>
                  <th className="r">{r.ocols.requested}</th>
                  <th className="r">{r.ocols.shares}</th>
                  <th className="r">{r.ocols.price}</th>
                  <th className="r">{r.ocols.value}</th>
                  <th>{r.ocols.reason}</th>
                </tr>
              </thead>
              <tbody>
                {q.data.orders.map((o, i) => (
                  <tr key={`${o.code}/${o.side}/${i}`}>
                    <td><Stock code={o.code} name={o.name} to={href.stock(o.code, { date: shown, run: id, from: "day" })} /></td>
                    <td>{named(r.sides, o.side)}</td>
                    <td>{lb().name("order_statuses", o.status)}</td>
                    <td className="r num">{o.requested === null ? r.wholeHolding : o.requested.toLocaleString("zh-CN")}</td>
                    <td className="r num">{o.shares.toLocaleString("zh-CN")}</td>
                    <td className="r num">{yuan(o.price)}</td>
                    <td className="r num">{yuan(o.value)}</td>
                    <td>{orderWhy(o)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <span className="note">{t.common.none}</span>
          )}
          {explained && q.data.decisions.some((d) => d.code === explained) && <RunExplain key={explained} id={id} date={shown!} code={explained} />}
        </>
      )}
    </section>
  );
}

function RunExplain({ id, date, code }: { id: string; date: string; code: string }) {
  const request: Request<"explain"> = { run: id, code, date };
  const q = useCall("explain", request);
  return (
    <div className="card inset">
      <h3 className="sub-h">
        {r.explain} · {code}
      </h3>
      {q.error ? <Problem error={q.error} /> : q.data ? <ChainView e={q.data} /> : <span className="note">{t.app.loading}</span>}
    </div>
  );
}

/** 重跑核对, or, for a run that cannot be, why, and a new run with the same settings; onStarted: its job. */
export function Rerun({ run, onStarted }: { run: RunDetail; onStarted: (job: number) => void }) {
  const why = noRerun(run);
  const app = useAppBackend();
  if (why) return <Again run={run} why={why} onStarted={onStarted} />;
  return app === null ? null : app ? <Check id={run.id} /> : <CheckAtOnce id={run.id} />;
}

function Again({ run, why, onStarted }: { run: RunDetail; why: NoRerun; onStarted: (job: number) => void }) {
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const start = () =>
    void begin.mutateAsync({ kind: "backtest", request: { ...sameSettings(run) } }).then(
      (job) => onStarted(job.id),
      () => undefined, // said below
    );
  return (
    <Card title={r.rerun}>
      <span className="note">{r.noRerun[why]}</span>
      <div className="cond-row">
        <button type="button" className="cmd" disabled={begin.isPending} onClick={start}>
          {r.againButton}
        </button>
      </div>
      {begin.isError && <Problem error={begin.error} />}
    </Card>
  );
}

/** The check as a job, which goes on while the user is elsewhere: it is found again in the list while it runs, and once it
 * has ended until WeQuant is closed. */
function Check({ id }: { id: string }) {
  const L = useLabels();
  const { here, mine } = useJobs();
  const justEnded = useJustEnded();
  const begin = useCallMutation("jobs_start", ["jobs_list"]);
  const own = mine.filter((j) => j.kind === "runs_rerun" && j.request.id === id);
  const found = current(own) ?? newest(own.filter(justEnded), "runs_rerun");
  const job = useOwnJob(begin.data ?? null, found?.id ?? null, here);
  const active = jobView(job).active;
  const result = useCall("jobs_result", job?.state === "succeeded" ? { id: job.id } : null);
  return (
    <Card title={r.rerun} command={commandOf("runs_rerun", { id })}>
      <span className="note">{r.rerunNote}</span>
      {job && active ? (
        <JobBar job={job} label={r.rerunning}>
          <StopJob key={job.id} job={job} label="取消" className="btn sm soft" />
        </JobBar>
      ) : (
        <div className="cond-row">
          <button type="button" className="cmd" disabled={begin.isPending} onClick={() => begin.mutate({ kind: "runs_rerun", request: { id } })}>
            {r.rerunButton}
          </button>
        </div>
      )}
      {begin.isError && <Problem error={begin.error} />}
      {!begin.isError && job?.state === "cancelled" && <span className="small sub">{L.stage(job.stage, job.params)}</span>}
      {!begin.isError && job?.state === "failed" && <span className="small">{r.rerunFailed(failure(L, job))}</span>}
      {!begin.isError && result.isError && <Problem error={result.error} />}
      {!begin.isError && result.data && <Compared result={result.data as unknown as RerunResult} />}
    </Card>
  );
}

/** The Python version's: the operation itself, which answers once the run is computed. */
function CheckAtOnce({ id }: { id: string }) {
  const rerun = useCallMutation("runs_rerun");
  const seconds = useRunningSeconds(rerun.isPending);
  return (
    <Card title={r.rerun} command={commandOf("runs_rerun", { id })}>
      <span className="note">{r.rerunNote}</span>
      <div className="cond-row">
        <button type="button" className="cmd" disabled={rerun.isPending} onClick={() => rerun.mutate({ id })}>
          {rerun.isPending ? r.rerunningFor(seconds) : r.rerunButton}
        </button>
      </div>
      {rerun.error && <Problem error={rerun.error} />}
      {rerun.data && <Compared result={rerun.data} />}
    </Card>
  );
}

function Compared({ result }: { result: RerunResult }) {
  const ui = useUi();
  return (
    <div data-testid="rerun">
      <p className={result.identical ? "lead" : "approx-note"}>{result.identical ? r.identical : r.different(Object.keys(result.differences).length)}</p>
      {/* The backend's details are technical English: developer mode only. */}
      {ui.dev &&
        Object.entries(result.differences).map(([file, what]) => (
          <div key={file} className="note mono">
            {file}: {what}
          </div>
        ))}
      {ui.dev &&
        result.notes.map((n) => (
          <div key={n} className="note mono">
            {n}
          </div>
        ))}
    </div>
  );
}

export function Report({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const report = useCall("runs_report", open ? { id } : null);
  const text = report.data?.report ?? null;
  const copy = async () => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // clipboard unavailable: the text stays visible to copy by hand
    }
  };
  return (
    <Card title={r.report} command={commandOf("runs_report", { id })}>
      <span className="note">{r.reportNote}</span>
      <div className="cond-row">
        <button type="button" className="cmd" onClick={() => setOpen(!open)}>
          {open ? r.reportHide : r.reportShow}
        </button>
        {text && (
          <button type="button" className="cmd" onClick={copy}>
            {copied ? r.copied : r.copy}
          </button>
        )}
      </div>
      {report.error && <Problem error={report.error} />}
      {open && (text ? <pre className="code-pre report">{text}</pre> : !report.error && <span className="note">{t.app.loading}</span>)}
    </Card>
  );
}
