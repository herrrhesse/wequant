// The strategy code as the user writes it: a monospace JSON text with line numbers, hundreds of lines long, kept
// exactly as typed. Every problem the backend found is underlined at its place (errors red, warnings amber) and its
// line is marked beside the number. Tab puts two spaces in (selected lines move together; Shift+Tab takes them out)
// instead of leaving the box; Enter keeps the indentation. A problem picked from the list is selected in the text.
//
// Long lines (a whole formula is one JSON string) wrap by default; a wrapped line keeps one number. The text box sits
// over a copy of the text laid out line by line (number, then the line); the box is as tall and wide as that copy and
// the frame around both scrolls, so the two wrap at the same width and every underline stays under its characters.
import { memo, useImperativeHandle, useMemo, useRef, type CSSProperties, type Ref } from "react";
import { offsetOf } from "../formula/source";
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
  /** Put text in place of the place (the whole text without one), as an edit Ctrl+Z undoes; the new text is selected. */
  replace: (text: string, p?: CodePlace) => void;
  /** Put a whole new text in, as an edit Ctrl+Z undoes, the caret at its start and the box scrolled to the top. */
  load: (text: string) => void;
  /** Put text at the caret (in place of the selection). */
  insert: (text: string) => void;
  focus: () => void;
}

interface Props {
  label: string;
  text: string;
  onText: (text: string) => void;
  marks: CodeMark[];
  /** The marks belong to an older text: they are not drawn until the new answer comes. */
  stale?: boolean;
  /** Long lines wrap (one number per line still); off, the frame scrolls sideways. */
  wrap?: boolean;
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

export function CodeBox({ label, text, onText, marks, stale, wrap = true, placeholder, ref }: Props) {
  const area = useRef<HTMLTextAreaElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const onTextRef = useRef(onText);
  onTextRef.current = onText;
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
  // Each line's worst problem and what it says, for its number.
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
  // The lines, each with the pieces of the marks that fall on it (a mark over a line break is cut at it).
  const rows = useMemo(() => {
    const out: RowProps[] = [];
    let at = 0;
    let k = 0;
    for (const [i, line] of text.split("\n").entries()) {
      const end = at + line.length;
      while (k < spans.length && spans[k]!.to <= at) k++;
      const cuts: Cut[] = [];
      for (let j = k; j < spans.length && spans[j]!.from <= end; j++) {
        const s = spans[j]!;
        const from = Math.max(s.from, at);
        const to = Math.min(s.to, end);
        const first = s.from >= at ? s.from : null;
        if (to > from) cuts.push({ from: from - at, to: to - at, level: s.level, first });
        // A mark on the line break itself: a one-space mark after the line's last character.
        else if (s.from === end) cuts.push({ from: line.length, to: line.length, level: s.level, first });
      }
      const m = byLine.get(i + 1);
      out.push({ n: i + 1, line, cuts, sig: cuts.map((c) => `${c.from}-${c.to}-${c.level}-${c.first}`).join(","), level: m?.level, title: m?.texts.join("\n") });
      at = end + 1;
    }
    return out;
  }, [text, spans, byLine]);

  // Bring a place into view inside the frame: its mark if drawn, else its line.
  const reveal = (from: number, line: number) => {
    const f = frame.current;
    if (!f) return;
    const box = f.getBoundingClientRect();
    const el = f.querySelector<HTMLElement>(`[data-from="${from}"]`) ?? f.querySelector<HTMLElement>(`[data-line="${line}"]`);
    if (!el) return;
    const r = el.getBoundingClientRect();
    const top = r.top - box.top + f.scrollTop;
    f.scrollTop = Math.max(0, top - f.clientHeight / 3);
    const left = r.left - box.left + f.scrollLeft;
    f.scrollLeft = left > f.clientWidth * 0.7 ? left - f.clientWidth / 3 : 0;
  };

  useImperativeHandle(
    ref,
    () => ({
      focus: () => area.current?.focus(),
      select: (p) => {
        const a = area.current;
        if (!a) return;
        const [from, to] = rangeOf(a.value, p.line, p.col, p.endLine, p.endCol);
        a.focus({ preventScroll: true });
        a.setSelectionRange(from, to);
        reveal(from, p.line);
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
      load: (whole) => {
        const a = area.current;
        if (!a) return;
        a.focus({ preventScroll: true });
        applyEdit(a, { from: 0, to: a.value.length, insert: whole, selStart: 0, selEnd: 0 }, onTextRef.current);
        if (frame.current) {
          frame.current.scrollTop = 0;
          frame.current.scrollLeft = 0;
        }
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
  // The numbers' column fits the longest number.
  const sheet = { "--gw": `calc(${String(rows.length).length}ch + 22px)` } as CSSProperties;
  return (
    // As tall as the text (at least 16 lines), up to most of the window; then it scrolls.
    <div className={`code-edit ${wrap ? "wrap" : "nowrap"} ${errs ? "has-err" : ""}`} ref={frame}>
      <div className="code-sheet" style={sheet}>
        <div className="code-mirror" aria-hidden="true">
          {rows.map((r) => (
            <Row key={r.n} {...r} />
          ))}
        </div>
        <textarea
          ref={area}
          className="code-area"
          aria-label={label}
          aria-invalid={errs}
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          wrap={wrap ? "soft" : "off"}
          placeholder={placeholder}
          value={text}
          onChange={(e) => onText(e.target.value)}
          onKeyDown={onKeyDown}
        />
      </div>
    </div>
  );
}

interface Cut {
  /** Offsets within the line. */
  from: number;
  to: number;
  level: Level;
  /** The mark's start in the whole text, on the line where it starts (found by a jump). */
  first: number | null;
}

interface RowProps {
  n: number;
  line: string;
  cuts: Cut[];
  /** The cuts as one string, so an unchanged line is not drawn again. */
  sig: string;
  level?: Level;
  title?: string;
}

/** One line: its number (marked with the line's worst problem) and its text, the marks' pieces underlined. */
const Row = memo(
  function Row({ n, line, cuts, level, title }: RowProps) {
    const pieces: React.ReactNode[] = [];
    let at = 0;
    for (const c of cuts) {
      if (c.from > at) pieces.push(line.slice(at, c.from));
      pieces.push(
        <mark key={c.from} className={`code-under ${c.level}`} data-from={c.first ?? undefined} data-testid={c.level === "error" ? "code-underline-error" : "code-underline-warning"}>
          {c.to > c.from ? line.slice(c.from, c.to) : " "}
        </mark>,
      );
      at = c.to;
    }
    if (at < line.length) pieces.push(line.slice(at));
    return (
      <div className="code-row" data-line={n}>
        <span className={`code-num ${level ?? ""}`} title={title}>
          {n}
        </span>
        <span className="code-line">{pieces}</span>
      </div>
    );
  },
  (a, b) => a.n === b.n && a.line === b.line && a.sig === b.sig && a.level === b.level && a.title === b.title,
);

function toSpan(text: string, p: CodePlace): { from: number; to: number } {
  const [from, to] = rangeOf(text, p.line, p.col, p.endLine, p.endCol);
  return { from, to };
}
