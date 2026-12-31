import { useCallback, useMemo, useState } from "react";
import { useAppBackend } from "../../api/app";
import { BAR_FIELDS, commandOf, MA_WINDOWS, useCall, type PriceMode, type Request } from "../../api/client";
import { ApiError } from "../../api/http";
import type { Bars, EvalResult, IssueRow, Row } from "../../api/types.gen";
import { Card } from "../../components/Card";
import { Command } from "../../components/Command";
import { KChart, MA_COLORS } from "../../components/KChart";
import { Problem, ReadFailed } from "../../components/Problem";
import { show } from "../../format";
import { t } from "../../i18n";
import { href, type Route } from "../../router";
import { StatusBar } from "../../components/StatusBar";
import { Seg } from "../../components/Seg";
import { lb } from "../../labels";
import { useUi } from "../../ui";
import { dateWindow } from "./range";

const RANGES: [string, string][] = [
  ["0.25", "3 个月"],
  ["0.5", "半年"],
  ["1", "1 年"],
  ["3", "3 年"],
  ["all", "全部"],
];

type StockRoute = Extract<Route, { page: "stock" }>;

/** The range last chosen, kept while the page stays open (another stock opens with it), never saved. */
let lastRange = "1";


/** The stock page: daily K-line in raw or back-adjusted prices, backend moving averages, limits, halts, ST, issues,
 * and optionally a run's orders of this code. The range is the chosen span around the focus day, or up to the last trading day. */
export function StockPage({ route }: { route: StockRoute }) {
  const { look } = useUi();
  const [range, setRangeState] = useState(lastRange);
  const setRange = (r: string) => {
    lastRange = r;
    setRangeState(r);
  };
  const status = useCall("data_status", {});
  const calendar = useCall("data_calendar", {});
  const last = status.data?.last_trade_date ?? null;
  const asked = last ? dateWindow(range === "all" ? null : Number(range) * 12, last, calendar.data?.first ?? null, route.date) : null;
  const end = asked?.end ?? null;
  const start = asked?.start ?? null;
  const [mode, setMode] = useState<PriceMode>("raw");
  const barsReq: Request<"data_bars"> | null = end ? { codes: [route.code], start, end, fields: [...BAR_FIELDS] } : null;
  const bars = useCall("data_bars", barsReq);
  const field = mode === "raw" ? "close" : "adj_close";
  const maReqs = MA_WINDOWS.map((n): Request<"expr_eval"> | null => (end ? { form: JSON.stringify(["MA", field, n]), codes: [route.code], start, end } : null));
  const ma0 = useCall("expr_eval", maReqs[0]!);
  const ma1 = useCall("expr_eval", maReqs[1]!);
  const ma2 = useCall("expr_eval", maReqs[2]!);
  const ma3 = useCall("expr_eval", maReqs[3]!);
  const issuesReq: Request<"data_issues"> | null = end ? { codes: [route.code], start, end, limit: 500 } : null;
  const issues = useCall("data_issues", issuesReq);
  const ordersReq: Request<"runs_orders"> | null = route.run ? { id: route.run, code: route.code, limit: 500 } : null;
  const orders = useCall("runs_orders", ordersReq);
  const mas = [ma0, ma1, ma2, ma3];
  // The K-line shows as soon as its bars are read; the moving averages join it together once all four are answered
  // (one redraw), those read drawn and a failure said in the chart's card; the issues fill their own card.
  const maSettled = mas.every((m) => m.data || m.isError);
  const ma = useMemo(
    () => (maSettled ? mas.flatMap((m, i) => (m.data ? [{ n: MA_WINDOWS[i] ?? 0, result: m.data }] : [])) : []),
    // Unchanged until all four are answered: the chart is not redrawn for each one.
    maSettled ? [true, ma0.data, ma1.data, ma2.data, ma3.data] : [false, undefined, undefined, undefined, undefined],
  );
  const maFailed = mas.find((m) => m.isError)?.error ?? null;
  const noIssues = useMemo(() => [], []);

  // What the page itself needs: the data status and the bars. A failure of either is said instead of the view.
  const error = [status, bars].find((q) => q.isError)?.error ?? null;
  const missing = error instanceof ApiError && error.status === 404;
  return (
    <main className="page">
      <StatusBar />
      {/* No range to choose without the stock's bars. */}
      {!error && (
        <div className="row">
          <Seg label="区间" value={range} options={RANGES} onChange={setRange} />
          <span className="small muted">滚轮缩放 · 拖动平移</span>
        </div>
      )}
      {route.from && (
        <span className="note">
          {t.stock.fromNames[route.from] && <>{t.stock.from(t.stock.fromNames[route.from]!)} · </>}
          <a className="link" href="#" onClick={(e) => (e.preventDefault(), history.back())}>
            {t.stock.back}
          </a>
        </span>
      )}
      {error ? (
        <Card title={route.code}>
          {missing ? (
            <p className="problem">
              {t.stock.notFound(route.code)}{" "}
              <a className="link" href={href.dataExtend()}>
                {t.stock.widen}
              </a>
            </p>
          ) : (
            <Problem error={error} />
          )}
        </Card>
      ) : !bars.data ? (
        <p className="note">{t.app.loading}</p>
      ) : bars.data.rows.length === 0 ? (
        <Card title={route.code}>
          <span className="note">{t.stock.noBars}</span>
        </Card>
      ) : (
        <StockView
          code={route.code}
          bars={bars.data}
          barsCmd={commandOf("data_bars", barsReq)}
          ma={ma}
          maPending={!maSettled}
          maFailed={maFailed}
          maCmds={maReqs.map((r) => commandOf("expr_eval", r))}
          issues={issues.data?.rows ?? noIssues}
          issuesRead={issues}
          issuesCmd={commandOf("data_issues", issuesReq)}
          issuesVersion={issues.data?.data_version}
          trades={orders.data?.rows ?? []}
          orders={orders}
          run={route.run}
          mode={mode}
          setMode={setMode}
          focus={route.date}
          early={end !== null && last !== null && end < last}
          look={look}
        />
      )}
    </main>
  );
}


const STATUS: Record<Row["status"], string> = {
  traded: t.stock.day.traded,
  suspended: t.stock.day.suspended,
  missing: t.stock.day.missing,
  not_listed: t.stock.day.notListed,
};

interface ViewProps {
  code: string;
  bars: Bars;
  barsCmd: string;
  ma: { n: number; result: EvalResult }[];
  /** The moving averages are still being read; maFailed: the first of them that failed. */
  maPending: boolean;
  maFailed: unknown;
  maCmds: string[];
  issues: IssueRow[];
  issuesRead: { isPending: boolean; isError: boolean; error: unknown };
  issuesCmd: string;
  issuesVersion: number | undefined;
  trades: { date: string; side: "buy" | "sell"; status: string }[];
  /** The run's orders of this code, as read: their count is said only once read, and a failure instead of it. */
  orders: { isError: boolean; error: unknown; isSuccess: boolean };
  run: string | null;
  mode: PriceMode;
  setMode: (m: PriceMode) => void;
  focus: string | null;
  /** The range ends before the last trading day (a focus day long ago): its last bar is not the latest. */
  early: boolean;
  look: string;
}

function StockView({ code, bars, barsCmd, ma, maPending, maFailed, maCmds, issues, issuesRead, issuesCmd, issuesVersion, trades, orders, run, mode, setMode, focus, early, look }: ViewProps) {
  const { dev } = useUi();
  const app = useAppBackend();
  const rows = bars.rows;
  const focusIndex = focus ? rows.findIndex((r) => r.date === focus) : -1;
  const [hovered, setHovered] = useState(focusIndex >= 0 ? focusIndex : rows.length - 1);
  const [renderMs, setRenderMs] = useState<{ chart: number; page: number } | null>(null);
  const version = bars.data_version;
  const last = rows[rows.length - 1];
  const day = rows[Math.min(Math.max(hovered, 0), rows.length - 1)];
  const onRendered = useCallback((ms: number) => setRenderMs({ chart: Math.round(ms), page: Math.round(performance.now()) }), []);
  const onIssue = useCallback((date: string) => (location.hash = href.data(code, date)), [code]);
  const suspended = rows.some((r) => r.status === "suspended");
  const limitUnknown = rows.some((r) => r.status === "traded" && r.values.limit_known === 0);
  const stDays = rows.some((r) => r.values.st === 1);
  const stUnknown = rows.some((r) => r.status === "traded" && r.values.st_known === 0);
  const data = { code };

  return (
    <div className="col stock-view" data-render-ms={renderMs?.chart} data-page-ms={renderMs?.page}>
      <div className="card-head">
        <h1 className="stock-title">
          {bars.names?.[code] ? (
            <>
              {bars.names[code]} <span className="stock-code">{code}</span>
            </>
          ) : (
            code
          )}
        </h1>
        {last && <span className="note">{(early ? t.stock.rangeEnd : t.stock.latest)(last.date)} · {t.stock.day.close} {show(last.values.close)} · {STATUS[last.status]}</span>}
        {/* The desktop app's: it only leads there, with this stock filled in. */}
        {app && (
          <a className="link small push" href={href.dataRepair(code)}>
            {t.stock.wrong}
          </a>
        )}
      </div>
      <div className="row2 stock-row">
        <Card
          title={t.stock.chart}
          version={version}
          command={barsCmd}
          extra={
            <div className="seg" role="group" aria-label={t.stock.chart}>
              {(["raw", "adj"] as const).map((k) => (
                <button key={k} type="button" aria-pressed={mode === k} onClick={() => setMode(k)}>
                  {t.stock[k]}
                </button>
              ))}
            </div>
          }
        >
          <ul className="notes">
            <li>{t.stock.fillNote}</li>
            <li>{mode === "raw" ? t.stock.rawMaNote : t.stock.maSource}</li>
            {suspended && <li>{t.stock.suspendedDays}</li>}
            {limitUnknown && <li>{t.stock.limitUnknown}</li>}
            {stDays && <li>{t.stock.stMarked}</li>}
            {stUnknown && <li>{t.stock.stUnknown}</li>}
          </ul>
          {maPending && <span className="note">{t.stock.maLoading}</span>}
          {maFailed !== null && <Problem error={maFailed} />}
          {day && <Legend day={day} ma={ma} />}
          <KChart
            rows={rows}
            mode={mode}
            ma={ma}
            issues={issues}
            focus={focusIndex >= 0 ? focus : null}
            look={look}
            onHover={setHovered}
            onIssue={onIssue}
            onRendered={onRendered}
            trades={trades}
          />
          {run && <ReadFailed of={[orders]} />}
          {run && orders.isSuccess && <span className="note">{t.stock.runTrades(trades.length)}</span>}
          {/* A note on what the backend does not give yet: developer mode only. */}
          {dev && <span className="note">{t.stock.exNote}</span>}
          {/* The commands behind the moving averages: developer mode only, like every card's own. */}
          {dev && maCmds.some(Boolean) && (
            <details className="sources">
              <summary>{t.stock.sources}</summary>
              {maCmds.map((c) => (
                <Command key={c} command={c} />
              ))}
            </details>
          )}
        </Card>
        <div className="side">
          {day && <DayPanel row={day} version={version} />}
          <Card title={t.stock.issues} version={issuesVersion} command={issuesCmd}>
            {issuesRead.isPending && <span className="note">{t.stock.issuesLoading}</span>}
            <ReadFailed of={[issuesRead]} />
            {!issuesRead.isPending && !issuesRead.isError && issues.length === 0 && <span className="note">{t.stock.noIssues}</span>}
            {issues.map((is) => (
              <div key={`${is.table}/${is.date}/${is.kind}`} className="issue-item">
                <span className="num">{is.date}</span>
                <span>{lb().of("issue_kinds", is.kind)}</span>
                <span className="muted">{lb().of("issue_actions", is.action)}</span>
                <a className="link" href={href.data(data.code, is.date)}>
                  {t.stock.issueGoto}
                </a>
              </div>
            ))}
          </Card>
        </div>
      </div>
    </div>
  );
}

function DayPanel({ row, version }: { row: Row; version: number }) {
  const v = row.values;
  const d = t.stock.day;
  const price = (x: number | null | undefined) => (typeof x === "number" ? t.stock.yuan(x.toFixed(2)) : t.common.none);
  const flag = (x: number | null | undefined, known: number | null | undefined, unknown: string) =>
    known === 0 ? unknown : x === 1 ? d.yes : x === 0 ? d.no : t.common.none;
  const limit =
    row.status !== "traded"
      ? t.common.none
      : v.limit_known === 0
        ? d.limitUnknown
        : v.limit_up === 1
          ? t.stock.mark.up + (v.limit_locked === 1 ? `（${t.stock.mark.locked}）` : "")
          : v.limit_down === 1
            ? t.stock.mark.down + (v.limit_locked === 1 ? `（${t.stock.mark.locked}）` : "")
            : d.limitNone;
  const items: [string, string][] = [
    [d.date, row.date],
    [d.status, STATUS[row.status]],
    [d.open, price(v.open)],
    [d.high, price(v.high)],
    [d.low, price(v.low)],
    [d.close, price(v.close)],
    [d.adjOpen, show(v.adj_open)],
    [d.adjHigh, show(v.adj_high)],
    [d.adjLow, show(v.adj_low)],
    [d.adjClose, show(v.adj_close)],
    // Shares, exactly as the backend gives them: seed volumes are not whole lots of 100.
    [d.volume, typeof v.volume === "number" ? d.shares(show(v.volume)) : t.common.none],
    [d.amount, typeof v.amount === "number" ? t.stock.yuan(show(v.amount)) : t.common.none],
    [d.factor, show(v.factor)],
    [d.limitUpPrice, price(v.limit_up_price)],
    [d.limitDownPrice, price(v.limit_down_price)],
    [d.limit, limit],
    [d.st, row.status === "traded" ? flag(v.st, v.st_known, d.stUnknown) : t.common.none],
  ];
  return (
    <Card title={d.title} version={version}>
      <span className="note">{d.hint}</span>
      <dl className="day">
        {items.map(([k, val]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd className="num">{val}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

/** The hovered day's backend values: each moving average and the volume; "—" where the backend has none. */
function Legend({ day, ma }: { day: Row; ma: { n: number; result: EvalResult }[] }) {
  const value = (result: EvalResult) => result.rows.find((r) => r.date === day.date)?.values.value;
  const fmt = (v: number | null | undefined) => (typeof v === "number" ? v.toFixed(2) : t.common.none);
  return (
    <div className="legend">
      <span className="num">{t.stock.legendDay(day.date)}</span>
      {ma.map(({ n, result }, i) => (
        <span key={n} style={{ color: MA_COLORS[i % MA_COLORS.length] }}>
          MA{n} <span className="num">{fmt(value(result))}</span>
        </span>
      ))}
      <span>
        {t.stock.legendVolume} <span className="num">{show(day.values.volume)}</span>
      </span>
    </div>
  );
}
