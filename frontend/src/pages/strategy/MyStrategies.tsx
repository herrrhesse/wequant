// "我的策略": every saved strategy with its summary, latest backtest and the "在今日显示" switch. Strategies are
// chosen with their check boxes and exported as one .json file (with their history versions if asked); a .json file
// (one strategy or several; an old .wqstrategy too), chosen with 导入… or dropped on the page, opens the import dialog.
// 归档 puts a strategy away under 已归档, closed at first, where each opens and can be restored; its files are kept.
// Strategies whose files do not read are named under the list with the backend's reason, so that none seems deleted.
import { useEffect, useRef, useState } from "react";
import { useCall, useCallMutation } from "../../api/client";
import { EXPORTED, exportFile } from "../../api/files";
import { FileButton } from "../../components/FileButton";
import { Problem, ReadFailed } from "../../components/Problem";
import type { RunRow, StrategyInfo, UnreadableStrategy } from "../../api/types.gen";
import { StatusBar } from "../../components/StatusBar";
import { WarningNote } from "../../components/WarningText";
import { localTime, pct } from "../../format";
import { follows, setFollow } from "../../local";
import { href } from "../../router";
import { NEWEST_RUNS, noRunOf } from "../../runs/latest";
import { activeOf, archivedOf, EVERY } from "../../strategy/archived";
import { askImport, setImported, useDragging, useDropTargetOf, useImported } from "../../strategy/fileDrop";
import { changedDrafts } from "../../strategy/pageDraft";
import { byNewer, unreadableName, unreadableOf } from "../../strategy/unreadable";
import { readForImport } from "./StrategyFiles";
import { st } from "./text";
import { forgetLast } from "./useSave";

const fx = st.files;
/** Files the import takes. */
const STRATEGY_FILES = ".json,.wqstrategy,.txt,application/json,text/plain";

export function MyStrategies() {
  const list = useCall("strategy_list", EVERY);
  const rows = activeOf(list.data);
  const archived = archivedOf(list.data);
  const unreadable = unreadableOf(list.data);
  // Only with strategies to show them on.
  const runs = useCall("runs_list", rows.length > 0 ? NEWEST_RUNS : null);
  const followed = follows.use();
  // What was refused last, with what did not happen where the operation alone does not tell.
  const [err, setErr] = useState<{ error: unknown; head?: string } | null>(null);
  const archive = useCallMutation("strategy_archive", ["strategy_list", "strategy_versions"]);
  // The strategy archived last: said until dismissed, with 撤销.
  const [gone, setGone] = useState<{ id: string; name: string } | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const [note, setNote] = useState("");
  const [exported, setExported] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [history, setHistory] = useState(false);
  const imported = useImported();
  const dragging = useDragging();
  const all = useRef<HTMLInputElement>(null);
  // Only strategies still listed count as chosen (an archived one drops out), and only those an export takes: one whose
  // meta.json cannot be read is refused, and with it all that are exported together.
  const usable = rows.filter((s) => !s.meta_unreadable);
  const chosen = usable.filter((s) => picked.has(s.id)).map((s) => s.id);
  const allOn = usable.length > 0 && chosen.length === usable.length;
  const [changed] = useState(changedDrafts);
  useEffect(() => {
    if (all.current) all.current.indeterminate = chosen.length > 0 && !allOn;
  }, [chosen.length, allOn]);

  const open = async (files: File[]) => {
    setNote("");
    setErr(null);
    const r = await readForImport(files);
    if (r.ok) askImport(r.ask);
    else setNote(r.note);
  };
  useDropTargetOf("import", (files) => void open(files));
  const exportIds = (ids: string[], withHistory: boolean) => {
    setErr(null);
    setExported(false);
    if (ids.length === 0) return;
    const name = ids.length === 1 ? rows.find((s) => s.id === ids[0])?.name : undefined;
    exportFile("strategy_export", { ids: ids as [string, ...string[]], history: withHistory }, name).then(
      () => setExported(true),
      (error) => setErr({ error }),
    );
  };
  const putAway = (s: StrategyInfo) => {
    setErr(null);
    void archive.mutateAsync({ id: s.id }).then(
      () => {
        setGone({ id: s.id, name: s.name });
        forgetLast(s.id);
      },
      (error) => setErr({ error, head: st.list.notArchived }),
    );
  };
  const restore = (id: string) => {
    setErr(null);
    void archive.mutateAsync({ id, restore: true }).then(
      () => setGone((g) => (g?.id === id ? null : g)),
      (error) => setErr({ error, head: st.list.notRestored }),
    );
  };
  const toggle = (id: string) => {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    setPicked(next);
  };

  return (
    <main className="page">
      <StatusBar />
      <section className={`card my-strategies ${dragging ? "dropping" : ""}`} aria-label={st.list.title}>
        {dragging && (
          <div className="code-drop" aria-hidden="true">
            <span>{fx.dropImport}</span>
          </div>
        )}
        <div className="card-head">
          <h2>{st.list.title}</h2>
          {list.isSuccess && <span className="small muted">{st.list.count(rows.length)}</span>}
          <div className="row push">
            <a className="btn" href={href.newStrategy()}>
              {st.list.new}
            </a>
            <FileButton accept={STRATEGY_FILES} title={fx.importButtonTitle} onFile={(f) => void open([f])}>
              {fx.importButton}
            </FileButton>
            <a className="btn soft" href={href.strategy()}>
              {st.list.back}
            </a>
          </div>
        </div>
        {rows.length > 0 && (
          <div className="row list-tools" role="toolbar" aria-label="选中的策略">
            <label className="row check-all">
              <input ref={all} type="checkbox" checked={allOn} disabled={usable.length === 0} onChange={() => setPicked(allOn ? new Set() : new Set(usable.map((s) => s.id)))} />
              {fx.selectAll}
            </label>
            {chosen.length > 0 && (
              <>
                <button type="button" className="btn sm" onClick={() => exportIds(chosen, history)}>
                  {fx.exportSelected(chosen.length)}
                </button>
                <label className="row check-all" title={fx.withHistoryTitle}>
                  <input type="checkbox" checked={history} onChange={(e) => setHistory(e.target.checked)} />
                  {fx.withHistory}
                </label>
                <button type="button" className="btn sm ghost" onClick={() => setPicked(new Set())}>
                  {fx.clearSelection}
                </button>
              </>
            )}
          </div>
        )}
        {imported && (
          <div className="okbox row" role="status" aria-label="导入结果">
            <span>{fx.done(imported.names)}</span>
            <button type="button" className="btn sm soft push" onClick={() => setImported(null)}>
              {st.code.ok}
            </button>
          </div>
        )}
        {gone && (
          <div className="okbox row" role="status" aria-label="归档结果">
            <span>{st.list.archivedNow(gone.name)}</span>
            <button type="button" className="btn sm soft push" disabled={archive.isPending} onClick={() => restore(gone.id)}>
              {st.list.undo}
            </button>
            <button type="button" className="btn sm soft" onClick={() => setGone(null)}>
              {st.code.ok}
            </button>
          </div>
        )}
        {exported && (
          <span role="status" aria-label="导出结果" className="small ok b">
            {EXPORTED}
          </span>
        )}
        {note && (
          <p className="warn-text small" role="status" aria-label="载入策略文件">
            {note}
          </p>
        )}
        {err && <Problem error={err.error} head={err.head} />}
        {runs.isError && <span className="small warn-text">{st.list.runsUnread}</span>}
        <ReadFailed of={[list, runs]} />
        {list.isSuccess && rows.length === 0 && archived.length === 0 && unreadable.length === 0 && (
          <div className="empty">
            <span>还没有保存过策略。新建一个（可以从模板开始），或者导入别人给你的策略文件。</span>
            <a className="btn push" href={href.newStrategy()}>
              {st.list.new}
            </a>
          </div>
        )}
        <div className="list-grid">
          {rows.map((s) => (
            <Item
              key={s.id}
              s={s}
              run={runs.data?.rows.find((r) => r.saved_as.some((x) => x.id === s.id))}
              noRun={runs.data ? noRunOf(runs.data) : st.list.runUnknown}
              on={followed.includes(s.id)}
              picked={picked.has(s.id)}
              fresh={!!imported?.ids.includes(s.id)}
              changed={changed.includes(s.id)}
              toggle={() => toggle(s.id)}
              exportOne={() => exportIds([s.id], false)}
              archiving={archive.isPending}
              archive={() => putAway(s)}
            />
          ))}
        </div>
        {archived.length > 0 && (
          <>
            <button type="button" className="btn sm ghost fold" aria-expanded={showArchived} onClick={() => setShowArchived(!showArchived)}>
              <span aria-hidden="true">{showArchived ? "▾" : "▸"}</span> {st.list.archived(archived.length)}
            </button>
            {showArchived && (
              <ul className="inner archived" aria-label={st.list.archivedLabel}>
                {archived.map((s) => (
                  <li key={s.id} className="row">
                    <a className="b" href={href.strategy(s.id)}>
                      {s.name}
                    </a>
                    {s.mode === "code" && <CodeTag />}
                    <span className="tiny muted">{st.list.savedAt(localTime(s.current_saved_at))}</span>
                    <button type="button" className="btn sm soft push" disabled={archive.isPending} onClick={() => restore(s.id)}>
                      {st.list.restore}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
        <Unreadable label={st.list.unreadableLabel} head={st.list.unreadable} strategies={unreadable.filter((u) => !byNewer(u))} />
        <Unreadable label={st.list.newerLabel} head={st.list.newer} strategies={unreadable.filter(byNewer)} />
      </section>
    </main>
  );
}

/** run: the strategy's latest backtest among those read; noRun: what is said without one. */
function Item(props: { s: StrategyInfo; run: RunRow | undefined; noRun: string; on: boolean; picked: boolean; fresh: boolean; changed: boolean; toggle: () => void; exportOne: () => void; archiving: boolean; archive: () => void }) {
  const { s, run, on } = props;
  const unread = s.meta_unreadable;
  return (
    <div className={`inner strategy-item ${props.picked ? "picked" : ""} ${props.fresh ? "fresh" : ""}`}>
      <div className="row">
        <input type="checkbox" aria-label={fx.selectRow(s.name)} checked={props.picked} disabled={!!unread} onChange={props.toggle} />
        <a className="b big" href={href.strategy(s.id)}>
          {s.name}
        </a>
        {s.mode === "code" && <CodeTag />}
        {props.fresh && <span className="tag acc">刚导入</span>}
        {props.changed && <span className="tag">{st.list.changed}</span>}
        <span className="push tiny muted">{st.list.savedAt(localTime(s.current_saved_at))}</span>
      </div>
      <span className="small muted">{run ? `最近回测：年化 ${pct(run.annual_return, 1, true)} · 最大回撤 ${pct(run.max_drawdown, 1)}` : props.noRun}</span>
      {unread && (
        <span className="small warn-text">
          <WarningNote w={unread} />。{st.list.metaUnreadable}
        </span>
      )}
      <div className="row">
        <label className="switch card-switch" title={st.followTitle}>
          <input type="checkbox" role="switch" checked={on} onChange={() => setFollow(s.id, !on)} />
          <span className="knob" aria-hidden="true" />
          {st.follow}
        </label>
        <span className="row push">
          {!unread && (
            <button type="button" className="btn sm soft" title={st.list.archiveTitle} disabled={props.archiving} onClick={props.archive}>
              {st.list.archive}
            </button>
          )}
          <button type="button" className="btn sm soft" title={unread ? st.list.metaUnreadable : fx.exportOneTitle} disabled={!!unread} onClick={props.exportOne}>
            {fx.exportOne}
          </button>
          <a className="btn sm soft" href={href.strategy(s.id)}>
            {st.list.edit}
          </a>
        </span>
      </div>
    </div>
  );
}

function CodeTag() {
  return (
    <span className="tag code-tag" title="代码策略：只在代码窗口里编辑">
      {st.code.tag}
    </span>
  );
}

/** Strategies that do not open, each with the backend's reason; nothing without any. */
function Unreadable({ label, head, strategies }: { label: string; head: (n: number) => string; strategies: UnreadableStrategy[] }) {
  if (strategies.length === 0) return null;
  return (
    <section className="inner unreadable" aria-label={label}>
      <h3 className="small b warn-text">{head(strategies.length)}</h3>
      <ul>
        {strategies.map((u) => (
          <li key={u.id}>
            <span className="b">{unreadableName(u)}</span>
            <span className="small sub">{u.hint}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
