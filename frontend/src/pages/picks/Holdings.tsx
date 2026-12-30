// The holdings a strategy with sell rules would have today, and what its rules do with each (S4.2). They come from
// running the strategy from a year back to today (the backend's simulation), never from the user's own account; the
// backend's sentence says so above the table.
import type { Holdings as Simulated, HoldingRow } from "../../api/types.gen";
import { ExportTable } from "../../components/ExportTable";
import { Stock } from "../../components/Stock";
import { hundred } from "../../table/csv";
import { href } from "../../router";
import { pct } from "../../format";
import { useLabels } from "../../labels";
import { ruleWords } from "../../strategy/formula";
import { cnDate } from "../../text";

const ACTIONS = { sell: "卖出", keep: "继续持有" };

export function Holdings({ h, date, pick, name }: { h: Simulated; date: string; pick: (code: string) => void; name: string }) {
  const L = useLabels();
  const rows = [...h.rows].sort((a, b) => (a.action === b.action ? 0 : a.action === "sell" ? -1 : 1));
  const next = h.next_rebalance;
  const sells = rows.filter((x) => x.action === "sell").length;
  // Why it is sold: the rule that marked it (its value against its setting), or the rebalance leaving it out; why a
  // kept one is not sold when a rule fired: the keep formula holding it back.
  const why = (x: HoldingRow) => {
    if (x.action === "sell") {
      if (x.cause === "rebalance") return L.of("sell_modes", "rebalance") || "调仓时不再入选";
      const r = x.rules.find((c) => c.rule === x.cause);
      return [L.of("sell_rules", x.cause), r ? ruleWords(r) : ""].filter(Boolean).join("：");
    }
    const held = x.rules.find((c) => c.blocked_by === "keep");
    return held ? `${L.of("sell_rules", held.rule)}：${ruleWords(held)}，被${L.of("sell_rules", "keep_formula") || "不卖公式"}挡住` : "";
  };
  return (
    <section className="card" aria-label="模拟持仓">
      <div className="card-head">
        <h2>{sells > 0 ? `今天要按规则卖出 ${sells} 只` : "今天没有要卖出的持仓"}</h2>
        <span className="small muted">模拟持仓 {rows.length} 只</span>
        {rows.length > 0 && (
          <ExportTable
            name={[name, "模拟持仓", date]}
            table={() => ({
              head: ["代码", "名称", "今天", "原因", "持有天数", "股数", "成本", "收盘", "盈亏（%）", "权重（%）"],
              rows: rows.map((x) => [x.code, x.name, ACTIONS[x.action], why(x), x.hold_days, x.shares, x.cost, x.close, hundred(x.change), hundred(x.weight)]),
            })}
          />
        )}
      </div>
      <span className="note" role="note" aria-label="持仓来源">
        {h.note}
      </span>
      <span className="note" role="note" aria-label="调仓日">
        {h.rebalance_day ? "这天是调仓日，不再入选的股票也会卖出。" : "这天不是调仓日，只按卖出规则卖。"}
        {next && `下一个调仓日是${cnDate(next.date)}${next.source === "estimated" ? "（按工作日估算，节假日可能调整）" : ""}。`}
      </span>
      {rows.length > 0 && (
        <div className="tbl-wrap">
          <table className="tbl" aria-label="模拟持仓">
            <thead>
              <tr>
                <th>股票</th>
                <th>今天</th>
                <th>原因</th>
                <th className="r">持有天数</th>
                <th className="r">成本</th>
                <th className="r">收盘</th>
                <th className="r">盈亏</th>
                <th className="r">权重</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((x) => (
                <tr key={x.code} className="clickable" onClick={() => pick(x.code)}>
                  <td>
                    <Stock code={x.code} name={x.name} to={href.stock(x.code, { date, from: "picks" })} />
                  </td>
                  <td className={x.action === "sell" ? "bad b" : "muted"}>{ACTIONS[x.action]}</td>
                  <td className="small">{why(x)}</td>
                  <td className="r num">{x.hold_days}</td>
                  <td className="r num">{x.cost.toFixed(2)}</td>
                  <td className="r num">{x.close === null ? "—" : x.close.toFixed(2)}</td>
                  <td className="r num">{pct(x.change, 1, true)}</td>
                  <td className="r num">{pct(x.weight, 1)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
