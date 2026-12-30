// 回测 → 交易: each holding from its first buy to the sale that ended it, what it made or lost, and what the exits of
// each kind made together. Every figure is the backend's (runs trades), the summary being the whole run's whatever the
// filter; the page adds nothing up: with shares added or cut on the way, the columns do not add up to the profit.
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo } from "react";
import { commandOf, useCall, type Request } from "../../api/client";
import { exportFile } from "../../api/files";
import type { RunDetail, TradeRow, TradesOfExit } from "../../api/types.gen";
import { Card } from "../../components/Card";
import { ExportTable } from "../../components/ExportTable";
import { Help } from "../../components/Help";
import { Problem } from "../../components/Problem";
import { Stock } from "../../components/Stock";
import { VirtualTable } from "../../components/VirtualTable";
import { fixed, pct, tone } from "../../format";
import { useKept } from "../../kept";
import { lb } from "../../labels";
import { href } from "../../router";
import { tx } from "../../text";

const PAGE = 500;
const NONE = tx.common.none;

type Sort = NonNullable<Request<"runs_trades">["sort"]>;
type Asked = { held: boolean; exit: string; sort: Sort; descending: boolean };

const yuan = (v: number | null) => (v === null ? NONE : `${v > 0 ? "+" : ""}${Math.round(v).toLocaleString("zh-CN")}`);
const exitName = (code: string) => lb().name("trade_exits", code);

const HELP = {
  meanDays: "只算已清仓的。指标里的“平均持有天数”把还没卖出的也算在内，两个数会略有不同。",
  columns: "投入：这笔里自己最多时垫进去的钱，含费用。盈亏：已扣掉费用和滑点，已经包含分红；还持有的按最后一天的收盘价算。",
};

export function Trades({ run, name }: { run: RunDetail; name: string }) {
  const [asked, setAsked] = useKept<Asked>("trades", { held: false, exit: "", sort: "sold", descending: true });
  const [offset, setOffset] = useKept("trades/offset", 0);
  const request: Request<"runs_trades"> = {
    id: run.id,
    held: asked.held,
    ...(asked.exit && !asked.held ? { exit: asked.exit as NonNullable<Request<"runs_trades">["exit"]> } : {}),
    sort: asked.held && asked.sort === "sold" ? "bought" : asked.sort,
    descending: asked.descending,
    limit: PAGE,
    offset,
  };
  const page = useCall("runs_trades", request, { placeholderData: (before) => before });
  const ask = (changes: Partial<Asked>) => {
    setAsked({ ...asked, ...changes });
    setOffset(0);
  };
  const found = page.data;
  const by = request.sort;
  const columns = useMemo<ColumnDef<TradeRow, unknown>[]>(() => {
    // Down first for a column not sorted by yet: the latest, the longest, the most.
    const head = (sort: Sort, text: string) => () => (
      <button type="button" className="sort" aria-pressed={by === sort} title={`按${text}排序`} onClick={() => ask({ sort, descending: by === sort ? !asked.descending : true })}>
        {text}
        {by === sort && (asked.descending ? " ↓" : " ↑")}
      </button>
    );
    return [
      { header: "股票", id: "code", cell: (c) => <Stock code={c.row.original.code} name={c.row.original.name} to={href.stock(c.row.original.code, { date: c.row.original.bought, run: run.id, from: "run" })} /> },
      { header: head("bought", "买入日"), id: "bought", meta: { className: "num" }, cell: (c) => c.row.original.bought },
      ...(asked.held ? [] : [{ header: head("sold", "清仓日"), id: "sold", meta: { className: "num" }, cell: (c) => c.row.original.sold } satisfies ColumnDef<TradeRow, unknown>]),
      { header: head("days", "持有天数"), id: "days", meta: { className: "r num" }, cell: (c) => c.row.original.days },
      { header: head("invested", "投入（元）"), id: "invested", meta: { className: "r num" }, cell: (c) => Math.round(c.row.original.invested).toLocaleString("zh-CN") },
      { header: head("profit", "盈亏（元）"), id: "profit", meta: { className: "r num" }, cell: (c) => <span className={tone(c.row.original.profit)}>{yuan(c.row.original.profit)}</span> },
      { header: head("profit_rate", "盈亏率"), id: "profit_rate", meta: { className: "r num" }, cell: (c) => <span className={tone(c.row.original.profit_rate)}>{pct(c.row.original.profit_rate, 1, true)}</span> },
      ...(asked.held ? [] : [{ header: "清仓原因", id: "why", cell: (c) => (c.row.original.cause ? lb().cause(c.row.original.cause, c.row.original.cause_params) : "") } satisfies ColumnDef<TradeRow, unknown>]),
    ];
  }, [run.id, asked, by]);
  if (!found) return <Card title="交易">{page.isError ? <Problem error={page.error} /> : <span className="note">{tx.app.loading}</span>}</Card>;
  const { closed, held, by_exit, total } = found;
  const none = closed.trades + held.count === 0;
  return (
    <Card title="交易" command={commandOf("runs_trades", request)}>
      <p className="note">一笔交易，是一只股票从第一次买入到全部卖出。</p>
      {none && <span className="note">这次回测没有买过股票。</span>}
      {closed.trades > 0 && (
        <div className="grid kpis" role="group" aria-label="已清仓的交易">
          <Tile name="交易胜率" value={pct(closed.win_rate)} note={`${closed.trades} 笔：赚 ${closed.wins} 笔，亏 ${closed.losses} 笔`} />
          <Tile name="赚的，平均每笔" value={pct(closed.mean_gain_rate, 1, true)} note={closed.wins > 0 ? `${yuan(closed.mean_gain)} 元` : "没有赚的"} of={closed.mean_gain} />
          <Tile name="亏的，平均每笔" value={pct(closed.mean_loss_rate, 1, true)} note={closed.losses > 0 ? `${yuan(closed.mean_loss)} 元` : "没有亏的"} of={closed.mean_loss} />
          <Tile name="平均持有" value={`${fixed(closed.mean_days, 1)} 天`} note="交易日，只算已清仓的" help={HELP.meanDays} />
          <Tile name="已清仓的盈亏" value={yuan(closed.profit)} note={`元，${closed.trades} 笔`} of={closed.profit} />
          <Tile name="还持有的浮动盈亏" value={held.count > 0 ? yuan(held.profit) : NONE} note={held.count > 0 ? `元，${held.count} 笔` : "没有还持有的"} of={held.count > 0 ? held.profit : null} />
        </div>
      )}
      {by_exit.length > 0 && <Exits rows={by_exit} chosen={asked.held ? "" : asked.exit} choose={(exit) => ask({ held: false, exit })} />}
      {!none && (
        <>
          <div className="filters">
            <div className="seg" role="group" aria-label="哪些交易">
              {[false, true].map((of) => (
                <button key={String(of)} type="button" aria-pressed={asked.held === of} onClick={() => ask({ held: of })}>
                  {of ? `还持有 ${held.count}` : `已清仓 ${closed.trades}`}
                </button>
              ))}
            </div>
            {!asked.held && asked.exit && (
              <button type="button" className="btn sm soft" onClick={() => ask({ exit: "" })}>
                只看“{exitName(asked.exit)}” ✕
              </button>
            )}
            <ExportTable name={[name, "交易", run.start, run.end]} title="所有交易，已清仓的在前，还持有的在后" write={(file) => exportFile("runs_table_export", { id: run.id, table: "trades" }, file)} />
          </div>
          <span className="note">{HELP.columns}</span>
          {page.isError && <Problem error={page.error} />}
          {total > PAGE && (
            <div className="cond-row">
              <span className="note" aria-label="交易分页">
                第 {(offset + 1).toLocaleString("zh-CN")}–{Math.min(offset + PAGE, total).toLocaleString("zh-CN")} 笔，共 {total.toLocaleString("zh-CN")} 笔
              </span>
              <button type="button" className="cmd" disabled={offset === 0} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
                上一页
              </button>
              <button type="button" className="cmd" disabled={offset + PAGE >= total} onClick={() => setOffset(offset + PAGE)}>
                下一页
              </button>
            </div>
          )}
          <div className={page.isPlaceholderData ? "pending" : undefined}>
            <VirtualTable
              rows={found.rows}
              columns={columns}
              rowKey={(x) => `${x.code}/${x.bought}`}
              onRow={(x) => (location.hash = href.stock(x.code, { date: x.bought, run: run.id, from: "run" }))}
              height={420}
              label="交易"
              keep={`${asked.held}/${asked.exit}/${by}/${asked.descending}/${offset}`}
            />
          </div>
        </>
      )}
    </Card>
  );
}

function Tile({ name, value, note, help, of = null }: { name: string; value: string; note: string; help?: string; of?: number | null }) {
  return (
    <div className="stat">
      <span className="stat-l">
        {name}
        {help && <Help text={help} />}
      </span>
      <span className={`stat-v num ${tone(of)}`}>{value}</span>
      <span className="small muted">{note}</span>
    </div>
  );
}

/** What the exits of each kind made: which rule helps and which does not. A click shows its trades alone. */
function Exits({ rows, chosen, choose }: { rows: TradesOfExit[]; chosen: string; choose: (exit: string) => void }) {
  return (
    <div className="tbl-wrap">
      <table className="tbl" aria-label="按清仓原因">
        <thead>
          <tr>
            <th>清仓原因</th>
            <th className="r">笔数</th>
            <th className="r">交易胜率</th>
            <th className="r">赚的平均</th>
            <th className="r">亏的平均</th>
            <th className="r">平均持有</th>
            <th className="r">盈亏（元）</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ exit, stats: s }) => (
            <tr key={exit} className="clickable" aria-selected={chosen === exit || undefined} onClick={() => choose(chosen === exit ? "" : exit)}>
              <td>
                <button type="button" className="link plan-fold" aria-pressed={chosen === exit} title="只看这一种" onClick={(e) => (e.stopPropagation(), choose(chosen === exit ? "" : exit))}>
                  {exitName(exit)}
                </button>
              </td>
              <td className="r num">{s.trades.toLocaleString("zh-CN")}</td>
              <td className="r num">{pct(s.win_rate)}</td>
              <td className={`r num ${tone(s.mean_gain_rate)}`}>{pct(s.mean_gain_rate, 1, true)}</td>
              <td className={`r num ${tone(s.mean_loss_rate)}`}>{pct(s.mean_loss_rate, 1, true)}</td>
              <td className="r num">{fixed(s.mean_days, 1)} 天</td>
              <td className={`r num ${tone(s.profit)}`}>{yuan(s.profit)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
