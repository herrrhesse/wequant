// The today page: fixed blocks top to bottom (the data status strip, followed strategies, recent backtests, data
// problems waiting for a decision, which the desktop app has none of). "自定义" on the status strip picks which blocks
// show; kept in this browser.
// Index quotes come from data index bars: the latest close, its change and the last 60 trading days.
import { Stock } from "../../components/Stock";
import { useState } from "react";
import { useAppBackend } from "../../api/app";
import { useCall } from "../../api/client";
import { QUOTED, useIndexQuotes } from "../../api/indexQuotes";
import type { ScreenRow, StrategyInfo } from "../../api/types.gen";
import { StatusBar } from "../../components/StatusBar";
import { Problem, ReadFailed } from "../../components/Problem";
import { useLabels } from "../../labels";
import { follows, todayShow, type TodayShow } from "../../local";
import { href } from "../../router";
import { MarketNote } from "../../components/MarketNote";
import { stopsBuying } from "../../strategy/market";
import { cnDate, tx, weekday } from "../../text";
import { pct, tone } from "../../format";
import { st } from "../strategy/text";
import { runName } from "../../runs/compare";
import { unreadableRuns } from "../../runs/records";
import { activeOf, EVERY } from "../../strategy/archived";
import { byNewer, strategyNames, unreadableName, unreadableOf } from "../../strategy/unreadable";
import { Plan } from "./Plan";
import { tt } from "./text";

export function TodayPage() {
  const [custom, setCustom] = useState(false);
  const show = todayShow.use();
  const app = useAppBackend();
  const pending = useCall("data_resolve_list", app === false ? { status: "proposed", limit: 3 } : null);
  const hasIssues = (pending.data?.total ?? 0) > 0;
  // A failed read of them is said in their block: it would otherwise read as none waiting.
  const issuesShown = show.issues && (hasIssues || pending.isError);
  const set = (k: keyof TodayShow) => todayShow.write({ ...show, [k]: !show[k] });
  const allHidden = !show.follow && !show.runs && !show.index && !issuesShown;
  return (
    <main className="page">
      <StatusBar
        right={
          <>
            <button type="button" className="btn soft" aria-expanded={custom} onClick={() => setCustom(!custom)}>
              {tt.custom}
            </button>
            {custom && (
              <div className="pop" role="dialog" aria-label={tt.customLabel}>
                <span className="b">{tt.showOnToday}</span>
                <span className="note">{tt.customNote}</span>
                {(
                  [
                    ["follow", tt.follow.title, ""],
                    ["runs", tt.runs.title, ""],
                    ["index", tt.index.title, ""],
                    ["issues", tt.issues.title, tt.issues.onlyWhen],
                  ] as const
                )
                  .filter(([k]) => k !== "issues" || !app)
                  .map(([k, label, note]) => (
                    <label key={k} className="check pop-row">
                      <input type="checkbox" checked={show[k]} onChange={() => set(k)} />
                      {label}
                      {note && <span className="push tiny muted">{note}</span>}
                    </label>
                  ))}
                <button type="button" className="btn sm push" onClick={() => setCustom(false)}>
                  {tt.done}
                </button>
              </div>
            )}
          </>
        }
      />
      {show.follow && <Followed />}
      {(show.runs || show.index) && (
        <div className="split">
          {show.runs && (
            <div className="main">
              <RecentRuns />
            </div>
          )}
          {show.index && (
            <div className="aside">
              <Indexes />
            </div>
          )}
        </div>
      )}
      {issuesShown && (
        <section className="card" aria-label={tt.issues.title}>
          <div className="card-head">
            <h2>{tt.issues.title}</h2>
            {pending.data && <span className="tag acc">{tt.issues.count(pending.data.total)}</span>}
            <a className="link small push" href={href.data()}>
              {tt.issues.go}
            </a>
          </div>
          <ReadFailed of={[pending]} />
          {pending.data && <IssueRows rows={pending.data.rows} />}
        </section>
      )}
      {allHidden && (
        <section className="card row" aria-label={tx.nav.today}>
          <span className="sub">{tt.allHidden}</span>
        </section>
      )}
    </main>
  );
}

function IssueRows({ rows }: { rows: { code: string; date: string; kind: string; evidence: string }[] }) {
  const L = useLabels();
  return (
    <div className="rows" style={{ gridTemplateColumns: "120px 160px minmax(0, 1fr) 90px" }}>
      {rows.map((r) => (
        <a key={`${r.code}/${r.date}/${r.kind}`} className="line" href={href.data(r.code, r.date)}>
          <span className="b">{r.code}</span>
          <span className="sub">{L.of("issue_kinds", r.kind)}</span>
          <span className="sub ellipsis">{L.help("issue_kinds", r.kind)}</span>
          <span className="r muted small">{r.date}</span>
        </a>
      ))}
    </div>
  );
}

function Followed() {
  const ids = follows.use();
  const list = useCall("strategy_list", EVERY);
  const status = useCall("data_status", {});
  const byId = new Map(activeOf(list.data).map((s) => [s.id, s]));
  const shown = ids.map((id) => byId.get(id)).filter((s): s is StrategyInfo => !!s);
  // Followed, but its files do not read: said here, as it would else be missing without a word.
  const unreadable = unreadableOf(list.data).filter((u) => ids.includes(u.id));
  const day = status.data?.last_trade_date;
  // Not the latest close: a trading day to fetch, or an older version in use.
  const old = !!status.data && (status.data.update_due === true || status.data.using_old_version);
  return (
    <section className="card" aria-label={tt.follow.title}>
      <div className="card-head">
        <h2>{tt.follow.title}</h2>
        {/* The lists' day and how to add one: with lists to show (the empty state says how otherwise). */}
        {day && shown.length > 0 && <span className="small muted">{tt.follow.lead(cnDate(day), weekday(day))}</span>}
      </div>
      {list.isPending && <span className="note">{tx.app.loading}</span>}
      <ReadFailed of={[list]} />
      {list.isSuccess && shown.length === 0 && unreadable.length === 0 && (
        <div className="empty">
          <span>{tt.follow.empty}</span>
          <a className="btn push" href={href.strategy()}>
            {tt.follow.goStrategy}
          </a>
        </div>
      )}
      {day && old && shown.length > 0 && (
        <span className="small warn-text" role="note" aria-label={tt.follow.title}>
          {tt.follow.old(cnDate(day), weekday(day))}
        </span>
      )}
      {shown.length > 0 && (
        <div className="cards">
          {shown.map((s) => (
            <FollowCard key={s.id} s={s} next={status.data?.next_trading_day ?? null} />
          ))}
        </div>
      )}
      {unreadable.map((u) => (
        <div key={u.id} className="inner follow-unreadable">
          <span className="b">{tx.unreadable.option(unreadableName(u), byNewer(u))}</span>
          <span className="small sub">{u.hint}</span>
        </div>
      ))}
    </section>
  );
}

/** A followed strategy on the latest day: what it does on the next trading day (the App only: the Python version does
 * not say whether the day is a rebalance day), then its picks. The picks come first, alone; the plan needs a year's
 * backtest and is filled in when it is ready, and with it the picks that count what is held. Its name and the link under
 * it open the picks page; each stock is its own link to the stock page (with that day, and back to 今日). */
function FollowCard({ s, next }: { s: StrategyInfo; next: string | null }) {
  const L = useLabels();
  const app = useAppBackend();
  const picks = useCall("screen", { saved: { id: s.id } });
  const plan = useCall("screen", app ? { saved: { id: s.id }, simulate: { start: null } } : null);
  const screen = plan.data ?? picks.data;
  const rows = screen?.rows ?? [];
  const picked = [...rows.filter((r) => r.role === "target"), ...rows.filter((r) => r.role === "backup")].slice(0, 10);
  const n = (role: ScreenRow["role"]) => rows.filter((r) => r.role === role).length;
  const to = href.picks({ id: s.id });
  return (
    <section className="inner follow-card" aria-label={s.name}>
      <a className="b big follow-name" href={to}>
        {s.name}
      </a>
      <MarketNote of={plan.data ?? (plan.isPending && app ? null : picks.data)} next={next ? cnDate(next) : undefined} />
      {plan.data && <Plan id={s.id} screen={plan.data} next={next} />}
      {plan.isPending && app && !picks.isError && <span className="note">{tt.plan.counting}</span>}
      {/* What fails for both is said once, in the picks' place. */}
      {plan.isError && !picks.isError && <Problem error={plan.error} />}
      {picks.isError && !screen && <Problem error={picks.error} />}
      {!screen && !picks.isError && <span className="note">{tx.app.loading}</span>}
      {screen && (
        <div className="row">
          <span className="b">{tt.follow.picked}</span>
          {/* Nothing of it is bought on the next day. */}
          {plan.data?.holdings?.rebalance_day === false && picked.length > 0 && <span className="small sub">{tt.follow.forReference}</span>}
          <span className="push small muted">{tt.follow.counts(n("target"), n("backup"))}</span>
        </div>
      )}
      {screen && picked.length === 0 && !stopsBuying(screen) && <span className="note">{tt.follow.nobody}</span>}
      {screen && picked.length > 0 && (
        <div className="rows" role="group" aria-label={tt.follow.picked} style={{ gridTemplateColumns: "30px minmax(0, 1fr) 60px 52px" }}>
          <span className="head">{tt.follow.rank}</span>
          <span className="head">{tt.follow.stock}</span>
          <span className="head r">{tt.follow.score}</span>
          <span className="head r">{tt.follow.role}</span>
          {picked.map((r) => (
            <a key={r.code} className="line compact" href={href.stock(r.code, { date: screen.date, from: "today" })}>
              <span className="num muted">{r.rank}</span>
              <span className="ellipsis">
                <Stock code={r.code} name={r.name} />
              </span>
              <span className="num r">{(r.score * 100).toFixed(1)}</span>
              <span className="r">
                <span className={`role ${r.role}`}>{L.of("funnel_kinds", r.role === "target" ? "targets" : "backups")}</span>
              </span>
            </a>
          ))}
        </div>
      )}
      <a className="link small" href={to}>
        {tt.follow.open}
      </a>
    </section>
  );
}

function RecentRuns() {
  const runs = useCall("runs_list", { limit: 5 });
  const list = useCall("strategy_list", EVERY);
  const names = strategyNames(list.data);
  const unreadable = unreadableRuns(runs.data).length > 0;
  return (
    <section className="card" aria-label={tt.runs.title}>
      <div className="card-head">
        <h2>{tt.runs.title}</h2>
        <a className="link small push" href={href.backtest()}>
          {tt.runs.all}
        </a>
      </div>
      {/* Without the strategies' names a run's name would read 未保存的策略: their failure is said instead of rows. */}
      {(runs.isPending || list.isPending) && !runs.isError && !list.isError && <span className="note">{tx.app.loading}</span>}
      <ReadFailed of={[runs, list]} />
      {runs.data && runs.data.rows.length === 0 && (
        <div className="empty">
          <span>{unreadable ? tt.runs.unreadable : tt.runs.none}</span>
          <a className="btn push" href={href.backtest()}>
            {unreadable ? tt.runs.why : tt.runs.go}
          </a>
        </div>
      )}
      {runs.data && list.data && runs.data.rows.length > 0 && (
        <div className="rows" style={{ gridTemplateColumns: "minmax(0, 1fr) 200px 76px 76px 56px" }}>
          <span className="head">{tt.runs.strategy}</span>
          <span className="head">{tt.runs.range}</span>
          <span className="head r">{tt.runs.ann}</span>
          <span className="head r">{tt.runs.mdd}</span>
          <span className="head r">{tt.runs.sharpe}</span>
          {runs.data.rows.map((r) => {
            return (
              <a key={r.id} className="line" href={href.backtest({ run: r.id })}>
                <span className="b ellipsis">{runName(r.saved_as, names)}</span>
                <span className="sub small">{tt.runs.span(r.start, r.end)}</span>
                <span className={`num r b ${r.annual_return === null ? "" : r.annual_return >= 0 ? "up" : "down"}`}>{pct(r.annual_return, 1, true)}</span>
                <span className="num r">{pct(r.max_drawdown, 1)}</span>
                <span className="num r">{r.sharpe === null ? tx.common.none : r.sharpe.toFixed(2)}</span>
              </a>
            );
          })}
        </div>
      )}
    </section>
  );
}

function Indexes() {
  const { status, last, bars, waiting, missing } = useIndexQuotes();
  return (
    <section className="card" aria-label={tt.index.title}>
      <div className="card-head">
        <h2>{tt.index.title}</h2>
        {last && <span className="push small muted">{tt.index.lead(cnDate(last))}</span>}
      </div>
      {(status.isPending || waiting) && !status.isError && <span className="note">{tx.app.loading}</span>}
      <ReadFailed of={[status, bars]} />
      {/* All in one sentence, on data without index quotes. */}
      {missing && missing.length > 0 && <span className="note">{tt.index.missing(missing.map((c) => st.scope.indexNames[c] ?? c).join("、"))}</span>}
      {bars.data &&
        QUOTED.map((code) => {
          const rows = bars.data.rows.filter((r) => r.code === code).slice(-60);
          const lastRow = rows[rows.length - 1];
          if (!lastRow) return null;
          const closes = rows.map((r) => r.close);
          const lo = Math.min(...closes);
          const hi = Math.max(...closes);
          const path = closes.map((v, i) => `${i ? "L" : "M"}${((i / Math.max(1, closes.length - 1)) * 100).toFixed(1)} ${(24 - ((v - lo) / (hi - lo || 1)) * 22).toFixed(1)}`).join(" ");
          return (
            <div key={code} className="index-row">
              <span className="b">{st.scope.indexNames[code] ?? code}</span>
              <svg viewBox="0 0 100 26" preserveAspectRatio="none" aria-hidden="true" className={`spark ${tone(lastRow.change)}`}>
                <path d={path} />
              </svg>
              <span className="num r">{lastRow.close.toFixed(2)}</span>
              <span className={`num r b ${tone(lastRow.change)}`}>{pct(lastRow.change, 2, true)}</span>
            </div>
          );
        })}
    </section>
  );
}
