// Under the scope when it is 自定义名单: which stock pool the list was copied from, its size, 新建 and 编辑, and,
// when the pool has changed since (the backend's pool_drift), an offer to take its current list; a deleted one has none.
// Pool files the App cannot open (pools_list's unreadable, absent from Python) are named with why, folded at first.
import { useState } from "react";
import { useCall } from "../../api/client";
import { call } from "../../api/http";
import type { PoolDrift, PoolOut, PoolSpec } from "../../api/types.gen";
import { Help } from "../../components/Help";
import { PoolEditor } from "../../components/PoolEditor";
import { Problem, ReadFailed } from "../../components/Problem";
import { st } from "./text";

/** The pool setting that takes a pool's current list (and leaves any index). */
export function fromPool(pool: PoolSpec | null | undefined, p: PoolOut): PoolSpec {
  return { ...(pool ?? {}), index: null, stocks: { codes: p.stocks.map((s) => s.code) as [string, ...string[]], pool_id: p.id, pool_name: p.name } };
}

export function PoolPicker({ pool, drift, apply, editable = true }: { pool: PoolSpec | null | undefined; drift?: PoolDrift | null; apply: (p: PoolOut) => void; editable?: boolean }) {
  const pools = useCall("pools_list", {});
  const [editing, setEditing] = useState<string | null | undefined>(undefined);
  const stocks = pool?.stocks;
  // The answer for the pool chosen now: the one before stays until the check of a new choice is back.
  const deleted = drift?.pool_name === null && drift.pool_id === stocks?.pool_id;
  const rows = pools.data?.rows ?? [];
  const unreadable = pools.data?.unreadable ?? [];
  // The pool the list was copied from, when there is none by that id to choose: the selector would show another one.
  const gone = pools.data && stocks?.pool_id && !rows.some((p) => p.id === stocks.pool_id) ? stocks.pool_id : null;
  const goneAs = unreadable.some((u) => u.file === `${gone}.json`) ? st.scope.poolClosedOption : st.scope.poolDeletedOption;
  const none = unreadable.length ? "股票池都打不开" : "还没有股票池";
  const [err, setErr] = useState<unknown>(null);
  const pick = async (id: string) => {
    setErr(null);
    try {
      apply(await call("pools_show", { id }));
    } catch (e) {
      setErr(e);
    }
  };
  return (
    <div className="pool-picker col tight">
      <div className="row small">
        <select className="select" aria-label="股票池" value={(pools.data && stocks?.pool_id) || ""} onChange={(e) => e.target.value && void pick(e.target.value)}>
          <option value="" disabled>
            {pools.data ? (rows.length ? "选一个股票池" : none) : pools.isError ? "股票池没有读出来" : "正在读取…"}
          </option>
          {gone && (
            <option value={gone} disabled>
              {goneAs(stocks?.pool_name ?? null)}
            </option>
          )}
          {rows.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}（{p.count} 只）
            </option>
          ))}
        </select>
        {editable && (
          <>
            <button type="button" className="btn sm soft" onClick={() => setEditing(null)}>
              新建
            </button>
            <button type="button" className="btn sm soft" disabled={!stocks?.pool_id || deleted} onClick={() => setEditing(stocks?.pool_id ?? null)}>
              编辑
            </button>
          </>
        )}
        <Help text={st.scope.poolHelp} />
      </div>
      <ReadFailed of={[pools]} />
      {err !== null && <Problem error={err} />}
      {stocks && <span className="small sub">{st.scope.fromPool(stocks.pool_name ?? null, stocks.codes.length)}</span>}
      {deleted && <span className="small warn-text">{st.scope.poolDeleted}</span>}
      {drift && !deleted && stocks?.pool_id && (
        <span className="row small warn-text">
          股票池已有改动（多了 {drift.added.length} 只，少了 {drift.removed.length} 只）
          <button type="button" className="btn sm" onClick={() => void pick(drift.pool_id)}>
            更新为最新名单
          </button>
        </span>
      )}
      {unreadable.length > 0 && (
        <details className="unreadable small">
          <summary className="b warn-text">{st.scope.poolsUnreadable(unreadable.length)}</summary>
          <ul aria-label={st.scope.poolsUnreadableLabel}>
            {unreadable.map((u) => (
              <li key={u.file}>
                <span className="b path" translate="no">
                  {u.file}
                </span>
                <span className="sub">{u.hint}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {editing !== undefined && (
        <PoolEditor
          id={editing}
          onClose={() => setEditing(undefined)}
          onSaved={(p) => {
            setEditing(undefined);
            if (editing === null) apply(p);
          }}
        />
      )}
    </div>
  );
}
