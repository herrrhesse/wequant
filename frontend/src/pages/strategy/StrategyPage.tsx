// The strategy page: a one-page editor (scope, filters, ranking, trading on the left; a live preview on the right),
// the change history drawer and "我的策略". Every edit re-checks the draft (strategy validate) and re-screens it on the
// latest trading day (about 300 ms after the last change); an older answer never replaces a newer one.
import { SellCard } from "./SellCard";
import { formulaTexts } from "../../strategy/formula";
import { keepPreviousData } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { commandOf, useCall } from "../../api/client";
import { ApiError, notPorted } from "../../api/http";
import type { StrategySpec, Warning } from "../../api/types.gen";
import { Problem, ReadFailedLine } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { SCOPE_WARNINGS } from "../../components/WarningText";
import { useDebounced } from "../../hooks";
import { useLabels } from "../../labels";
import { follows, setFollow } from "../../local";
import { href, type Route } from "../../router";
import { strategyLoc } from "../../strategy/locate";
import { activeOf, EVERY } from "../../strategy/archived";
import { PAGE_DRAFT as DRAFT, mendedDraft } from "../../strategy/pageDraft";
import { blank } from "../../strategy/model";
import { shownName } from "../../strategy/savedName";
import { unreadableOf } from "../../strategy/unreadable";
import { useUi } from "../../ui";
import { Archived } from "./Archived";
import { FactorsCard, FiltersCard, ScopeCard, TradeCard } from "./Editor";
import { ErrPlaces, OtherErrors, type Err } from "./ErrText";
import { History } from "./History";
import { MyStrategies } from "./MyStrategies";
import { Notes, openedNow } from "./Notes";
import { draftGeneration, leftOver, NewStrategy, startCodeDraft } from "./NewStrategy";
import { Preview } from "./Preview";
import { CodeEditor } from "./CodePage";
import { ImportDialog, PickOne, readForCode } from "./StrategyFiles";
import type { ImportPreview } from "../../api/types.gen";
import { askImport, askNewCode, hasUnsaved, setImported, setOpenedNote, useDragging, useDropTarget, useImportAsk, useNewCodeAsk, useUnsavedMark, useWindowFileDrop, type ImportAsk, type NewCodeAsk } from "../../strategy/fileDrop";
import { st } from "./text";
import { LAST, useSave } from "./useSave";

interface Origin {
  id: string;
  name: string;
  /** The version saved now: a restored older version has the same id but is not it. */
  n: number;
}

function readLast(): string | null {
  try {
    return localStorage.getItem(LAST);
  } catch {
    return null;
  }
}

export function StrategyPage({ route }: { route: Extract<Route, { page: "strategy" }> }) {
  // What was just imported is said and marked on 我的策略 until another strategy page opens.
  useEffect(() => {
    if (!route.list) setImported(null);
  }, [route.list]);
  return (
    <>
      <FileDropLayer />
      <Pages route={route} />
    </>
  );
}

/** Strategy files on the strategy pages. A file dropped where nothing takes it (新建, a form strategy) starts a new
 * code strategy with its text, named after the file (a file of several asks which one); the import dialog and the
 * "open in the code window" of any page show here. Unsaved changes a new code strategy would replace are asked about
 * first, in the page. */
function FileDropLayer() {
  const dragging = useDragging();
  const target = useDropTarget();
  const importing = useImportAsk();
  const newCode = useNewCodeAsk();
  const [note, setNote] = useState("");
  const [several, setSeveral] = useState<(ImportAsk & { preview: ImportPreview }) | null>(null);
  const [ask, setAsk] = useState<NewCodeAsk | null>(null);
  const start = (x: NewCodeAsk) => {
    setAsk(null);
    setOpenedNote(x.said);
    startCodeDraft(x.text, x.name);
  };
  // Asked for by a page (the import dialog's "在代码窗口打开", a choice below): the same question first.
  useEffect(() => {
    if (!newCode) return;
    askNewCode(null);
    askImport(null);
    if (hasUnsaved() || leftOver()) setAsk(newCode);
    else start(newCode);
  }, [newCode]);
  useWindowFileDrop(async (files) => {
    setNote("");
    const r = await readForCode(files);
    if (r.kind === "refused") return setNote(r.note);
    if (r.kind === "several") return setSeveral(r.ask);
    askNewCode({ text: r.text, name: r.name, said: r.said(true), file: files[0]!.name });
  });
  return (
    <>
      {dragging && !target && (
        <div className="page-drop" aria-hidden="true">
          <span>{st.code.dropNew}</span>
        </div>
      )}
      {note && (
        <div className="drop-note" role="status" aria-label="载入策略文件">
          <span>{note}</span>
          <button type="button" className="btn sm soft" onClick={() => setNote("")}>
            {st.code.ok}
          </button>
        </div>
      )}
      {ask && (
        <div className="drop-note" role="alertdialog" aria-label={st.code.askTitle}>
          <span>{st.code.askText(ask.file)}</span>
          <button type="button" className="btn sm" onClick={() => start(ask)}>
            {st.code.askYes}
          </button>
          <button type="button" className="btn sm soft" onClick={() => setAsk(null)}>
            {st.code.askNo}
          </button>
        </div>
      )}
      {several && (
        <PickOne
          ask={several}
          onClose={() => setSeveral(null)}
          onPick={(text, name) => {
            const file = several.fileName;
            setSeveral(null);
            askNewCode({ text, name, file, said: st.files.openedItem(file, name) });
          }}
        />
      )}
      {importing && <ImportDialog ask={importing} onClose={() => askImport(null)} />}
    </>
  );
}

function Pages({ route }: { route: Extract<Route, { page: "strategy" }> }) {
  const list = useCall("strategy_list", EVERY);
  const active = activeOf(list.data);
  if (route.list) return <MyStrategies />;
  if (route.pick) return <NewStrategy />;
  if (route.fresh) return <Loader key="new" id={null} />;
  // The strategy opened last, unless the list (e.g. after switching the data folder) no longer has it. One whose files
  // do not read opens too: the page then says why (OpenFailed), rather than show another strategy without a word.
  const stored = readLast();
  const unreadable = unreadableOf(list.data);
  const last = stored && (!list.data || [...list.data.rows, ...unreadable].some((r) => r.id === stored)) ? stored : null;
  const id = route.id || last || active[0]?.id || null;
  if (!route.id && !last && list.isPending) return <main className="page"><StatusBar /></main>;
  // Which strategies there are is not known: said, not taken for "none" by opening a blank new one.
  if (!route.id && !last && list.isError) return <main className="page"><StatusBar /><OpenFailed error={list.error} head={st.listUnread} /></main>;
  // Nothing saved and nothing begun: start by choosing a blank strategy or a template.
  // With only strategies that do not read, 我的策略 says so instead.
  if (!route.id && !last && list.data && active.length === 0 && !leftOver()) return unreadable.length > 0 ? <MyStrategies /> : <NewStrategy />;
  return <Loader key={id ?? "new"} id={id} />;
}

function Loader({ id }: { id: string | null }) {
  const saved = useCall("strategy_show", id ? { id } : null);
  // Read once for each editor that opens, not at every render: a new strategy's first save gives its draft to the saved
  // one just before the route follows, and a blank form would open in between and take the draft's place.
  const { id: savedId = null, n } = saved.data ?? {};
  const generation = draftGeneration();
  const draft = useMemo(() => storedDraft(savedId), [savedId, n, generation]);
  if (id && saved.isPending) return <main className="page"><StatusBar /></main>;
  if (id && saved.isError) return <main className="page"><StatusBar /><OpenFailed error={saved.error} /></main>;
  const origin = saved.data ? { id: saved.data.id, name: saved.data.name, n: saved.data.n } : null;
  // What reading the saved version said (strategy_show's warnings), for the editor to show while it shows that version.
  const opened = saved.data?.warnings ?? NONE;
  // A code strategy opens in the code editor only (saved as code, or a new code draft); a form one in the form.
  const v = saved.data;
  const code = v ? (v.mode === "code" ? (v.code ?? "") : null) : draft?.code !== undefined ? "" : null;
  if (code !== null) {
    const own = draft?.code !== undefined ? { code: draft.code, name: draft.name } : null;
    return <CodeEditor key={v ? `${v.id}/${v.n}` : `new/${generation}`} origin={origin} savedCode={code} initial={own} opened={opened} />;
  }
  return (
    <ErrPlaces>
      <Editor key={saved.data ? `${saved.data.id}/${saved.data.n}` : "new"} origin={origin} savedSpec={saved.data?.strategy ?? blank()} opened={opened} />
    </ErrPlaces>
  );
}

const NONE: Warning[] = [];

/** A saved strategy that does not open (changed by hand, saved by a newer WeQuant, gone): why, and the ways on, as the
 * strategy remembered last opens here each time until another one is opened. head: what failed, if it is not that. */
function OpenFailed({ error, head }: { error: unknown; head?: string }) {
  return (
    <section className="card">
      {head && <span className="b">{head}</span>}
      <Problem error={error} head={head ? undefined : st.openFailed} />
      <div className="row">
        <a className="btn soft" href={href.strategy(null, true)}>
          {st.mine}
        </a>
        <a className="btn soft" href={href.newStrategy()}>
          {st.newOne}
        </a>
      </div>
    </section>
  );
}

/** The warnings to show: those of the draft (live), and what reading the saved version said that they do not and that
 * holds now (openedNow: a rebuilt meta.json, versions whose files do not read, an older strategy format, formulas that
 * now compile to other trees), each code once. */
function withOpened(live: Warning[], opened: Warning[], asRead: boolean): Warning[] {
  return [...live, ...openedNow(opened, asRead).filter((w) => !live.some((c) => c.code === w.code))];
}

/** A stored unsaved draft of this strategy (null: a new one), if the page was left with one. */
function storedDraft(id: string | null): { spec: StrategySpec; name: string; code?: string } | null {
  try {
    const v = JSON.parse(localStorage.getItem(DRAFT) ?? "null") as { id: string | null; spec: StrategySpec; name: string; code?: string } | null;
    return v && v.id === id ? { spec: mendedDraft(v.spec), name: v.name, ...(typeof v.code === "string" ? { code: v.code } : {}) } : null;
  } catch {
    return null;
  }
}

function Editor({ origin, savedSpec, opened }: { origin: Origin | null; savedSpec: StrategySpec; opened: Warning[] }) {
  const ui = useUi();
  const L = useLabels();
  const [initial] = useState(() => storedDraft(origin?.id ?? null));
  const [spec, setSpec] = useState<StrategySpec>(initial?.spec ?? savedSpec);
  const [typed, setName] = useState(initial?.name ?? origin?.name ?? st.newName);
  const name = shownName(typed, origin);
  const [undo, setUndo] = useState<{ spec: StrategySpec; name: string }[]>([]);
  const [hl, setHl] = useState<string | null>(null);
  const [note, setNote] = useState("");
  const [showHistory, setShowHistory] = useState(false);
  const [showJson, setShowJson] = useState(false);
  const [narrow, setNarrow] = useState(() => window.innerWidth < 900);
  const [drawer, setDrawer] = useState(false);
  const followed = follows.use();

  useEffect(() => {
    if (origin) localStorage.setItem(LAST, origin.id);
  }, [origin]);
  useEffect(() => {
    const onResize = () => setNarrow(window.innerWidth < 900);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const edit = (fn: (d: StrategySpec) => void) => {
    setUndo((u) => [...u.slice(-49), { spec, name }]);
    setNote("");
    const next = structuredClone(spec);
    fn(next);
    setSpec(next);
  };

  // Check, summary and preview follow the draft about 300 ms after the last change. Until the draft has an enabled
  // factor there is nothing to rank: the preview asks for the stages it can compute (no hold count), and the page
  // shows how to go on instead of an error.
  const settled = useDebounced(spec, 300);
  const noFactors = !(settled.factors ?? []).some((f) => f.enabled !== false);
  const asked = useMemo(() => (noFactors ? { ...settled, top_n: null, backups: 0, hold_rank: null } : settled), [settled, noFactors]);
  const check = useCall("strategy_validate", { strategy: asked }, { placeholderData: keepPreviousData });
  // The check's 422 locates problems in the strategy; one the backend cannot run (not_ported), or that it failed at,
  // is no such problem: it is said in the preview's place.
  const apiErr = check.error instanceof ApiError && check.error.status === 422 && !notPorted(check.error) ? check.error : null;
  const errors: Err[] = (apiErr?.body.detail ?? []).map((d) => ({
    loc: strategyLoc(d.loc ?? []),
    text: L.detail(d) || d.message,
    // A place in a formula's text: the formula editor underlines it and says it, the row need not repeat it.
    inFormula: !!d.position,
  }));
  const screen = useCall("screen", check.isSuccess ? { strategy: asked } : null, { placeholderData: keepPreviousData });
  const schedule = useCall("strategy_schedule", check.isSuccess ? { strategy: asked, count: 3 } : null, { placeholderData: keepPreviousData });
  const blocked = errors.length > 0 || (check.isError && !apiErr);
  // The draft, kept for a reload and for 选股 and 回测, with the errors of the check of exactly this draft (else not
  // known yet): those pages do not send a draft the backend would refuse.
  const { save, doSave, keep } = useSave(origin, name, setNote);
  const checked = spec === settled && !check.isFetching && !check.isPlaceholderData && (check.isSuccess || !!apiErr);
  useEffect(() => {
    keep({ id: origin?.id ?? null, spec, name, errors: checked ? errors.length : undefined });
  }, [spec, name, origin, checked, errors.length]);
  // Updating from the moment of the edit (not only once the debounce ends) until the newest preview has arrived.
  const updating = !blocked && (spec !== settled || check.isFetching || screen.isFetching || check.isPlaceholderData || screen.isPlaceholderData);
  const st0 = screen.data?.warnings.find((w) => w.code === "st_unknown");
  const stNone = !!st0 && Number(st0.params.known_share) === 0;
  // No stock names in the data: 剔除退市整理期 cannot tell the period (the backend's delisting_unknown), said on its row.
  const delistingNone = screen.data?.warnings.find((w) => w.code === "delisting_unknown");
  // The check's warnings, and the preview's data-scope warning for its day when the check has not given that one; with
  // what reading the saved version said, while it holds.
  const live = [...(check.data?.warnings ?? []), ...(screen.data?.warnings ?? []).filter((w) => SCOPE_WARNINGS.has(w.code) && !check.data?.warnings.some((c) => c.code === w.code))];
  const warnings = withOpened(live, opened, spec === savedSpec);

  // Saved when the backend has this content (by hash) under this strategy and its formulas read as saved: a comment
  // or a variable name keeps the hash, yet the user wants to find the text as written next time.
  const textsChanged = !!savedSpec && formulaTexts(spec) !== formulaTexts(savedSpec);
  // saved_as lists every saved version with this content, older ones of this strategy too (修改历史 → 恢复这一版).
  // Only the check of exactly these settings tells it: the one before says 已保存 of settings just changed. Until it is
  // there they are compared as written.
  const told = spec === settled && !check.isPlaceholderData ? check.data : undefined;
  const dirty = told ? !origin || !told.saved_as.some((s) => s.id === origin.id && s.n === origin.n) || name !== origin.name || textsChanged : name !== origin?.name || JSON.stringify(spec) !== JSON.stringify(savedSpec);
  const state = errors.length ? "errors" : !origin ? "never" : dirty ? "dirty" : "saved";
  // A file dropped on the page would start a new strategy in place of these changes: it asks first.
  useUnsavedMark(!!origin && dirty);

  const nT = screen.data?.rows.filter((r) => r.role === "target").length ?? 0;
  const nB = screen.data?.rows.filter((r) => r.role === "backup").length ?? 0;
  const following = origin ? followed.includes(origin.id) : false;

  const props = { spec, edit, errors, hl, setHl, stNone, delistingNone: delistingNone ? L.warning(delistingNone) : null, drift: check.data?.pool_drift ?? null };
  const preview = <Preview spec={asked} screen={screen.data} updating={updating} errors={errors.length} blocked={blocked} noFactors={noFactors} hl={hl} setHl={setHl} saved={origin && !dirty ? origin.id : null} failed={check.isError && !apiErr ? check.error : screen.error} />;

  return (
    <main className="page">
      <StatusBar />
      <section className="card strat-bar" aria-label="策略状态">
        <div className="row">
          <label htmlFor="s-name" className="sr-only">
            {st.nameLabel}
          </label>
          <input
            id="s-name"
            className="input name-big"
            value={name}
            onChange={(e) => {
              setUndo((u) => [...u.slice(-49), { spec, name }]);
              setName(e.target.value);
            }}
          />
          <span className={`state ${state}`}>
            {state === "errors" ? st.state.errors(errors.length) : state === "never" ? st.state.never : state === "dirty" ? st.state.dirty : st.state.saved}
          </span>
          {screen.data && <span className="small muted">{st.latest(screen.data.date)}</span>}
          <div className="row push">
            {origin && (
              <label className="switch" title={st.followTitle}>
                <input type="checkbox" role="switch" checked={following} onChange={() => setFollow(origin.id, !following)} />
                <span className="knob" aria-hidden="true" />
                {st.follow}
              </label>
            )}
            <button
              type="button"
              className="btn soft"
              disabled={undo.length === 0}
              onClick={() => {
                const last = undo[undo.length - 1];
                if (!last) return;
                setUndo(undo.slice(0, -1));
                setSpec(last.spec);
                setName(last.name);
              }}
            >
              {st.undo}
            </button>
            <button type="button" className="btn" title={noFactors ? st.factors.empty : undefined} disabled={blocked || noFactors || !name.trim() || (!dirty && !!origin) || save.isPending} onClick={() => void doSave({ strategy: spec }, false)}>
              {st.save}
            </button>
            <button type="button" className="btn soft" title={noFactors ? st.factors.empty : undefined} disabled={blocked || noFactors || save.isPending} onClick={() => void doSave({ strategy: spec }, true)}>
              {st.saveAs}
            </button>
            <button type="button" className="btn soft" aria-pressed={showHistory} disabled={!origin} onClick={() => setShowHistory(!showHistory)}>
              {st.historyBtn}
            </button>
            <a className="btn soft" href={href.newStrategy()}>
              {st.newOne}
            </a>
            <a className="btn soft" href={href.strategy(origin?.id, true)}>
              {st.mine}
            </a>
            {blocked || noFactors ? (
              <button type="button" className="btn acc" disabled title={noFactors ? st.factors.empty : undefined}>
                {st.backtest}
              </button>
            ) : (
              <a className="btn acc" href={href.backtest({ use: origin && !dirty ? origin.id : "draft" })} title={st.backtestTitle}>
                {st.backtest}
              </a>
            )}
          </div>
        </div>
        <OtherErrors errors={errors} />
        <Notes warnings={warnings} />
        {origin && <Archived id={origin.id} />}
        {note && (
          <span role="status" className="ok small b">
            {note}
          </span>
        )}
        {save.isError && <Problem error={save.error} />}
        {check.isError && !apiErr && <Problem error={check.error} />}
        {ui.dev && (
          <div className="dev-row">
            {check.data && <span>{`内容哈希 ${check.data.strategy_hash}`}</span>}
            <button type="button" className="dev-btn" onClick={() => setShowJson(!showJson)}>
              {showJson ? st.dev.jsonHide : st.dev.json}
            </button>
            <button type="button" className="dev-btn" onClick={() => void navigator.clipboard?.writeText(commandOf("strategy_validate", { strategy: spec }))}>
              {st.dev.copy}
            </button>
          </div>
        )}
      </section>
      {ui.dev && showJson && <pre className="code-pre">{JSON.stringify(spec, null, 2)}</pre>}
      {showHistory && origin && (
        <History
          id={origin.id}
          spec={spec}
          onClose={() => setShowHistory(false)}
          onRestore={({ strategy: s }) => {
            edit((d) => {
              for (const k of Object.keys(d)) delete (d as Record<string, unknown>)[k];
              Object.assign(d, structuredClone(s));
            });
          }}
        />
      )}
      <div className="strat-layout">
        <div className="strat-main">
          <ScopeCard {...props} />
          <FiltersCard {...props} />
          <FactorsCard {...props} shares={check.data?.weight_shares ?? null} />
          <TradeCard {...props} schedule={schedule.data ?? null} unread={<ReadFailedLine of={[schedule]} what="接下来的调仓日" />} />
          <SellCard {...props} />
        </div>
        {narrow ? (
          <aside className={`drawer ${drawer ? "open" : ""}`} aria-label={st.preview.title}>
            <button type="button" className="drawer-head" aria-expanded={drawer} onClick={() => setDrawer(!drawer)}>
              <span className="b">{blocked ? st.preview.drawerBlocked : st.preview.drawer(nT, nB)}</span>
              <span className="push small">{drawer ? st.preview.close : st.preview.open}</span>
            </button>
            {drawer && <div className="drawer-body">{preview}</div>}
          </aside>
        ) : (
          <aside className="strat-aside" aria-label={st.preview.title}>
            {preview}
          </aside>
        )}
      </div>
    </main>
  );
}
