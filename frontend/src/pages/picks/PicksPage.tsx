// 选股: one decision day of a saved strategy or of the strategy page's draft (wequant screen). Temporary changes to
// the scope and the factor weights make an "未保存的变体" that can be reset or saved as a new strategy. Every number
// is the backend's; the page selects and lays out.
import { Stock } from "../../components/Stock";
import { keepPreviousData } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, useState } from "react";
import { commandOf, useCall, useCallMutation } from "../../api/client";
import { IndexSeg, scopeOf } from "../../components/IndexSeg";
import { fromPool, PoolPicker } from "../strategy/PoolPicker";
import type { ScreenResult, ScreenRow, StrategySpec } from "../../api/types.gen";
import { Command } from "../../components/Command";
import { ExportTable } from "../../components/ExportTable";
import { MarketNote, ofMarketDay } from "../../components/MarketNote";
import { TooFew } from "../../components/TooFew";
import { VirtualTable } from "../../components/VirtualTable";
import { Problem, ReadFailed } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { WarningNote } from "../../components/WarningText";
import { pct, show } from "../../format";
import { useLabels, type LabelBook } from "../../labels";
import { useKept } from "../../kept";
import { href, type Route } from "../../router";
import { byNewer, countOf, unreadableName, unreadableOf } from "../../strategy/unreadable";
import { hundred, type Table } from "../../table/csv";
import { tx } from "../../text";
import { useUi } from "../../ui";
import { stepName } from "../strategy/Preview";
import { st } from "../strategy/text";
import { picksByHoldings } from "../../strategy/held";
import { Holdings } from "./Holdings";
import { PeriodTag } from "../../components/PeriodTag";
import { MiniK } from "./MiniK";
import { ChainView } from "../../components/ChainView";
import { why } from "../../strategy/why";
import { activeOf, archivedOf, EVERY } from "../../strategy/archived";
import { lastOr } from "../../strategy/last";
import { draftGap, readPageDraft } from "../../strategy/pageDraft";
import { addPriceFloor, hasPriceFloor, PRICE_FLOOR } from "../../strategy/priceFloor";
import { nameToCopy } from "../../strategy/savedName";

type PicksRoute = Extract<Route, { page: "picks" }>;
const ROLE_STEP = { target: "targets", backup: "backups", none: "scored" } as const;

export function PicksPage({ route }: { route: PicksRoute }) {
  const ui = useUi();
  const L = useLabels();
  const list = useCall("strategy_list", EVERY);
  const active = activeOf(list.data);
  const stored = readPageDraft();
  // What is computed is what the selector shows: the draft when asked for, or when nothing is saved yet.
  const useDraft = !!stored && (route.draft || (!route.id && list.isSuccess && active.length === 0));
  const d = useDraft ? stored : null;
  const id = useDraft ? null : (route.id ?? lastOr(active));
  const nothing = list.isSuccess && active.length === 0 && !stored && !route.id;
  const unreadable = unreadableOf(list.data);
  const unreadableIn = unreadable.find((u) => u.id === id);
  const archivedIn = archivedOf(list.data).find((s) => s.id === id);
  // Only with something to pick from: without it the page shows no decision day.
  const calendar = useCall("data_calendar", id || d ? {} : null);
  const saved = useCall("strategy_show", id ? { id, n: route.n } : null);
  // What the selector says of a strategy it has no option for.
  const unlisted = archivedIn
    ? tx.archivedOption(archivedIn.name)
    : unreadableIn
      ? tx.unreadable.option(unreadableName(unreadableIn), byNewer(unreadableIn))
      : list.isPending
        ? tx.app.loading
        : list.isError
          ? (saved.data?.name ?? "（策略没有读出来）")
          : "（没有这个策略）";
  const base: StrategySpec | null = d?.spec ?? saved.data?.strategy ?? null;
  const baseName = d?.name ?? saved.data?.name ?? "";
  const [variant, setVariant] = useState<StrategySpec | null>(null);
  const [tweak, setTweak] = useState(false);
  const [custom, setCustom] = useState(false);
  const [date, setDate] = useState(route.date ?? "");
  // Back or forward to another strategy or day: the form says that one, without what was changed for the last.
  const at = [route.id, route.draft, route.n, route.date].join();
  const [shown, setShown] = useState(at);
  if (shown !== at) {
    setShown(at);
    setDate(route.date ?? "");
    setVariant(null);
  }
  const [step, setStep] = useKept<string | null>("step", null);
  const [code, setCode] = useKept<string | null>("code", null);
  const spec = variant ?? base;
  // A draft not complete yet is not sent (the backend would refuse it): the page says what is missing instead.
  const gap = d ? draftGap(variant ? { ...d, spec: variant, errors: undefined } : d) : null;
  const subject = gap ? null : variant || d ? (spec ? { strategy: spec } : null) : id ? { saved: { id, n: route.n } } : null;
  // Where the picks depend on what is held, the backend simulates the holdings (S4.2), which also says what to sell.
  const simulate = !!spec && picksByHoldings(spec);
  const request = subject ? { ...subject, date: route.date, ...(simulate ? { simulate: { start: null } } : {}) } : null;
  const screen = useCall("screen", request, { placeholderData: keepPreviousData });
  const save = useCallMutation("strategy_save", ["strategy_list"]);
  const r = screen.data;
  // That nothing was picked is said where the picks would be, with what to do.
  const warnings = (r?.warnings ?? []).filter((w) => w.code !== "no_picks" && !ofMarketDay(w));
  const name = variant ? `${baseName}（变体）` : baseName;

  const go = (opts: { id?: string | null; draft?: boolean; date?: string | null }) => {
    setVariant(null);
    setStep(null);
    setCode(null);
    location.hash = href.picks({ id: opts.id ?? null, draft: opts.draft, date: opts.date === undefined ? route.date : opts.date });
  };
  const edit = (fn: (s: StrategySpec) => void) => {
    if (!spec) return;
    const next = structuredClone(spec);
    fn(next);
    setVariant(next);
  };
  if (nothing)
    return (
      <main className="page">
        <StatusBar />
        <section className="card" aria-label="选股设置">
          <div className="empty">
            <span>{unreadable.length > 0 ? tx.unreadable.all(...countOf(unreadable)) : "还没有策略。先在策略页新建一个策略，这里就能看到它在某一天选出的股票。"}</span>
            <a className="btn push" href={unreadable.length > 0 ? href.strategy(null, true) : href.newStrategy()}>
              {unreadable.length > 0 ? tx.unreadable.why : "去策略页新建"}
            </a>
          </div>
        </section>
      </main>
    );

  return (
    <main className="page">
      <StatusBar />
      <section className="card" aria-label="选股设置">
        <div className="row picks-bar">
          <label className="field">
            策略
            <select className="select" aria-label="策略" value={useDraft ? "__draft" : (id ?? "")} onChange={(e) => (e.target.value === "__draft" ? go({ draft: true }) : go({ id: e.target.value }))}>
              {stored && <option value="__draft">策略页的草稿：{stored.name}</option>}
              {/* A strategy the list does not have (deleted, archived, from elsewhere, its files not read), or a list not
                  read (yet): the selector says so, or it would show the draft, which is not what is picked from. */}
              {!useDraft && !active.some((s) => s.id === id) && <option value={id ?? ""}>{unlisted}</option>}
              {active.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            决策日
            <input
              className="input"
              type="date"
              aria-label="决策日"
              value={date || route.date || calendar.data?.last || ""}
              min={calendar.data?.first ?? undefined}
              max={calendar.data?.last ?? undefined}
              onChange={(e) => setDate(e.target.value)}
            />
          </label>
          {calendar.isError && <span className="small warn-text">交易日历没有读出来，不知道能选哪些日期；留空就按数据的最新一天选股。</span>}
          <button type="button" className="btn acc" disabled={!!gap || (!id && !useDraft)} onClick={() => go({ id, draft: useDraft, date: date || null })}>
            选股
          </button>
          <button type="button" className="btn soft" aria-pressed={tweak} disabled={!!gap || !spec} onClick={() => setTweak(!tweak)}>
            临时调整
          </button>
          {variant && (
            <>
              <span className="state dirty">未保存的变体</span>
              <button type="button" className="btn sm soft" onClick={() => setVariant(null)}>
                还原
              </button>
              <button
                type="button"
                className="btn sm"
                onClick={() =>
                  save.mutateAsync({ strategy: variant, name: `${nameToCopy(baseName, d ? d.id : id, st.newName)}（变体）` }).then(
                    (v) => void (location.hash = href.strategy(v.id)),
                    () => undefined,
                  )
                }
              >
                另存为新策略
              </button>
            </>
          )}
        </div>
        {tweak && spec && !gap && (
          <div className="inner tweak">
            <span className="small b">换个范围</span>
            <IndexSeg
              label="范围"
              value={custom && !spec.pool?.stocks ? "stocks" : scopeOf(spec.pool)}
              onChange={(c) => {
                setCustom(c === "stocks");
                if (c !== "stocks") edit((s) => void (s.pool = { ...(s.pool ?? {}), stocks: null, index: (c === "all" ? null : c) as never }));
              }}
            />
            {(custom || !!spec.pool?.stocks) && <PoolPicker pool={spec.pool} editable={false} apply={(p) => edit((s) => void (s.pool = fromPool(s.pool, p)))} />}
            <label className="row small">
              <input
                type="checkbox"
                checked={spec.pool?.exclude_delisting ?? false}
                onChange={(e) => edit((s) => void (s.pool = { ...(s.pool ?? {}), exclude_delisting: e.target.checked }))}
              />
              {L.of("pool_items", "exclude_delisting") || "剔除退市整理期"}：{L.help("pool_items", "exclude_delisting") || "退市前最后一段交易日（简称里带“退”）的股票不参与"}
            </label>
            {!hasPriceFloor(spec) && (
              <button type="button" className="btn sm soft" style={{ alignSelf: "flex-start" }} onClick={() => edit(addPriceFloor)}>
                加上条件：{PRICE_FLOOR}
              </button>
            )}
            <span className="small b">因子权重</span>
            {(spec.factors ?? []).map((f, i) => (
              <label key={f.name} className="row small">
                <span style={{ minWidth: 120 }}>{f.name}</span>
                <input type="range" min={0} max={10} step={1} value={f.weight ?? 1} aria-label={`${f.name} 权重`} onChange={(e) => edit((s) => void (s.factors![i]!.weight = Number(e.target.value)))} />
                <span className="num">{f.weight ?? 1}</span>
              </label>
            ))}
            <span className="note">临时调整只影响这次选股；可以另存为新策略。</span>
          </div>
        )}
        {save.isError && <Problem error={save.error} />}
        {/* No strategy list or calendar: nothing to pick from, and 选股 has nothing to compute. */}
        <ReadFailed of={[list, calendar]} />
        {ui.dev && r && (
          <div className="dev-row">
            <span>
              数据版本 {r.data_version_name} · 内容哈希 {r.strategy_hash}
            </span>
            <Command command={commandOf("screen", request)} label="复制选股命令" />
          </div>
        )}
      </section>
      {gap && (
        <section className="card" aria-label="结果">
          <div className="empty">
            <span className="col tight">
              <span className="b">{gap.title}</span>
              <span className="small sub">{gap.text}</span>
            </span>
            <a className="btn push" href={gap.fix}>
              去策略页
            </a>
          </div>
        </section>
      )}
      {screen.isError && <Problem error={screen.error} />}
      {r && warnings.length > 0 && (
        <div className="notes-line">
          {warnings.map((w, i) => (
            <span key={i} className="warnbox">
              <WarningNote w={w} />
            </span>
          ))}
        </div>
      )}
      <MarketNote of={r} />
      {r?.holdings && <Holdings h={r.holdings} date={r.date} pick={setCode} name={name} />}
      {r && (
        <div className={`picks-layout ${screen.isFetching ? "pending" : ""}`}>
          <Funnel r={r} step={step} setStep={(s) => setStep(s === step ? null : s)} />
          <section className="card picks-main" aria-label="结果">
            {step ? <Rejects r={r} step={step} back={() => setStep(null)} pick={setCode} spec={spec} name={name} /> : <Scored r={r} pick={setCode} spec={spec} name={name} code={code} />}
          </section>
          {code && subject && <Side code={code} date={r.date} subject={subject} spec={spec} row={r.rows.find((x) => x.code === code) ?? null} close={() => setCode(null)} />}
        </div>
      )}
    </main>
  );
}

function Funnel({ r, step, setStep }: { r: ScreenResult; step: string | null; setStep: (s: string) => void }) {
  const L = useLabels();
  const top = r.funnel[0]?.left || 1;
  const outs = useMemo(() => {
    const m = new Map<string, number>();
    for (const x of r.rejects) m.set(x.step, (m.get(x.step) ?? 0) + 1);
    return m;
  }, [r.rejects]);
  return (
    <section className="card picks-funnel" aria-label="漏斗">
      <div className="card-head">
        <h2>漏斗 · {r.date}</h2>
        <span className="push small muted">剩余 · 剔除</span>
      </div>
      <ol className="funnel">
        {r.funnel.map((s, i) => {
          const n = s.left ?? s.passed;
          const out = outs.get(s.step) ?? 0;
          return (
            <li key={`${s.step}/${i}`} className={s.chain ? "" : "off-chain"}>
              <button type="button" aria-pressed={step === s.step} disabled={out === 0} onClick={() => setStep(s.step)}>
                <span className="funnel-name">
                  <span className="funnel-line">
                    <span className="funnel-text">
                      {s.chain ? "" : "└ "}
                      {stepName(s.step, s.kind, L.of)}
                    </span>
                    <PeriodTag value={r.periods?.[s.step]} />
                  </span>
                </span>
                <span className="funnel-bar">
                  <span style={{ width: `${Math.max(1, (n / top) * 100)}%` }} />
                </span>
                <span className="num b">{show(n)}</span>
                <span className="num funnel-out">{out ? `−${show(out)}` : ""}</span>
              </button>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

const roleName = (x: ScreenRow, L: LabelBook) => (x.role === "none" ? "有分未入选" : L.of("funnel_kinds", ROLE_STEP[x.role]));

/** Every stock with a score: what its factors and conditions read, in full. */
function scoredTable(r: ScreenResult, L: LabelBook): Table {
  const factors = r.rows[0]?.factors.map((f) => f.name) ?? [];
  const conditions = [...new Set(r.rows.flatMap((x) => Object.keys(x.values)))];
  const byFormula = r.rows.some((x) => x.formula !== null);
  return {
    head: ["名次", "代码", "名称", "角色", "综合分", ...factors.flatMap((f) => [`${f} 值`, `${f} 百分位`, `${f} 贡献`]), ...conditions.map((c) => `“${c}”的值（原始数）`), ...(byFormula ? ["权重公式的值"] : []), "目标权重（%）", "触顶"],
    rows: r.rows.map((x) => [
      x.rank,
      x.code,
      x.name,
      roleName(x, L),
      hundred(x.score),
      ...x.factors.flatMap((f) => [f.value, hundred(f.pct), hundred(f.contribution)]),
      ...conditions.map((c) => x.values[c]),
      ...(byFormula ? [x.formula] : []),
      hundred(x.weight),
      x.capped,
    ]),
  };
}

/** Every stock left out, at whatever step, and why. */
function rejectsTable(r: ScreenResult, spec: StrategySpec | null, L: LabelBook): Table {
  return { head: ["代码", "名称", "被剔除在", "实际值和要求", "实际值（原始数）"], rows: r.rejects.map((x) => [x.code, x.name, stepName(x.step, x.kind, L.of), why(x, spec, r), x.value]) };
}

function Scored({ r, pick, spec, name, code }: { r: ScreenResult; pick: (c: string) => void; spec: StrategySpec | null; name: string; code: string | null }) {
  const L = useLabels();
  const capped = r.rows.some((x) => x.capped);
  const picked = r.rows.filter((x) => x.role === "target").length;
  const columns = useMemo<ColumnDef<ScreenRow, unknown>[]>(() => {
    const right = { className: "num r" };
    return [
      { header: "名次", accessorKey: "rank", meta: { className: "num muted" } },
      { header: "股票", id: "code", cell: (c) => <Stock code={c.row.original.code} name={c.row.original.name} to={href.stock(c.row.original.code, { date: r.date, from: "picks" })} /> },
      { header: "角色", id: "role", cell: (c) => <span className={`role ${c.row.original.role}`}>{roleName(c.row.original, L)}</span> },
      { header: "综合分", id: "score", meta: right, cell: (c) => (c.row.original.score * 100).toFixed(1) },
      ...(r.rows[0]?.factors ?? []).map(
        (f, i): ColumnDef<ScreenRow, unknown> => ({
          header: `${f.name} 贡献`,
          id: `factor/${i}`,
          meta: { className: "num r muted" },
          cell: (c) => ((c.row.original.factors[i]?.contribution ?? 0) * 100).toFixed(1),
        }),
      ),
      {
        header: "目标权重",
        id: "weight",
        meta: right,
        cell: (c) => (
          <>
            {c.row.original.weight === null ? "—" : pct(c.row.original.weight, 1)}
            {c.row.original.capped && (
              <span className="tag" title="被单股上限截过">
                触顶
              </span>
            )}
          </>
        ),
      },
    ];
  }, [r, L]);
  return (
    <>
      <div className="card-head">
        <h2>有分股票 {show(r.rows.length)} 只</h2>
        <span className="small muted">按综合分排序；点一行看因子明细和判断链</span>
        {r.rows.length > 0 && <ExportTable name={[name, "选股", r.date]} table={() => scoredTable(r, L)} />}
      </div>
      {r.rows.length === 0 && (
        <div className="empty">
          <span>这一天没有股票通过全部条件。看看左边漏斗里哪一级剔除得最多，再去策略页放宽那一条。</span>
          <a className="btn push" href={href.strategy()}>
            去策略页调整
          </a>
        </div>
      )}
      {spec && <TooFew spec={spec} picked={picked} />}
      {r.rows.length > 0 && <VirtualTable rows={r.rows} columns={columns} rowKey={(x) => x.code} onRow={(x) => pick(x.code)} selected={code} height={560} label="有分股票" keep={r.date} />}
      {capped && <span className="note">标“触顶”的股票被单股上限截过，截下的部分留作现金。</span>}
    </>
  );
}

function Rejects({ r, step, back, pick, spec, name }: { r: ScreenResult; step: string; back: () => void; pick: (c: string) => void; spec: StrategySpec | null; name: string }) {
  const L = useLabels();
  const rows = useMemo(() => r.rejects.filter((x) => x.step === step).map((x) => ({ ...x, why: why(x, spec, r) })), [r, step, spec]);
  const kind = rows[0]?.kind ?? "condition";
  // Some steps (剔除 ST, 剔除次新股, no bar) come with no value or requirement from the backend: no empty column then.
  const withReasons = rows.some((x) => x.why !== "");
  const columns = useMemo<ColumnDef<(typeof rows)[number], unknown>[]>(
    () => [
      { header: "股票", id: "code", cell: (c) => <Stock code={c.row.original.code} name={c.row.original.name} to={href.stock(c.row.original.code, { date: r.date, from: "picks" })} /> },
      {
        header: "被剔除在",
        id: "step",
        cell: (c) => (
          <>
            {stepName(c.row.original.step, c.row.original.kind, L.of)}
            <PeriodTag value={r.periods?.[c.row.original.step]} />
          </>
        ),
      },
      ...(withReasons ? [{ header: "实际值和要求", accessorKey: "why", meta: { className: "sub num" } }] : []),
    ],
    [r, L, withReasons],
  );
  return (
    <>
      <div className="card-head">
        <h2>
          被“{stepName(step, kind, L.of)}”剔除 {show(rows.length)} 只
          <PeriodTag value={r.periods?.[step]} />
        </h2>
        <button type="button" className="btn sm soft" onClick={back}>
          ← 回到有分股票
        </button>
        <ExportTable name={[name, "被剔除的股票", r.date]} table={() => rejectsTable(r, spec, L)} title="存成 CSV 文件，Excel 能直接打开；漏斗每一级剔除的股票都在里面" />
      </div>
      <VirtualTable rows={rows} columns={columns} rowKey={(x) => x.code} onRow={(x) => pick(x.code)} height={560} label="被剔除的股票" keep={`${r.date}/${step}`} />
    </>
  );
}

function Side({ code, date, subject, row, close, spec }: { code: string; date: string; subject: object; row: ScreenRow | null; close: () => void; spec: StrategySpec | null }) {
  const ui = useUi();
  const L = useLabels();
  const request = { ...subject, code, date };
  const ex = useCall("explain", request);
  const e = ex.data;
  return (
    <aside className="card picks-side" aria-label={code}>
      <div className="row">
        <span className="big"><Stock code={code} name={row?.name ?? ex.data?.name} /></span>
        {row && (
          <span className="small sub">
            {row.role === "none" ? "有分未入选" : L.of("funnel_kinds", ROLE_STEP[row.role])} · 第 {row.rank} 名
          </span>
        )}
        <button type="button" className="icon-btn push" aria-label={tx.common.close} onClick={close}>
          ×
        </button>
      </div>
      <MiniK code={code} end={date} />
      <div className="row small">
        <span className="muted">近 60 个交易日</span>
        <a className="link push" href={href.stock(code, { date, from: "picks" })}>
          打开个股页 ›
        </a>
      </div>
      {row && row.factors.length > 0 && (
        <div className="col tight">
          <span className="small b">因子</span>
          {row.factors.map((f) => (
            <div key={f.name} className="row small">
              <span>{f.name}</span>
              <span className="push muted num">
                值 {Number(f.value.toPrecision(4))} · 百分位 {(f.pct * 100).toFixed(0)} · 贡献 {(f.contribution * 100).toFixed(1)}
              </span>
            </div>
          ))}
        </div>
      )}
      <div className="col tight">
        <span className="small b">判断链</span>
        {ex.isPending && <span className="note">{tx.app.loading}</span>}
        {ex.isError && <Problem error={ex.error} />}
        {e && <ChainView e={e} spec={spec} />}
      </div>
      {ui.dev && (
        <Command command={commandOf("explain", request as never)} label="复制判断链命令" />
      )}
    </aside>
  );
}
