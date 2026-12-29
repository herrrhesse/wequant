// Strategy files (S4.10): a .json file holds one strategy (the object itself) or several (an array whose items are a
// strategy or {name, strategy, mode?, note?, history?}); an old .wqstrategy reads too. Importing previews the file
// first (strategy_import_preview: the backend checks every strategy in it, nothing is saved) and imports the ones
// chosen; the code window loads one strategy of a file. The file is read here as bytes (BOM, UTF-16) and its text goes
// to the backend as it is, so the positions the preview gives are lines and columns of the file.
import { useEffect, useRef, useState } from "react";
import { useCall, useCallMutation } from "../../api/client";
import { ApiError, call, Unreachable } from "../../api/http";
import { IPC } from "../../api/transport";
import type { CodeIssue, ImportItem, ImportPreview } from "../../api/types.gen";
import { Problem } from "../../components/Problem";
import { t } from "../../i18n";
import { lb } from "../../labels";
import { href } from "../../router";
import { isModeOpen } from "../../strategy/fileMode";
import { baseName, codeText, readStrategyFile, wrapped, type FileText } from "../../strategy/codeFile";
import { libraryHas } from "../../strategy/savedAs";
import { EVERY } from "../../strategy/archived";
import { byNewer, unreadableOf } from "../../strategy/unreadable";
import { askImport, askNewCode, setImported, type ImportAsk } from "../../strategy/fileDrop";
import { st } from "./text";

const fx = st.files;

/** Why a file was not read, in the page's words. */
export function refusal(file: string, r: Extract<FileText, { ok: false }>): string {
  return r.why === "not_text" ? st.code.notText(file) : r.why === "too_big" ? fx.tooBig(file) : st.code.tooLong(file, r.chars);
}

/** An error as one line for a note. */
function errorWords(e: unknown): string {
  if (e instanceof ApiError) return e.body.detail?.length ? e.body.detail.map((d) => lb().detail(d)).join("；") : e.body.message;
  if (e instanceof Unreachable) return IPC ? t.problem.appUnreachable : "连不上 wequant serve";
  return String(e);
}

/** A file read for the code window: one strategy's code to load, several to choose one of, or why neither. */
export type ForCode =
  { kind: "code"; text: string; name: string; said: (opened: boolean) => string } | { kind: "several"; ask: ImportAsk & { preview: ImportPreview } } | { kind: "refused"; note: string };

/** Read the first of the files for the code window. A file that may hold several strategies (or one wrapped with its
 * name, or an old .wqstrategy) is previewed: one strategy in it loads (its own text), several are chosen from. Any
 * other text loads as it is, errors and all: the code window shows them. */
export async function readForCode(files: File[]): Promise<ForCode> {
  const f = files[0]!;
  const first = files.length > 1 ? st.code.onlyFirst(files.length, f.name) : "";
  const r = await readStrategyFile(f);
  if (!r.ok) return { kind: "refused", note: first + refusal(f.name, r) };
  if (wrapped(r.text)) {
    let preview: ImportPreview;
    try {
      preview = await call("strategy_import_preview", { text: r.text, file_name: f.name });
    } catch (e) {
      return { kind: "refused", note: first + fx.notRead(f.name, errorWords(e)) };
    }
    if (preview.items.length > 1) return { kind: "several", ask: { text: r.text, fileName: f.name, preview, lead: first || undefined } };
    const one = preview.items[0];
    if (one) {
      if (one.source === null) return { kind: "refused", note: first + fx.noStrategy(f.name) };
      const c = codeText(one.source);
      if (!c.ok) return { kind: "refused", note: first + st.code.tooLong(f.name, c.chars) };
      return { kind: "code", text: c.text, name: one.name, said: (opened) => first + (opened ? fx.openedItem(f.name, one.name) : fx.loadedItem(f.name, one.name)) };
    }
    // No strategy in it (an empty array, a syntax error): loaded as it is, the code window says what is wrong.
  }
  const c = codeText(r.text);
  if (!c.ok) return { kind: "refused", note: first + st.code.tooLong(f.name, c.chars) };
  return { kind: "code", text: c.text, name: r.name, said: (opened) => first + (opened ? st.code.openedFrom(f.name) : st.code.loaded(f.name)) };
}

/** Read the first of the files for the import dialog; a note when it cannot be read. */
export async function readForImport(files: File[]): Promise<{ ok: true; ask: ImportAsk } | { ok: false; note: string }> {
  const f = files[0]!;
  const first = files.length > 1 ? fx.onlyFirst(files.length, f.name) : "";
  const r = await readStrategyFile(f);
  if (!r.ok) return { ok: false, note: first + refusal(f.name, r) };
  return { ok: true, ask: { text: r.text, fileName: f.name, lead: first || undefined } };
}

/** Where an issue is in the file, or nothing for the whole file. */
const at = (i: CodeIssue) => (i.position ? fx.at(i.position.line, i.position.col) : "");
const firstError = (it: ImportItem) => it.issues.find((i) => i.level === "error") ?? it.issues[0] ?? null;
const issueLine = (i: CodeIssue) => (at(i) ? `${at(i)}：${i.text}` : i.text);

/** What the check found, as a badge. */
function Check({ it }: { it: ImportItem }) {
  if (it.errors) return <span className="badge level-error">{fx.errors(it.errors)}</span>;
  if (it.warnings) return <span className="badge warn">{fx.warnings(it.warnings)}</span>;
  return <span className="badge ok">{fx.passed}</span>;
}

/** Code the code window can open for this item, or why not (null source: nothing to open). */
function openable(source: string | null): { ok: true; text: string } | { ok: false; why: string } | null {
  if (source === null) return null;
  const c = codeText(source);
  return c.ok ? c : { ok: false, why: fx.tooLongToOpen };
}

/** Open text as a new, unsaved code strategy (asked about first when it would replace unsaved changes). */
function openAsCode(text: string, name: string, file: string) {
  askNewCode({ text, name, file, said: fx.openedItem(file, name) });
}

function useEscape(close: () => void) {
  const ref = useRef(close);
  ref.current = close;
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && ref.current();
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, []);
}

/** The import dialog: the file's strategies, each with a check box, its name (editable), its mode, versions, what it
 * is and what the check found. Rows with errors cannot be chosen; they open in the code window to be fixed. */
export function ImportDialog({ ask, onClose }: { ask: ImportAsk; onClose: () => void }) {
  const [preview, setPreview] = useState<ImportPreview | null>(ask.preview ?? null);
  const [err, setErr] = useState<unknown>(null);
  useEscape(onClose);
  useEffect(() => {
    if (ask.preview) return;
    const ac = new AbortController();
    call("strategy_import_preview", { text: ask.text, file_name: ask.fileName }, ac.signal).then(setPreview, (e) => !ac.signal.aborted && setErr(e));
    return () => ac.abort();
  }, [ask]);
  return (
    <div className="modal-back" role="presentation" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <section className="modal import-dialog" role="dialog" aria-modal="true" aria-label={fx.importTitle}>
        <div className="card-head">
          <h2>{fx.importTitle}</h2>
          <span className="small muted">{preview && preview.items.length > 0 ? fx.fileHas(ask.fileName, preview.items.length) : ask.fileName}</span>
          {preview?.kind === "legacy" && <span className="tag">{fx.legacy}</span>}
          <button type="button" className="icon-btn push" aria-label={fx.close} onClick={onClose}>
            ×
          </button>
        </div>
        {ask.lead && <p className="warn-text small">{ask.lead}</p>}
        {err !== null && <Problem error={err} />}
        {!preview && err === null && <p className="note">{fx.reading(ask.fileName)}</p>}
        {preview && preview.items.length === 0 && <FileProblems ask={ask} issues={preview.issues} />}
        {preview && preview.items.length > 0 && <Items ask={ask} preview={preview} onClose={onClose} />}
        {(!preview || preview.items.length === 0) && (
          <div className="row">
            <button type="button" className="btn soft push" onClick={onClose}>
              {fx.close}
            </button>
          </div>
        )}
      </section>
    </div>
  );
}

/** The whole file is not a strategy file: its syntax errors (with lines and columns), and the code window to fix it. */
function FileProblems({ ask, issues }: { ask: ImportAsk; issues: CodeIssue[] }) {
  const open = openable(ask.text);
  return (
    <div className="col import-file-problems">
      <p className="problem">{fx.fileProblems}</p>
      <ul className="serrors">
        {issues.map((i, k) => (
          <li key={k}>{issueLine(i)}</li>
        ))}
      </ul>
      {open && (
        <div className="row">
          <button
            type="button"
            className="btn sm soft"
            disabled={!open.ok}
            title={open.ok ? fx.openInCodeTitle : open.why}
            onClick={() => open.ok && openAsCode(open.text, baseName(ask.fileName), ask.fileName)}
          >
            {fx.openInCode}
          </button>
        </div>
      )}
    </div>
  );
}

function Items({ ask, preview, onClose }: { ask: ImportAsk; preview: ImportPreview; onClose: () => void }) {
  const items = preview.items;
  const list = useCall("strategy_list", EVERY);
  const library = list.data?.rows ?? [];
  const unreadable = unreadableOf(list.data);
  const usable = items.filter((it) => it.ok);
  // Chosen at first: every strategy that can be imported and is not in the library already.
  const [picked, setPicked] = useState(() => new Set(usable.filter((it) => it.saved_as.length === 0).map((it) => it.n)));
  const [names, setNames] = useState(() => new Map(items.map((it) => [it.n, it.name])));
  const [modes, setModes] = useState(() => new Map(items.map((it) => [it.n, it.mode])));
  const run = useCallMutation("strategy_import", ["strategy_list"]);
  const all = useRef<HTMLInputElement>(null);
  const n = picked.size;
  const allOn = usable.length > 0 && usable.every((it) => picked.has(it.n));
  useEffect(() => {
    if (all.current) all.current.indeterminate = n > 0 && !allOn;
  }, [n, allOn]);
  const toggle = (k: number) => {
    const next = new Set(picked);
    if (!next.delete(k)) next.add(k);
    setPicked(next);
  };
  const go = () => {
    const picks = items
      .filter((it) => picked.has(it.n))
      .map((it) => {
        const name = (names.get(it.n) ?? "").trim();
        const mode = modes.get(it.n)!;
        return { n: it.n, name: name && name !== it.name ? name : null, mode: mode !== it.mode ? mode : null };
      });
    if (picks.length === 0) return;
    run.mutate(
      { text: ask.text, file_name: ask.fileName, picks: picks as [(typeof picks)[number], ...typeof picks] },
      {
        onSuccess: (r) => {
          setImported({ ids: r.strategies.map((s) => s.id), names: r.strategies.map((s) => s.name) });
          onClose();
          location.hash = href.strategy(null, true);
        },
      },
    );
  };
  return (
    <>
      <div className="row">
        <label className="row check-all">
          <input ref={all} type="checkbox" checked={allOn} disabled={usable.length === 0} onChange={() => setPicked(allOn ? new Set() : new Set(usable.map((it) => it.n)))} />
          {fx.selectAll}
        </label>
        <span className="small muted" role="status" aria-label="已选">
          {fx.picked(n, items.length)}
        </span>
      </div>
      <div className="tbl-wrap import-rows">
        <table className="tbl" aria-label="文件里的策略">
          <thead>
            <tr>
              <th />
              <th>{fx.cols.name}</th>
              <th>{fx.cols.mode}</th>
              <th className="r">{fx.cols.versions}</th>
              <th>{fx.cols.what}</th>
              <th>{fx.cols.check}</th>
            </tr>
          </thead>
          <tbody>
            {items.map((it) => {
              const name = names.get(it.n) ?? "";
              const edited = name.trim() !== it.name;
              const taken = edited && library.some((s) => s.name === name.trim());
              // Its files are still there: said, though not that a number is added, which is the backend's to decide.
              const takenUnreadable = unreadable.find((u) => u.name && u.name === name.trim());
              const have = libraryHas(it.saved_as, library);
              const bad = firstError(it);
              const open = it.ok ? null : openable(it.source);
              return (
                <tr key={it.n} className={it.ok ? undefined : "import-bad"} aria-label={it.name}>
                  <td>
                    <input type="checkbox" aria-label={st.files.selectRow(it.name)} checked={picked.has(it.n)} disabled={!it.ok} onChange={() => toggle(it.n)} />
                  </td>
                  <td>
                    <input className="input import-name" aria-label={fx.nameOf(it.n)} value={name} maxLength={80} onChange={(e) => setNames(new Map(names).set(it.n, e.target.value))} />
                    {!edited && it.name !== it.wanted_name && <div className="tiny warn-text">{fx.renamed(it.name)}</div>}
                    {taken && <div className="tiny warn-text">{fx.nameTaken}</div>}
                    {takenUnreadable && <div className="tiny warn-text">{fx.nameTakenUnreadable(byNewer(takenUnreadable))}</div>}
                    {have.length > 0 && <div className="tiny muted">{fx.inLibrary(have.join("、"))}</div>}
                  </td>
                  <td>
                    <select className="select" aria-label={fx.modeOf(it.n)} value={modes.get(it.n)} onChange={(e) => setModes(new Map(modes).set(it.n, e.target.value as "code" | "form"))}>
                      <option value="code">{fx.modes.code}</option>
                      <option value="form">{fx.modes.form}</option>
                    </select>
                    {it.ok && modes.get(it.n) === "code" && isModeOpen(ask.text, it.n) && <div className="tiny muted">{fx.formToo}</div>}
                  </td>
                  <td className="r num">{it.versions}</td>
                  <td className="small">
                    {it.ok ? (
                      <span className="sub">{it.summary}</span>
                    ) : (
                      <div className="import-what">
                        <span className="bad">{bad ? issueLine(bad) : ""}</span>
                        {open && (
                          <button
                            type="button"
                            className="btn sm soft"
                            disabled={!open.ok}
                            title={open.ok ? fx.openInCodeTitle : open.why}
                            onClick={() => open.ok && openAsCode(open.text, name.trim() || it.name, ask.fileName)}
                          >
                            {fx.openInCode}
                          </button>
                        )}
                      </div>
                    )}
                  </td>
                  <td>
                    <Check it={it} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {run.isError && <Problem error={run.error} />}
      <div className="row">
        <button type="button" className="btn soft push" onClick={onClose}>
          {fx.cancel}
        </button>
        <button type="button" className="btn" disabled={n === 0 || run.isPending} onClick={go}>
          {run.isPending ? fx.importing : fx.importN(n)}
        </button>
      </div>
    </>
  );
}

/** One of several strategies in a file, for the code window: each with its mode and what the check found; 全部导入…
 * opens the import dialog on the same file. */
export function PickOne({ ask, onPick, onClose }: { ask: ImportAsk & { preview: ImportPreview }; onPick: (text: string, name: string) => void; onClose: () => void }) {
  useEscape(onClose);
  const items = ask.preview.items;
  return (
    <div className="modal-back" role="presentation" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <section className="modal pick-one" role="dialog" aria-modal="true" aria-label={fx.pickTitle}>
        <div className="card-head">
          <h2>{fx.pickTitle}</h2>
          <button type="button" className="icon-btn push" aria-label={fx.close} onClick={onClose}>
            ×
          </button>
        </div>
        {ask.lead && <p className="warn-text small">{ask.lead}</p>}
        <p className="small sub">{fx.pickLead(ask.fileName, items.length)}</p>
        <div className="pick-list">
          {items.map((it) => {
            const open = openable(it.source);
            const bad = it.ok ? null : firstError(it);
            return (
              <button key={it.n} type="button" className="pick-item" disabled={!open?.ok} title={open && !open.ok ? open.why : undefined} onClick={() => open?.ok && onPick(open.text, it.name)}>
                <span className="row">
                  <span className="b">{it.name}</span>
                  {it.mode === "code" && <span className="tag code-tag">{st.code.tag}</span>}
                  <span className="push" />
                  <Check it={it} />
                </span>
                <span className="small sub ellipsis">{it.ok ? it.summary : bad ? issueLine(bad) : ""}</span>
              </button>
            );
          })}
        </div>
        <div className="row">
          <button
            type="button"
            className="btn soft"
            onClick={() => {
              onClose();
              askImport({ text: ask.text, fileName: ask.fileName, preview: ask.preview });
            }}
          >
            {fx.importAll}
          </button>
          <button type="button" className="btn soft push" onClick={onClose}>
            {fx.cancel}
          </button>
        </div>
      </section>
    </div>
  );
}
