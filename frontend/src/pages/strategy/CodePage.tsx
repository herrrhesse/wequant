// A code strategy: the whole strategy written as JSON (the backend's StrategySpec), edited only here, never turned
// into the form and never made from one. The backend checks the text about 300 ms after the last keystroke
// (statically) and says every problem with its place; "检查" runs the whole check, a trial on the latest trading day
// included. The right column is the form's live preview of the last text without errors, greyed while the text has
// errors, or the help. The text is saved exactly as written, and only without errors (warnings do not stop it).
import { keepPreviousData } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useCall } from "../../api/client";
import type { StrategySpec, Warning } from "../../api/types.gen";
import { CodeBox, type CodeBoxHandle } from "../../components/code/CodeBox";
import { FileButton } from "../../components/FileButton";
import { IssueList } from "../../components/code/IssueList";
import { formatJson } from "../../components/code/json";
import { Problem } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { useDebounced } from "../../hooks";
import { useLabels } from "../../labels";
import { follows, setFollow } from "../../local";
import { href } from "../../router";
import { marksOf, toIssue, useCodeCheck, useFullCheck, useLastGood, type CodeCheckResult, type CodeLayer } from "../../strategy/code";
import { shownName } from "../../strategy/savedName";
import { clearOpenedNote, peekOpenedNote, useDragging, useDropTargetOf, type ImportAsk } from "../../strategy/fileDrop";
import { PickOne, readForCode } from "./StrategyFiles";
import type { ImportPreview } from "../../api/types.gen";
import { Archived } from "./Archived";
import { CodeHelp } from "./CodeHelp";
import { History } from "./History";
import { Notes, openedNow } from "./Notes";
import { Preview, stepName } from "./Preview";
import { st } from "./text";
import { LAST } from "../../strategy/last";
import { useSave } from "./useSave";

/** File types the code window opens. */
export const CODE_FILES = ".json,.txt,application/json,text/plain";

const WRAP = "wequant.code.wrap";

/** Whether long lines wrap in the code box: on unless turned off, kept per browser. */
function useWrap(): [boolean, (on: boolean) => void] {
  const [wrap, setWrap] = useState(() => {
    try {
      return localStorage.getItem(WRAP) !== "off";
    } catch {
      return true;
    }
  });
  const set = (on: boolean) => {
    setWrap(on);
    try {
      localStorage.setItem(WRAP, on ? "on" : "off");
    } catch {
      // storage unavailable: for this visit only
    }
  };
  return [wrap, set];
}

interface Origin {
  id: string;
  name: string;
}

/** opened: what reading the saved version said (strategy_show's warnings), shown while it holds (openedNow). instead:
 * what this is in place of a newest version that does not open, for as long as it is not saved. */
export function CodeEditor({ origin, savedCode, initial, opened, instead }: { origin: Origin | null; savedCode: string; initial: { code: string; name: string } | null; opened: Warning[]; instead?: string }) {
  const [text, setText] = useState(initial?.code ?? savedCode);
  const [typed, setName] = useState(initial?.name ?? origin?.name ?? st.newName);
  const name = shownName(typed, origin);
  const [hl, setHl] = useState<string | null>(null);
  const [side, setSide] = useState<"preview" | "help">("preview");
  // Opened on a strategy just made from a dropped file: says so.
  const [note, setNote] = useState(() => peekOpenedNote() ?? "");
  const [showHistory, setShowHistory] = useState(false);
  const [fullFor, setFullFor] = useState<string | null>(null);
  const [wrap, setWrap] = useWrap();
  const box = useRef<CodeBoxHandle>(null);
  const dragging = useDragging();
  useEffect(() => clearOpenedNote(), []);
  // A strategy file in place of the text, as one edit Ctrl+Z undoes; the check runs on it as on typed text. A file of
  // several strategies asks which one.
  const [several, setSeveral] = useState<(ImportAsk & { preview: ImportPreview }) | null>(null);
  const load = async (files: File[]) => {
    if (!files[0]) return;
    setNote("");
    const r = await readForCode(files);
    if (r.kind === "refused") return setNote(r.note);
    if (r.kind === "several") return setSeveral(r.ask);
    box.current?.load(r.text);
    setNote(r.said(false));
  };
  useDropTargetOf("code", (files) => void load(files));
  const followed = follows.use();

  const settled = useDebounced(text, 300);
  const check = useCodeCheck(settled);
  const full = useFullCheck(fullFor);
  // The whole check's answer stands for the text it checked; once the text changes, the static check takes over.
  const fullNow = fullFor === text && full.data ? full.data : null;
  const shown: CodeCheckResult | null = fullNow ?? check.data;
  const stale = !fullNow && (text !== settled || check.stale);
  const issues = fullNow ? fullNow.issues.map(toIssue) : check.issues;
  const nErr = issues.filter((i) => i.level === "error").length;
  const nWarn = issues.length - nErr;
  const ok = !stale && shown?.ok === true;
  const good = useLastGood(ok ? (shown?.form ?? null) : null);
  const screen = useCall("screen", good ? { strategy: good } : null, {
    placeholderData: keepPreviousData,
  });
  const frozen = !stale && nErr > 0 && good ? st.code.frozen : null;
  const noFactors = !!good && !(good.factors ?? []).some((f) => f.enabled !== false);

  useEffect(() => {
    if (origin) localStorage.setItem(LAST, origin.id);
  }, [origin]);
  // The text as typed survives a reload; 选股 and 回测 run the strategy of the last text without errors, and only
  // when this text has none (they read the error count of exactly this text, else not known yet).
  const known = !stale && !!shown;
  // Saved exactly as written: any change of the text is a change (the backend stores a new version for it).
  const dirty = !!instead || !origin || text !== savedCode || name !== origin.name;
  const { save, doSave, keep } = useSave(origin, name, setNote);
  useEffect(() => {
    keep({
      id: origin?.id ?? null,
      spec: good ?? ({} as StrategySpec),
      name,
      code: text,
      errors: known ? nErr : undefined,
      dirty,
    });
  }, [origin, good, name, text, known, nErr, dirty]);

  const state = known && nErr ? "errors" : !origin ? "never" : dirty ? "dirty" : "saved";
  const why = stale || !shown ? st.code.checking : nErr > 0 ? st.code.cannotSave(nErr) : null;

  const format = () => {
    const r = formatJson(text);
    if (!r.ok) {
      setNote(st.code.cannotFormat);
      return;
    }
    setNote("");
    if (r.text !== text) box.current?.replace(r.text);
  };
  const copy = () =>
    void navigator.clipboard?.writeText(text).then(
      () => setNote(st.code.copied(text.split("\n").length)),
      () => setNote(st.code.copyFailed),
    );
  const following = origin ? followed.includes(origin.id) : false;
  const canRun = ok && !noFactors;

  return (
    <main className="page">
      <StatusBar />
      <section className="card strat-bar" aria-label="策略状态">
        <div className="row">
          <label htmlFor="s-name" className="sr-only">
            {st.nameLabel}
          </label>
          <input id="s-name" className="input name-big" value={name} onChange={(e) => setName(e.target.value)} />
          <span className="tag code-tag">{st.code.tag}</span>
          <span className={`state ${state}`}>{state === "errors" ? st.state.errors(nErr) : state === "never" ? st.state.never : state === "dirty" ? st.state.dirty : st.state.saved}</span>
          <div className="row push">
            {why && (
              <span className="small muted" role="note" aria-label="保存说明">
                {why}
              </span>
            )}
            {origin && (
              <label className="switch" title={st.followTitle}>
                <input type="checkbox" role="switch" checked={following} onChange={() => setFollow(origin.id, !following)} />
                <span className="knob" aria-hidden="true" />
                {st.follow}
              </label>
            )}
            {origin && dirty && !instead && (
              <button
                type="button"
                className="btn soft"
                title={st.giveUpTitle}
                onClick={() => {
                  if (text !== savedCode) box.current?.replace(savedCode);
                  setName(origin.name);
                }}
              >
                {st.giveUp}
              </button>
            )}
            <button type="button" className="btn" disabled={!ok || !name.trim() || (!dirty && !!origin) || save.isPending} onClick={() => void doSave({ code: text }, false)}>
              {st.save}
            </button>
            <button type="button" className="btn soft" disabled={!ok || save.isPending} onClick={() => void doSave({ code: text }, true)}>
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
            {canRun ? (
              <a
                className="btn acc"
                href={href.backtest({
                  use: origin && !dirty ? origin.id : "draft",
                })}
                title={st.backtestTitle}
              >
                {st.backtest}
              </a>
            ) : (
              <button type="button" className="btn acc" disabled title={noFactors ? st.factors.empty : undefined}>
                {st.backtest}
              </button>
            )}
          </div>
        </div>
        <Notes warnings={openedNow(opened, text === savedCode)} />
        {instead && (
          <span role="note" aria-label={st.older.noted} className="small b">
            {instead}
          </span>
        )}
        {origin && <Archived id={origin.id} />}
        {note && (
          <span role="status" className="small b">
            {note}
          </span>
        )}
        {save.isError && <Problem error={save.error} />}
      </section>
      {showHistory && origin && (
        <History
          id={origin.id}
          spec={good ?? ({} as StrategySpec)}
          code={text}
          onClose={() => setShowHistory(false)}
          onRestore={(v) => {
            if (typeof v.code === "string") box.current?.replace(v.code);
          }}
        />
      )}
      <div className="strat-layout">
        <div className="strat-main">
          <section className={`card col code-window ${dragging ? "dropping" : ""}`} aria-label={st.code.title}>
            {dragging && (
              <div className="code-drop" aria-hidden="true">
                {st.code.dropHere}
              </div>
            )}
            <div className="code-bar">
              <h2>{st.code.title}</h2>
              <CodeState pending={stale || !shown} nErr={nErr} nWarn={nWarn} />
              <span className="push row nowrap">
                <label className="switch sm" title={st.code.wrapTitle}>
                  <input type="checkbox" role="switch" checked={wrap} onChange={() => setWrap(!wrap)} />
                  <span className="knob" aria-hidden="true" />
                  {st.code.wrap}
                </label>
                <button type="button" className="btn sm" disabled={!text.trim() || (fullFor === text && full.isFetching)} onClick={() => (fullFor === text ? void full.refetch() : setFullFor(text))}>
                  {st.code.full}
                </button>
                <FileButton className="btn sm soft" accept={CODE_FILES} title={st.code.openFileTitle} onFile={(f) => void load([f])}>
                  {st.code.openFile}
                </FileButton>
                <button type="button" className="btn sm soft" onClick={format}>
                  {st.code.format}
                </button>
                <button type="button" className="btn sm soft" onClick={copy}>
                  {st.code.copy}
                </button>
              </span>
            </div>
            <CodeBox
              ref={box}
              label={st.code.title}
              text={text}
              onText={(t) => {
                setText(t);
                setNote("");
              }}
              marks={marksOf(issues)}
              stale={stale}
              wrap={wrap}
              placeholder={st.code.placeholder}
            />
            {check.error && <Problem error={check.error} />}
            <IssueList issues={issues} stale={stale} onPick={(i) => i.at && box.current?.select(i.at)} onReplace={(i) => i.at && i.replacement != null && box.current?.replace(i.replacement, i.at)} />
            {fullFor !== null && <FullResult result={full.data ?? null} running={full.isFetching} old={fullFor !== text} error={full.error} />}
          </section>
        </div>
        <aside className="strat-aside" aria-label={st.preview.title}>
          <div className="seg" role="group" aria-label={st.code.sideLabel}>
            <button type="button" aria-pressed={side === "preview"} onClick={() => setSide("preview")}>
              {st.code.preview}
            </button>
            <button type="button" aria-pressed={side === "help"} onClick={() => setSide("help")}>
              {st.code.help}
            </button>
          </div>
          {side === "help" ? (
            <CodeHelp text={text} onUse={(x) => box.current?.replace(x.code)} onInsert={(piece) => box.current?.insert(piece)} />
          ) : good ? (
            <Preview spec={good} screen={screen.data} updating={!frozen && (stale || screen.isFetching)} errors={0} blocked={false} noFactors={noFactors} hl={hl} setHl={setHl} frozen={frozen} saved={origin && !dirty ? origin.id : null} failed={screen.error} />
          ) : (
            <section className="card" aria-label={st.preview.funnel}>
              {/* A check that failed (shown beside the code) gives no preview to wait for. */}
              <div className="empty">{check.error ? st.preview.failed : nErr ? st.code.noPreviewYet : st.code.waiting}</div>
            </section>
          )}
        </aside>
      </div>
      {several && (
        <PickOne
          ask={several}
          onClose={() => setSeveral(null)}
          onPick={(code, name) => {
            setSeveral(null);
            box.current?.load(code);
            setNote(st.files.loadedItem(several.fileName, name));
          }}
        />
      )}
    </main>
  );
}

function CodeState({ pending, nErr, nWarn }: { pending: boolean; nErr: number; nWarn: number }) {
  return (
    <span className={`code-state ${pending ? "muted" : nErr ? "error" : "ok"}`} role="status" aria-label="代码检查结果">
      {pending ? st.code.checking : st.code.state(nErr, nWarn)}
    </span>
  );
}

const LAYERS: Record<CodeLayer, string> = {
  file: "文件",
  syntax: "语法",
  structure: "结构",
  rules: "规则",
  formulas: "公式",
  sanity: "合理性",
  trial: "试跑",
};
const MARK = { ok: "✓", errors: "✗", warnings: "!", skipped: "—" } as const;

/** The whole check: each layer's state, and the trial on the latest trading day (each step's count, the picks). */
function FullResult({ result, running, old, error }: { result: CodeCheckResult | null; running: boolean; old: boolean; error: Error | null }) {
  const L = useLabels();
  if (error) return <Problem error={error} />;
  if (running && !result)
    return (
      <span className="note" role="status">
        {st.code.fullRunning}
      </span>
    );
  if (!result) return null;
  const t = result.trial;
  const trialWarnings = result.issues.filter((i) => i.layer === "trial").length;
  return (
    <section className={`inner code-full ${old || running ? "pending" : ""}`} aria-label={st.code.fullTitle}>
      <div className="row">
        <h3 className="small b">{st.code.fullTitle}</h3>
        {running && <span className="tiny muted">{st.code.fullRunning}</span>}
      </div>
      {old && <span className="tiny warn-text">{st.code.fullOld}</span>}
      <ol className="code-layers" aria-label="检查的各层">
        {result.layers.map((x) => (
          <li key={x.layer} className={x.state} title={x.state === "skipped" ? st.code.fullSkipped : undefined}>
            <span aria-hidden="true">{MARK[x.state]}</span> {L.of("code_layers", x.layer) || LAYERS[x.layer]}
            {x.state === "skipped" && <span className="sr-only">：{st.code.fullSkipped}</span>}
          </li>
        ))}
      </ol>
      {result.layers.some((x) => x.state === "skipped") && <span className="tiny muted">标“—”的层：{st.code.fullSkipped}。</span>}
      {t ? (
        <div className="col tight" aria-label="试跑结果">
          <span className="small b">{st.code.fullTrial(t.date)}</span>
          <ol className="code-trial">
            {t.funnel.map((s, i) => (
              <li key={`${s.step}/${i}`} className={s.chain ? "" : "off-chain"}>
                <span>{stepName(s.step, s.kind, L.of)}</span>
                <span className="num b">{s.left ?? s.passed}</span>
              </li>
            ))}
          </ol>
          <span className="small b ok">{st.code.fullChosen(t.chosen, t.backups)}</span>
          {trialWarnings > 0 && <span className="small warn-text">{st.code.fullTrialWarnings(trialWarnings)}</span>}
        </div>
      ) : (
        // A trial that failed says why in its warning: neither of these two reasons.
        !result.issues.some((i) => i.code === "trial_failed") && <span className="small muted">{st.code.fullNoTrial}</span>
      )}
      {result.ok && result.issues.length === 0 && <span className="small ok">{st.code.fullClean}</span>}
    </section>
  );
}
