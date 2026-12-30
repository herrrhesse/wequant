// The left column of the strategy editor: scope, filters, ranking and trading. Each row shows the backend's funnel
// numbers for it ("剩余" = the step's left, "单独剔除" = pool size minus the step's own pass) and flashes the change.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { ConditionSpec, FactorSpec, GroupSpec, PoolDrift, Schedule, StrategySpec } from "../../api/types.gen";
import { Help } from "../../components/Help";
import { useLabels } from "../../labels";
import { NumInput } from "../../components/NumInput";
import { IndexSeg, scopeOf } from "../../components/IndexSeg";
import { fromPool, PoolPicker } from "./PoolPicker";
import { MetricSelect, useIndicators } from "./indicators";
import { metricForm, type Metric } from "../../strategy/expr";
import { concerns, type Loc } from "../../strategy/locate";
import {
  autoName,
  isAuto,
  boxes,
  exprOf,
  factorMetric,
  isGroup,
  metricKey,
  metricName,
  nextFactor,
  namesIn,
  readCondition,
  uniqueName,
  UNIT_TEXT,
  writeCondition,
  type Mode,
  type Row,
} from "../../strategy/model";
import { metricUnit } from "../../strategy/fields";
import { cnDate, tx } from "../../text";
import { st } from "./text";
import { formulaExpr } from "../../strategy/formula";
import { addPriceFloor, hasPriceFloor, PRICE_FLOOR } from "../../strategy/priceFloor";
import { ErrText, type Err } from "./ErrText";
import { ExprFormula, useExample } from "./ExprFormula";

export interface EditorProps {
  spec: StrategySpec;
  edit: (fn: (d: StrategySpec) => void) => void;
  errors: Err[];
  /** The funnel step highlighted: from the preview, or while the pointer is over a row here. */
  hl: string | null;
  setHl: (step: string | null) => void;
  /** The data has no ST records at all (the backend's st_unknown warning with a known share of 0). */
  stNone: boolean;
  /** Why 剔除退市整理期 has no effect on this data (no stock names), in the backend's words; null: it works. */
  delistingNone?: string | null;
  /** The stock pool the scope's list came from has changed since (strategy validate's pool_drift). */
  drift?: PoolDrift | null;
}

const errsAt = (errors: Err[], at: Loc) => errors.filter((e) => concerns(e.loc, at));

/* ---------- 1 · scope ---------- */

export function ScopeCard({ spec, edit, errors, hl, setHl, stNone, delistingNone, drift }: EditorProps) {
  const L = useLabels();
  const pool = spec.pool ?? {};
  const [custom, setCustom] = useState(false);
  const scope = custom && !pool.stocks ? "stocks" : scopeOf(pool);
  const setPool = (fn: (p: NonNullable<StrategySpec["pool"]>) => void) =>
    edit((d) => {
      d.pool = { ...(d.pool ?? {}) };
      fn(d.pool);
    });
  const boards = ["main", "chinext", "star"] as const;
  const onBoards = pool.boards ?? [...boards];
  const universeDefault = JSON.stringify(spec.universe ?? ["NOT", "exchange@BJ"]) === JSON.stringify(["NOT", "exchange@BJ"]);
  const [universeOpen, setUniverseOpen] = useState(false);
  const row = (key: string, label: string, body: ReactNode, path: Loc) => {
    const errs = errsAt(errors, path);
    return (
      <div className={`scope-row ${hl === key ? "hl" : ""}`} data-step={key} onMouseEnter={() => setHl(key)} onMouseLeave={() => setHl(null)}>
        <span id={`loc-${path.join("-")}`} className={`scope-label ${errs.length ? "has-err" : ""}`}>
          {label}
        </span>
        <div className="col tight">
          {body}
          <ErrText errors={errs} />
        </div>
      </div>
    );
  };
  return (
    <section className="card" data-section="scope" tabIndex={-1} aria-label="范围">
      <div className="card-head">
        <h2>{st.scope.title}</h2>
        <Help text={st.help.scope} />
      </div>
      <div className="scope-grid">
        {row(
          "index",
          st.scope.index,
          <>
            <IndexSeg
              label={st.scope.index}
              value={scope}
              onChange={(code) => {
                setCustom(code === "stocks");
                if (code === "stocks") return;
                setPool((p) => {
                  p.stocks = null;
                  p.index = (code === "all" ? null : code) as typeof p.index;
                });
              }}
            />
            {scope === "stocks" && <PoolPicker pool={pool} drift={drift} apply={(p) => edit((d) => void (d.pool = fromPool(d.pool, p)))} />}
          </>,
          ["pool", "index"],
        )}
        {row(
          "boards",
          st.scope.boards,
          <div className="row">
            {boards.map((b) => (
              <label key={b} className="check">
                <input
                  type="checkbox"
                  checked={onBoards.includes(b)}
                  onChange={() =>
                    setPool((p) => {
                      const next = onBoards.includes(b) ? onBoards.filter((x) => x !== b) : [...onBoards, b];
                      p.boards = next.length === boards.length ? null : (next as typeof p.boards);
                    })
                  }
                />
                {tx.boards[b]}
              </label>
            ))}
          </div>,
          ["pool", "boards"],
        )}
        {row(
          "exclude_st",
          st.scope.st,
          <>
          <label className="check">
            <input type="checkbox" checked={pool.exclude_st ?? false} onChange={() => setPool((p) => void (p.exclude_st = !(pool.exclude_st ?? false)))} />
            {st.scope.stText}
          </label>
          {stNone && <span className="warn-text small">{st.scope.stNone}</span>}
          </>,
          ["pool", "exclude_st"],
        )}
        {row(
          "exclude_delisting",
          L.of("pool_items", "exclude_delisting") || st.scope.delisting,
          <>
            <label className="check">
              <input
                type="checkbox"
                checked={pool.exclude_delisting ?? false}
                onChange={() => setPool((p) => void (p.exclude_delisting = !(pool.exclude_delisting ?? false)))}
              />
              {L.help("pool_items", "exclude_delisting") || st.scope.delistingText}
            </label>
            {delistingNone && (pool.exclude_delisting ?? false) && <span className="warn-text small">{delistingNone}</span>}
            {!hasPriceFloor(spec) && (
              <button type="button" className="btn sm soft" style={{ alignSelf: "flex-start" }} onClick={() => edit(addPriceFloor)}>
                加上条件：{PRICE_FLOOR}
              </button>
            )}
          </>,
          ["pool", "exclude_delisting"],
        )}
        {row(
          "min_list_days",
          st.scope.ipo,
          <span className="row small">
            {st.scope.ipoBefore}
            <NumInput aria-label={st.scope.ipo} style={{ width: 64 }} value={pool.min_list_days ?? null} onValue={(v) => setPool((p) => void (p.min_list_days = v))} />
            {st.scope.ipoAfter}
          </span>,
          ["pool", "min_list_days"],
        )}
        {row(
          "universe",
          st.scope.universe,
          universeDefault && !universeOpen ? (
            <span className="row small">
              {st.scope.universeDefault}
              <button type="button" className="link small" style={{ border: 0, background: "none", padding: 0 }} onClick={() => setUniverseOpen(true)}>
                {st.scope.universeEdit}
              </button>
            </span>
          ) : (
            <ExprFormula expr={spec.universe ?? ["NOT", "exchange@BJ"]} role="universe" label={st.scope.universe} onCommit={(e) => edit((d) => void (d.universe = e))} />
          ),
          ["universe"],
        )}
      </div>
      <span className="note">{st.scope.note}</span>
    </section>
  );
}

/** Where the keyboard goes once the change just made is drawn: to what it brought, or, when what had it is gone (lost),
 * to the button beside. The last match in the card. */
function useNextFocus() {
  const card = useRef<HTMLElement>(null);
  const next = useRef<{ to: string; lost: boolean } | null>(null);
  useEffect(() => {
    if (!next.current) return;
    const { to, lost } = next.current;
    next.current = null;
    if (lost && document.activeElement !== document.body) return;
    const el = [...(card.current?.querySelectorAll<HTMLElement>(to) ?? [])].pop();
    el?.focus();
    if (el instanceof HTMLInputElement) el.select();
    // A list folded above it may have left it out of sight or under the bar that stays at the top.
    const box = el?.getBoundingClientRect();
    if (el && box && (box.top < BAR || box.bottom > window.innerHeight)) el.scrollIntoView({ block: "center" });
  });
  return { card, to: (to: string) => (next.current = { to, lost: false }), ifLost: (to: string) => (next.current = { to, lost: true }) };
}
const ADD = "[data-add]";
/** The height, at most, of the bar with the strategy's name and buttons. */
const BAR = 140;

/* ---------- 2 · filters ---------- */

export function FiltersCard({ spec, edit, errors, hl, setHl }: EditorProps) {
  const [adding, setAdding] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const [cat, setCat] = useState("");
  const ind = useIndicators();
  const example = useExample("condition");
  const list = boxes(spec);
  const { card, to, ifLost } = useNextFocus();
  const at = (d: StrategySpec, path: Loc): ConditionSpec => {
    const f = d.filters![path[1] as number]!;
    return path.length === 2 ? (f as ConditionSpec) : (f as GroupSpec).conditions[path[3] as number]!;
  };
  const addTo = (bi: number, metric: Metric | null) =>
    edit((d) => {
      const b = bi < 0 ? null : boxes(d)[bi];
      if (bi >= 0 && !b) return;
      const expr = metric ? (writeCondition({ custom: false, metric, mode: "gt", dir: "high", value: "0", unit: metricUnit(metric) }) ?? exprOf(metricForm(metric))) : formulaExpr(example?.text ?? "", example?.period ?? "day");
      const row = readCondition(expr);
      const c: ConditionSpec = { name: uniqueName(autoName(row), namesIn(d)), expr };
      const place = `[data-step="${CSS.escape(c.name)}"]`;
      to(`${place} input[inputmode=decimal], ${place} textarea`);
      if (!b) d.filters = [...(d.filters ?? []), c];
      else if (b.group !== null) (d.filters![b.group] as GroupSpec).conditions.push(c);
      else {
        const last = b.items[b.items.length - 1]!.path[1] as number;
        d.filters!.splice(last + 1, 0, c);
      }
    });
  const close = () => {
    setAdding(null);
    ifLost(ADD);
  };
  /** Beside the list of metrics, whose last card it is. */
  const addFormula = (bi: number) =>
    example && (
      <button
        type="button"
        className="btn sm card-btn"
        onClick={() => {
          addTo(bi, null);
          setAdding(null);
        }}
      >
        {st.filters.addFormula}
      </button>
    );
  const addPanel = (bi: number) => (
                <div className="add-panel" onKeyDown={(e) => e.key === "Escape" && close()}>
                  <input
                    className="input"
                    autoFocus
                    aria-label={st.filters.addSearch}
                    placeholder={st.filters.addPlaceholder}
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    onKeyDown={(e) => {
                      // The first found; not the Enter that ends a word in an input method.
                      const first = q ? shown.find((i) => i.available) : undefined;
                      if (e.key !== "Enter" || e.nativeEvent.isComposing || !first) return;
                      e.preventDefault();
                      addTo(bi, first.metric);
                      setAdding(null);
                    }}
                  />
                  {ind.categories.length > 0 && (
                    <div className="seg" role="group" aria-label="指标分类">
                      <button type="button" aria-pressed={cat === ""} onClick={() => setCat("")}>
                        全部
                      </button>
                      {ind.categories.map((c) => (
                        <button key={c.code} type="button" aria-pressed={cat === c.code} title={c.help} onClick={() => setCat(c.code)}>
                          {c.label}
                        </button>
                      ))}
                    </div>
                  )}
                  <div className="add-grid">
                    {shown.map((i) => (
                      <button
                        key={i.key}
                        type="button"
                        disabled={!i.available}
                        onClick={() => {
                          addTo(bi, i.metric);
                          setAdding(null);
                        }}
                      >
                        <span className="b">
                          {i.label}
                          {i.category && <span className="tag ind-cat">{ind.catName(i.category)}</span>}
                        </span>
                        <span className="tiny muted">{i.help}</span>
                        {!i.available && <span className="tiny warn-text">{i.reason || st.filters.unavailable}</span>}
                        {i.available && i.needsMerge && <span className="tiny muted">{st.filters.needsMerge}</span>}
                      </button>
                    ))}
                    <button
                      type="button"
                      disabled={!example}
                      onClick={() => {
                        addTo(bi, null);
                        setAdding(null);
                      }}
                    >
                      <span className="b">{st.filters.customItem}</span>
                      <span className="tiny muted">{example ? st.filters.customItemDesc(example.text, example.title) : st.filters.customItemPlain}</span>
                    </button>
                  </div>
                  <button type="button" className="btn sm soft push" onClick={close}>
                    {st.filters.collapse}
                  </button>
                </div>
    );
  const q = query.trim();
  const shown = ind.list.filter((i) => !i.legacy && (!cat || i.category === cat) && (!q || i.label.includes(q) || i.help.includes(q)));
  return (
    <section ref={card} className="card" data-section="filters" tabIndex={-1} aria-label="筛选条件">
      <div className="card-head">
        <h2>{st.filters.title}</h2>
        <Help text={st.help.filters} />
      </div>
      {list.length === 0 && (
        <div className="fgroup">
          <span className="note">{st.filters.empty}</span>
          <div className="row">
            <button type="button" className="btn sm card-btn" data-add aria-expanded={adding === -1} onClick={() => setAdding(adding === -1 ? null : -1)}>
              {st.filters.add}
            </button>
            {addFormula(-1)}
          </div>
          {adding === -1 && addPanel(-1)}
        </div>
      )}
      {list.map((b, bi) => {
        const enabled = b.items.filter((i) => i.c.enabled !== false).length;
        const any = b.mode === "any" && enabled > 1;
        const groupStep = b.group !== null ? (spec.filters![b.group] as GroupSpec).name : null;
        return (
          <div key={bi} className={`fgroup ${groupStep && hl === groupStep ? "hl" : ""}`} data-step={groupStep ?? undefined}>
            <div className="row small" onMouseEnter={() => groupStep && setHl(groupStep)} onMouseLeave={() => groupStep && setHl(null)}>
              {bi > 0 && <span className="tag">{st.filters.and}</span>}
              <span>{st.filters.before}</span>
              <select
                className="select b"
                aria-label="组内关系"
                value={b.mode}
                onChange={(e) => {
                  const mode = e.target.value as "all" | "any";
                  edit((d) => {
                    if (b.group !== null) (d.filters![b.group] as GroupSpec).mode = mode;
                    else if (mode === "any") {
                      const idx = b.items.map((i) => i.path[1] as number);
                      const conds = idx.map((i) => d.filters![i] as ConditionSpec);
                      d.filters!.splice(idx[0]!, idx.length, { name: uniqueName("条件组", namesIn(d)), mode: "any", conditions: conds as [ConditionSpec, ...ConditionSpec[]] });
                    }
                  });
                }}
              >
                <option value="all">{st.filters.all}</option>
                <option value="any">{st.filters.any}</option>
              </select>
              <span>{st.filters.after}</span>
              {list.length > 1 && (
                <button
                  type="button"
                  className="btn sm ghost push"
                  onClick={() =>
                    edit((d) => {
                      const idx = b.group !== null ? [b.group] : b.items.map((i) => i.path[1] as number);
                      d.filters!.splice(idx[0]!, idx.length);
                      ifLost(ADD);
                    })
                  }
                >
                  {st.filters.removeGroup}
                </button>
              )}
            </div>
            {b.items.map(({ path, c }) => (
              <CondRow
                key={path.join(".")}
                path={path}
                c={c}
                any={any}
                inGroup={b.group !== null}
                setHl={setHl}
                errors={errsAt(errors, path)}
                hl={hl === c.name || (any && hl === groupStep)}
                taken={namesIn(spec)}
                update={(fn) => edit((d) => fn(at(d, path)))}
                remove={() =>
                  edit((d) => {
                    if (path.length === 2) d.filters!.splice(path[1] as number, 1);
                    else {
                      const g = d.filters![path[1] as number] as GroupSpec;
                      if (g.conditions.length === 1) d.filters!.splice(path[1] as number, 1);
                      else g.conditions.splice(path[3] as number, 1);
                    }
                    ifLost(ADD);
                  })
                }
              />
            ))}
            <div className="row">
              <button type="button" className="btn sm card-btn" data-add aria-expanded={adding === bi} onClick={() => setAdding(adding === bi ? null : bi)}>
                {st.filters.add}
              </button>
              {addFormula(bi)}
            </div>
            {adding === bi && addPanel(bi)}
          </div>
        );
      })}
      <button
        type="button"
        className="btn sm soft"
        style={{ alignSelf: "flex-start" }}
        onClick={() =>
          edit((d) => {
            const row: Row = { custom: false, metric: { kind: "change", n: 20 }, mode: "gt", dir: "high", value: "0", unit: "percent" };
            const names = namesIn(d);
            const c: ConditionSpec = { name: uniqueName(autoName(row), names), expr: writeCondition(row)! };
            names.add(c.name);
            d.filters = [...(d.filters ?? []), { name: uniqueName("条件组", names), mode: "any", conditions: [c] }];
          })
        }
      >
        {st.filters.addGroup}
      </button>
      <span className="note">{st.filters.note}</span>
    </section>
  );
}

interface CondProps {
  path: Loc;
  c: ConditionSpec;
  any: boolean;
  inGroup: boolean;
  setHl: (step: string | null) => void;
  errors: Err[];
  hl: boolean;
  taken: Set<string>;
  update: (fn: (c: ConditionSpec) => void) => void;
  remove: () => void;
}

function CondRow({ path, c, errors, hl, setHl, taken, update, remove }: CondProps) {
  const indicators = useIndicators();
  const row = readCondition(c.expr);
  const info = row.custom ? undefined : indicators.byKey.get(metricKey(row.metric));
  const off = c.enabled === false;
  const auto = autoName(row);
  const named = !isAuto(c.name, auto);
  // Rewrite the expression, and the name when it was automatic, keeping names unique.
  const writeExpr = (expr: ConditionSpec["expr"]) =>
    update((x) => {
      const wasAuto = isAuto(x.name, autoName(readCondition(x.expr)));
      x.expr = expr;
      if (wasAuto) {
        const others = new Set(taken);
        others.delete(x.name);
        x.name = uniqueName(autoName(readCondition(expr)), others);
      }
    });
  const write = (next: Exclude<Row, { custom: true }>) => {
    const expr = writeCondition(next);
    if (expr !== null) writeExpr(expr);
  };
  let hint = "";
  if (!row.custom && (row.mode === "topn" || row.mode === "toppct")) {
    const side = row.dir === "high" ? st.filters.high : st.filters.low;
    hint = st.filters.rankBase(side, row.mode === "topn" ? st.filters.topN(row.value) : st.filters.topPct(row.value));
  } else if (info) hint = `${info.label}：${info.help}`;
  return (
    <div
      id={`loc-${path.join("-")}`}
      data-step={c.name}
      className={`cond ${hl ? "hl" : ""} ${errors.length ? "has-err" : ""} ${off ? "off" : ""}`}
      onMouseEnter={() => setHl(c.name)}
      onMouseLeave={() => setHl(null)}
    >
      <div className="cond-grid">
        <input type="checkbox" checked={!off} aria-label={st.filters.enable} onChange={() => update((x) => void (x.enabled = off ? true : false))} />
        {row.custom ? (
          <div className="cond-formula">
            <ExprFormula expr={c.expr} role="condition" label={st.filters.custom} onCommit={writeExpr} />
          </div>
        ) : (
          <>
            <div className="row nowrap">
              <MetricSelect className="grow" label={st.filters.field} value={row.metric} onChange={(m) => write({ ...row, metric: m, unit: metricUnit(m), value: row.mode === "gt" || row.mode === "lt" ? "0" : row.value })} />
              <select className="select" style={{ width: 112 }} aria-label={st.filters.mode} value={row.mode} onChange={(e) => {
                const mode = e.target.value as Mode;
                const value = mode === "topn" ? (Number(row.value) >= 1 && row.mode !== "gt" && row.mode !== "lt" ? row.value : "50") : mode === "toppct" ? (Number(row.value) > 0 && Number(row.value) <= 100 && row.mode === "toppct" ? row.value : "30") : row.mode === mode ? row.value : "0";
                write({ ...row, mode, value });
              }}>
                {(["gt", "lt", "topn", "toppct"] as const).map((m) => (
                  <option key={m} value={m}>
                    {st.filters.modes[m]}
                  </option>
                ))}
              </select>
            </div>
            <div className="row nowrap">
              {(row.mode === "topn" || row.mode === "toppct") && (
                <select className="select" style={{ width: 76 }} aria-label={st.filters.dir} value={row.dir} onChange={(e) => write({ ...row, dir: e.target.value as "high" | "low" })}>
                  <option value="high">{st.filters.high}</option>
                  <option value="low">{st.filters.low}</option>
                </select>
              )}
              <NumInput aria-label={st.filters.value} style={{ width: 64 }} value={Number(row.value)} onValue={(v) => v !== null && write({ ...row, value: String(v) })} />
              <span className="small muted">{row.mode === "topn" ? "只" : row.mode === "toppct" ? "%" : UNIT_TEXT[row.unit]}</span>
            </div>
          </>
        )}
        <div className="row nowrap push">
          {off && <span className="tag">{st.filters.off}</span>}
          <button type="button" className="icon-btn" aria-label={st.filters.remove} onClick={remove}>
            ×
          </button>
        </div>
      </div>
      <div className="cond-meta">
        {hint && <span>{hint}</span>}
        <span className="row nowrap">
          {st.filters.name}
          <input
            className="name-input"
            aria-label={st.filters.name}
            defaultValue={c.name}
            key={c.name}
            onBlur={(e) => {
              const v = e.target.value.trim();
              if (!v || v === c.name) return;
              const others = new Set(taken);
              others.delete(c.name);
              update((x) => void (x.name = uniqueName(v, others)));
            }}
          />
          （{named ? st.filters.nameHand : st.filters.nameAuto}）
        </span>
      </div>
      <ErrText errors={errors} />
    </div>
  );
}

/* ---------- 3 · factors ---------- */

export function FactorsCard({ spec, edit, errors, shares }: EditorProps & { shares: Record<string, number> | null }) {
  const factors = spec.factors ?? [];
  const up = (i: number, fn: (f: FactorSpec) => void) => edit((d) => fn(d.factors![i]!));
  const errs = errsAt(errors, ["factors"]);
  const factorExample = useExample("factor");
  const { card, to, ifLost } = useNextFocus();
  return (
    <section ref={card} id="loc-factors" data-section="factors" tabIndex={-1} className={`card ${errs.some((e) => e.loc.length === 1) ? "has-err" : ""}`} aria-label="排名打分">
      <div className="card-head">
        <h2>{st.factors.title}</h2>
        <Help text={st.help.factors} />
      </div>
      {factors.length === 0 && <span className="note">{st.factors.empty}</span>}
      {factors.length > 0 && (
        <div className="factor-grid">
          <span className="head" />
          <span className="head">{st.factors.metric}</span>
          <span className="head">{st.factors.prefer}</span>
          <span className="head r">{st.factors.weight}</span>
          <span className="head r">{st.factors.share}</span>
          <span className="head" />
          {factors.map((f, i) => {
            const m = factorMetric(f);
            const fe = errsAt(errors, ["factors", i]);
            const share = shares?.[f.name];
            return (
              <div key={i} id={`loc-factors-${i}`} className={`factor-row ${f.enabled === false ? "off" : ""} ${fe.length ? "has-err" : ""}`}>
                <input type="checkbox" aria-label={st.factors.on} checked={f.enabled !== false} onChange={() => up(i, (x) => void (x.enabled = f.enabled === false))} />
                <div className="col tight">
                  {m ? (
                    <MetricSelect
                      label={st.factors.metric}
                      value={m}
                      onChange={(next) =>
                        edit((d) => {
                          const x = d.factors![i]!;
                          const wasAuto = isAuto(x.name, metricName(m));
                          x.expr = exprOf(metricForm(next));
                          if (wasAuto) {
                            const others = namesIn(d);
                            others.delete(x.name);
                            x.name = uniqueName(metricName(next), others);
                          }
                        })
                      }
                    />
                  ) : (
                    <ExprFormula expr={f.expr} role="factor" label={st.factors.formula} onCommit={(e) => up(i, (x) => void (x.expr = e))} />
                  )}
                  <span className="row nowrap tiny muted">
                    {st.factors.name}
                    <input
                      className="name-input"
                      aria-label={st.factors.name}
                      defaultValue={f.name}
                      key={f.name}
                      onBlur={(e) => {
                        const v = e.target.value.trim();
                        if (!v || v === f.name) return;
                        edit((d) => {
                          const others = namesIn(d);
                          others.delete(f.name);
                          d.factors![i]!.name = uniqueName(v, others);
                        });
                      }}
                    />
                  </span>
                </div>
                <div className="seg" role="group" aria-label={st.factors.prefer}>
                  <button type="button" aria-pressed={(f.prefer ?? "high") === "high"} onClick={() => up(i, (x) => void (x.prefer = "high"))}>
                    {st.factors.high}
                  </button>
                  <button type="button" aria-pressed={f.prefer === "low"} onClick={() => up(i, (x) => void (x.prefer = "low"))}>
                    {st.factors.low}
                  </button>
                </div>
                <NumInput aria-label={st.factors.weight} style={{ width: 64, justifySelf: "end" }} value={f.weight ?? 1} onValue={(v) => v !== null && up(i, (x) => void (x.weight = v))} />
                <span className="num r">{share === undefined || f.enabled === false ? "—" : `${Math.round(share * 100)}%`}</span>
                <button type="button" className="icon-btn" aria-label={st.factors.remove} onClick={() => {
                  edit((d) => void d.factors!.splice(i, 1));
                  ifLost(ADD);
                }}>
                  ×
                </button>
                <ErrText errors={fe} />
              </div>
            );
          })}
        </div>
      )}
      <ErrText errors={errs.filter((e) => e.loc.length === 1)} />
      <button
        type="button"
        className="btn sm soft"
        style={{ alignSelf: "flex-start" }}
        data-add
        onClick={() => {
          edit((d) => {
            const m = nextFactor(d.factors ?? []);
            d.factors = [...(d.factors ?? []), { name: uniqueName(metricName(m), namesIn(d)), expr: exprOf(metricForm(m)), prefer: m.kind === "volatility" ? "low" : "high", weight: 1 }];
          });
          to(".factor-row:last-child .tight :is(select, button)");
        }}
      >
        {st.factors.add}
      </button>
      {factorExample && (
        <button
          type="button"
          className="btn sm soft"
          style={{ alignSelf: "flex-start" }}
          onClick={() => {
            edit((d) => void (d.factors = [...(d.factors ?? []), { name: uniqueName(st.factors.formula, namesIn(d)), expr: formulaExpr(factorExample.text, factorExample.period), prefer: "high", weight: 1 }]));
            to(".factor-row:last-child textarea");
          }}
        >
          {st.factors.addFormula}
        </button>
      )}
    </section>
  );
}

/* ---------- 4 · trading ---------- */

/** unread: said in the schedule's place when it did not read. */
export function TradeCard({ spec, edit, errors, schedule, unread }: EditorProps & { schedule: Schedule | null; unread: React.ReactNode }) {
  const L = useLabels();
  const weightExample = useExample("formula");
  const [adv, setAdv] = useState(false);
  // The backend takes a weight formula only with weighting "formula": another weighting drops it from the strategy,
  // and it is kept here for choosing 公式 again.
  const [formula, setFormula] = useState(spec.formula ?? null);
  const weigh = (weighting: "equal" | "score") => {
    if (spec.formula) setFormula(spec.formula);
    edit((d) => {
      d.weighting = weighting;
      d.formula = null;
    });
  };
  const n = spec.top_n ?? 0;
  const k = spec.hold_rank && spec.hold_rank > n ? spec.hold_rank : n;
  const m = spec.backups ?? 0;
  const span = Math.max(k, n + m) + Math.max(5, Math.round(n * 0.3));
  const w = (x: number) => `${((x / Math.max(1, span)) * 100).toFixed(1)}%`;
  const every = spec.every ?? 1;
  const period = spec.period ?? "week";
  const field = (key: keyof StrategySpec, label: ReactNode, body: ReactNode, note?: string) => {
    const errs = errsAt(errors, [key]);
    return (
      <div id={`loc-${key}`} className={`tfield ${errs.length ? "has-err" : ""}`}>
        <span className="row small">
          {label}
          {body}
        </span>
        {note && <span className="note">{note}</span>}
        <ErrText errors={errs} />
      </div>
    );
  };
  return (
    <section className="card" data-section="trade" tabIndex={-1} aria-label="交易与仓位">
      <div className="card-head">
        <h2>{st.trade.title}</h2>
        <Help text={st.help.trade} />
      </div>
      <div className="row">
        {field("top_n", st.trade.hold, <><NumInput aria-label={st.trade.hold} style={{ width: 60 }} value={spec.top_n ?? null} onValue={(v) => edit((d) => void (d.top_n = v))} />{st.trade.holdUnit}</>)}
        {field("backups", st.trade.backups, <><NumInput aria-label={st.trade.backups} style={{ width: 60 }} value={spec.backups ?? 0} onValue={(v) => edit((d) => void (d.backups = v ?? 0))} />{st.trade.holdUnit}</>)}
        {field("hold_rank", st.trade.holdRank, <><NumInput aria-label={st.trade.holdRank} style={{ width: 60 }} value={spec.hold_rank ?? null} onValue={(v) => edit((d) => void (d.hold_rank = v))} />{st.trade.holdRankAfter}</>, st.trade.holdRankNote(spec.top_n ?? null))}
      </div>
      {n > 0 && (
        <div className="axis" aria-hidden="true">
          <div className="axis-bar">
            <span style={{ width: w(n), background: "var(--inv)", color: "var(--on-inv)" }}>{st.trade.axisBuy(n)}</span>
            {k > n && <span style={{ width: w(k - n), background: "var(--chip)" }}>{st.trade.axisKeep(n + 1, k)}</span>}
            <span style={{ flex: 1, background: "var(--soft)", color: "var(--muted)" }}>{st.trade.axisSell}</span>
            {m > 0 && (
              <span className="axis-backup" style={{ left: w(n), width: w(m) }}>
                {st.trade.axisBackup(n + 1, n + m)}
              </span>
            )}
          </div>
          <div className="axis-ticks">
            <span>{st.trade.tick(1)}</span>
            <span>{st.trade.tick(span)}</span>
          </div>
        </div>
      )}
      {n > 0 && <span className="small sub">{st.trade.axisText(n, k, m)}</span>}
      {field(
        "every",
        st.trade.every,
        <>
          <NumInput aria-label="每几期" style={{ width: 48 }} value={every} onValue={(v) => v !== null && edit((d) => void (d.every = v))} />
          <select className="select" aria-label={st.trade.period} value={period} onChange={(e) => edit((d) => void (d.period = e.target.value as typeof period))}>
            {(["day", "week", "month"] as const).map((p) => (
              <option key={p} value={p}>
                {st.trade.periods[p]}
              </option>
            ))}
          </select>
          ，{period === "day" ? (every === 1 ? st.trade.daily : st.trade.everyN(every)) : st.trade.lastDay}，{st.trade.fill}
        </>,
      )}
      {unread}
      {schedule && schedule.days.length > 0 && (
        <span className="small sub">
          {st.trade.nextDays}
          {schedule.days.map((d) => cnDate(d.date)).join("、")}
          {schedule.days.some((d) => d.source === "estimated") && L.help("day_sources", "estimated") && <span className="muted">（{L.help("day_sources", "estimated")}）</span>}
        </span>
      )}
      {period === "day" && every <= 2 && <span className="warnbox">{st.trade.freqWarn}</span>}
      {field(
        "weighting",
        st.trade.weighting,
        <div className="seg" role="group" aria-label={st.trade.weighting}>
          <button type="button" aria-pressed={(spec.weighting ?? "equal") === "equal"} onClick={() => weigh("equal")}>
            {st.trade.equal}
          </button>
          <button type="button" aria-pressed={spec.weighting === "score"} onClick={() => weigh("score")}>
            {st.trade.score}
          </button>
          <button
            type="button"
            aria-pressed={spec.weighting === "formula"}
            disabled={spec.weighting !== "formula" && !formula && !weightExample}
            onClick={() =>
              edit((d) => {
                d.weighting = "formula";
                d.formula ??= formula ?? (weightExample ? formulaExpr(weightExample.text, weightExample.period) : null);
              })
            }
          >
            {st.trade.formula}
          </button>
        </div>,
        spec.weighting === "formula" ? st.trade.formulaNote : undefined,
      )}
      {spec.weighting === "formula" && spec.formula && (
        <div id="loc-formula" className="col tight">
          <ExprFormula expr={spec.formula} role="formula" label={st.trade.formulaLabel} onCommit={(e) => edit((d) => void (d.formula = e))} />
          <ErrText errors={errsAt(errors, ["formula"])} />
        </div>
      )}
      {field("max_weight", st.trade.cap, <><NumInput aria-label={st.trade.cap} style={{ width: 60 }} value={spec.max_weight ?? null} scale={0.01} onValue={(v) => edit((d) => void (d.max_weight = v))} />{st.trade.pct}</>)}
      <button type="button" className="link small" style={{ alignSelf: "flex-start", border: 0, background: "none", padding: 0 }} aria-expanded={adv} onClick={() => setAdv(!adv)}>
        {st.trade.adv} {adv ? "▾" : "▸"}
      </button>
      {adv && (
        <>
          {field("band", st.trade.band, <><NumInput aria-label={st.trade.band} style={{ width: 60 }} value={spec.band ?? null} scale={0.01} onValue={(v) => edit((d) => void (d.band = v))} />{st.trade.pct}</>, st.trade.bandNote)}
          {field("anchor", st.trade.anchor, <input className="input" type="date" aria-label={st.trade.anchor} value={spec.anchor ?? ""} onChange={(e) => edit((d) => void (d.anchor = e.target.value || null))} />)}
        </>
      )}
    </section>
  );
}

export { isGroup };
