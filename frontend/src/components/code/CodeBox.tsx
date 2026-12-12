// The strategy code as the user writes it: a monospace JSON text with line numbers, hundreds of lines long, kept
// exactly as typed. Every problem the backend found is underlined at its place (errors red, warnings amber) and its
// line is marked beside the number. Tab puts two spaces in (selected lines move together; Shift+Tab takes them out)
// instead of leaving the box; Enter keeps the indentation. A problem picked from the list is selected in the text.
import { useImperativeHandle, useLayoutEffect, useMemo, useRef, type Ref } from "react";
import { lineCount, offsetOf } from "../formula/source";
import { enterEdit, layMarks, rangeOf, tabEdit, type TextEdit } from "./json";

export type Level = "error" | "warning";

/** A place in the code the backend reported (1-based line and column, UTF-16 units, the end exclusive). */
export interface CodePlace {
  line: number;
  col: number;
  endLine?: number | null;
  endCol?: number | null;
}

export interface CodeMark extends CodePlace {
  level: Level;
  /** Said when the pointer rests on the line number. */
  text: string;
}

export interface CodeBoxHandle {
  /** Select the place in the text and bring it into view. */
  select: (p: CodePlace) => void;
  /** Put text in place of the place (the whole text without one), as an edit Ctrl+Z undoes. */
  replace: (text: string, p?: CodePlace) => void;
  /** Put text at the caret (in place of the selection). */
  insert: (text: string) => void;
  focus: () => void;
}

const LINE = 20;

interface Props {
  label: string;
  text: string;
  onText: (text: string) => void;
  marks: CodeMark[];
  /** The marks belong to an older text: they are not drawn until the new answer comes. */
  stale?: boolean;
  placeholder?: string;
  ref?: Ref<CodeBoxHandle>;
}

/** Make an edit the browser's own (so Ctrl+Z undoes it); where it cannot, set the text and the selection. */
function applyEdit(a: HTMLTextAreaElement, e: TextEdit, onText: (t: string) => void) {
  a.setSelectionRange(e.from, e.to);
  const done = e.insert ? document.execCommand("insertText", false, e.insert) : document.execCommand("delete");
  if (!done || a.value.slice(e.from, e.from + e.insert.length) !== e.insert) {
    const next = a.value.slice(0, e.from) + e.insert + a.value.slice(e.to);
    onText(next);
    requestAnimationFrame(() => a.setSelectionRange(e.selStart, e.selEnd));
    return;
  }
  a.setSelectionRange(e.selStart, e.selEnd);
}

export function CodeBox({ label, text, onText, marks, stale, placeholder, ref }: Props) {
  const area = useRef<HTMLTextAreaElement>(null);
  const onTextRef = useRef(onText);
  onTextRef.current = onText;
  const mirror = useRef<HTMLPreElement>(null);
  const gutter = useRef<HTMLDivElement>(null);
  const lines = lineCount(text);
  const shown = useMemo(() => (stale ? [] : marks), [stale, marks]);
  // Where an error and a warning cover the same place, the error's mark is drawn.
  const spans = useMemo(() => {
    const lay = (level: Level) =>
      layMarks(
        shown
          .filter((m) => m.level === level)
          .slice(0, 300)
          .map((m) => ({ ...m, ...toSpan(text, m) })),
      );
    const errs = lay("error");
    const warns = lay("warning").filter((w) => !errs.some((e) => w.from < e.to && e.from < w.to));
    return [...errs, ...warns].sort((a, b) => a.from - b.from);
  }, [text, shown]);
  // Each line's worst problem and what it says, for the gutter.
  const byLine = useMemo(() => {
    const m = new Map<number, { level: Level; texts: string[] }>();
    for (const x of shown) {
      const cur = m.get(x.line);
      if (!cur) m.set(x.line, { level: x.level, texts: [x.text] });
      else {
        cur.texts.push(x.text);
        if (x.level === "error") cur.level = "error";
      }
    }
    return m;
  }, [shown]);

  const sync = () => {
    const a = area.current;
    if (!a) return;
    if (mirror.current) {
      mirror.current.scrollTop = a.scrollTop;
      mirror.current.scrollLeft = a.scrollLeft;
    }
    if (gutter.current) gutter.current.scrollTop = a.scrollTop;
  };
  useLayoutEffect(sync);

  useImperativeHandle(
    ref,
    () => ({
      focus: () => area.current?.focus(),
      select: (p) => {
        const a = area.current;
        if (!a) return;
        const [from, to] = rangeOf(a.value, p.line, p.col, p.endLine, p.endCol);
        a.focus();
        a.setSelectionRange(from, to);
        // The place a third down the box, and its column in view (measured on the copy behind the text).
        a.scrollTop = Math.max(0, (p.line - 1) * LINE - a.clientHeight / 3);
        const probe = mirror.current?.querySelector<HTMLElement>(`[data-from="${from}"]`);
        const left = probe ? probe.offsetLeft : 0;
        a.scrollLeft = left > a.clientWidth * 0.7 ? left - a.clientWidth / 3 : 0;
        sync();
      },
      insert: (piece) => {
        const a = area.current;
        if (!a) return;
        const from = a.selectionStart;
        a.focus();
        applyEdit(
          a,
          {
            from,
            to: a.selectionEnd,
            insert: piece,
            selStart: from + piece.length,
            selEnd: from + piece.length,
          },
          onTextRef.current,
        );
      },
      replace: (piece, p) => {
        const a = area.current;
        if (!a) return;
        // The exact range, empty for an insertion (not widened to a character as a mark is).
        const from = p ? offsetOf(a.value, p.line, p.col) : 0;
        const to = p ? Math.max(from, p.endLine && p.endCol ? offsetOf(a.value, p.endLine, p.endCol) : from) : a.value.length;
        a.focus();
        applyEdit(
          a,
          {
            from,
            to,
            insert: piece,
            selStart: from,
            selEnd: from + piece.length,
          },
          onTextRef.current,
        );
      },
    }),
    [],
  );

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
    const a = e.currentTarget;
    if (e.key === "Tab") {
      e.preventDefault();
      const edit = tabEdit(a.value, a.selectionStart, a.selectionEnd, e.shiftKey);
      if (edit) applyEdit(a, edit, onText);
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      applyEdit(a, enterEdit(a.value, a.selectionStart, a.selectionEnd), onText);
    }
  };

  const errs = shown.some((m) => m.level === "error");
  let at = 0;
  const pieces: React.ReactNode[] = [];
  for (const s of spans) {
    if (s.from > at) pieces.push(text.slice(at, s.from));
    pieces.push(
      <mark key={s.from} className={`code-under ${s.level}`} data-from={s.from} data-testid={s.level === "error" ? "code-underline-error" : "code-underline-warning"}>
        {text.slice(s.from, s.to)}
      </mark>,
    );
    at = s.to;
  }
  if (at < text.length) pieces.push(text.slice(at));

  return (
    // As tall as the text (at least 16 lines), up to most of the window; then it scrolls.
    <div className={`code-edit ${errs ? "has-err" : ""}`} style={{ height: (Math.max(lines, 16) + 1) * LINE + 16 }}>
      <div className="code-gutter" ref={gutter} aria-hidden="true">
        {Array.from({ length: lines }, (_, i) => {
          const m = byLine.get(i + 1);
          return (
            <span key={i} className={m ? m.level : undefined} title={m?.texts.join("\n")}>
              {i + 1}
            </span>
          );
        })}
      </div>
      <div className="code-text">
        <pre className="code-mirror" ref={mirror} aria-hidden="true">
          {pieces}
          {"\n"}
        </pre>
        <textarea
          ref={area}
          className="code-area"
          aria-label={label}
          aria-invalid={errs}
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          wrap="off"
          placeholder={placeholder}
          value={text}
          onChange={(e) => onText(e.target.value)}
          onKeyDown={onKeyDown}
          onScroll={sync}
        />
      </div>
    </div>
  );
}

function toSpan(text: string, p: CodePlace): { from: number; to: number } {
  const [from, to] = rangeOf(text, p.line, p.col, p.endLine, p.endCol);
  return { from, to };
}
