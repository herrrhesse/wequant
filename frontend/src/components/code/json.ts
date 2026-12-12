// Pure helpers for the strategy code (a JSON text) in the editor: re-indenting it without changing any token, the
// keys Tab and Enter, and where the backend's line and column sit in the text. Nothing here checks the strategy: the
// backend reads the code and says what is wrong with it; these only lay the text out.
import { offsetOf } from "../formula/source.ts";

type Tok = {
  t: "{" | "}" | "[" | "]" | ":" | "," | "v";
  s: string;
  at: number;
};

const NUMBER = /-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/y;
const STRING = /"(?:[^"\\\u0000-\u001f]|\\["\\/bfnrt]|\\u[0-9a-fA-F]{4})*"/y;

/** The tokens of strict JSON (RFC 8259), each with its text as written; the offset of the first bad character. */
function lex(text: string): Tok[] | number {
  const out: Tok[] = [];
  let i = 0;
  while (i < text.length) {
    const c = text[i]!;
    if (c === " " || c === "\t" || c === "\n" || c === "\r") {
      i++;
      continue;
    }
    if (c === "{" || c === "}" || c === "[" || c === "]" || c === ":" || c === ",") {
      out.push({ t: c, s: c, at: i });
      i++;
      continue;
    }
    const re = c === '"' ? STRING : c === "-" || (c >= "0" && c <= "9") ? NUMBER : null;
    if (re) {
      re.lastIndex = i;
      const m = re.exec(text);
      if (!m) return i;
      out.push({ t: "v", s: m[0], at: i });
      i += m[0].length;
      continue;
    }
    const word = ["true", "false", "null"].find((w) => text.startsWith(w, i));
    if (!word) return i;
    out.push({ t: "v", s: word, at: i });
    i += word.length;
  }
  return out;
}

export type Formatted = { ok: true; text: string } | { ok: false; at: number };

/** Longest line a list of plain values stays on (a stock list, a pair of numbers); longer, one value a line. */
const INLINE = 100;

/**
 * The JSON re-indented two spaces a level, every token kept as written: strings (formulas) and numbers are not
 * re-encoded, and a repeated key stays (the backend reports it). A list of plain values stays on one line when it
 * fits. Text that is not JSON is not changed: the offset where it stops being JSON.
 */
export function formatJson(text: string): Formatted {
  const toks = lex(text);
  if (typeof toks === "number") return { ok: false, at: toks };
  let i = 0;
  const end = text.length;
  // Each value as lines; the caller puts them at its indent.
  const value = (pad: string, lead: string): string | number => {
    const k = toks[i];
    if (!k) return end;
    if (k.t === "v") {
      i++;
      return k.s;
    }
    if (k.t !== "{" && k.t !== "[") return k.at;
    const close = k.t === "{" ? "}" : "]";
    i++;
    if (toks[i]?.t === close) {
      i++;
      return k.t + close;
    }
    const inner = `${pad}  `;
    const items: string[] = [];
    let plain = true;
    for (;;) {
      let key = "";
      if (k.t === "{") {
        const n = toks[i];
        if (!n || n.t !== "v" || n.s[0] !== '"') return n?.at ?? end;
        i++;
        if (toks[i]?.t !== ":") return toks[i]?.at ?? end;
        i++;
        key = `${n.s}: `;
      }
      if (toks[i]?.t === "{" || toks[i]?.t === "[") plain = false;
      const v = value(inner, key);
      if (typeof v === "number") return v;
      items.push(key + v);
      const sep = toks[i];
      if (sep?.t === ",") {
        i++;
        continue;
      }
      if (sep?.t === close) {
        i++;
        break;
      }
      return sep?.at ?? end;
    }
    const one = `${k.t}${items.join(", ")}${close}`;
    if (k.t === "[" && plain && pad.length + lead.length + one.length + 1 <= INLINE) return one;
    return `${k.t}\n${items.map((x) => inner + x).join(",\n")}\n${pad}${close}`;
  };
  const out = value("", "");
  if (typeof out === "number") return { ok: false, at: out };
  if (i < toks.length) return { ok: false, at: toks[i]!.at };
  return { ok: true, text: out + (text.endsWith("\n") ? "\n" : "") };
}

/** A change to the text: replace [from, to) with insert, then select [selStart, selEnd). */
export interface TextEdit {
  from: number;
  to: number;
  insert: string;
  selStart: number;
  selEnd: number;
}

const lineStart = (text: string, at: number) => text.lastIndexOf("\n", at - 1) + 1;

/**
 * Tab: two spaces at the caret (or in place of a selection within a line); with lines selected, those lines move
 * two spaces in. Shift+Tab takes up to two spaces off the front of the caret's or the selected lines.
 */
export function tabEdit(text: string, start: number, end: number, shift: boolean): TextEdit | null {
  const multi = text.slice(start, end).includes("\n");
  if (!shift && !multi)
    return {
      from: start,
      to: end,
      insert: "  ",
      selStart: start + 2,
      selEnd: start + 2,
    };
  const from = lineStart(text, start);
  // A selection that ends at the very start of a line does not take that line.
  const last = end > start && text[end - 1] === "\n" ? end - 1 : end;
  const stop = text.indexOf("\n", last);
  const to = stop < 0 ? text.length : stop;
  const lines = text.slice(from, to).split("\n");
  let firstShift = 0;
  let total = 0;
  const moved = lines.map((l, n) => {
    if (!shift) {
      if (n === 0) firstShift = 2;
      total += 2;
      return `  ${l}`;
    }
    const cut = l.startsWith("  ") ? 2 : l.startsWith(" ") ? 1 : 0;
    if (n === 0) firstShift = -cut;
    total -= cut;
    return l.slice(cut);
  });
  const insert = moved.join("\n");
  if (insert === text.slice(from, to)) return null;
  const selStart = Math.max(from, start + firstShift);
  const selEnd = multi ? end + total : Math.max(from, end + firstShift);
  return { from, to, insert, selStart, selEnd };
}

const PAIRS: Record<string, string> = { "{": "}", "[": "]" };

/**
 * Enter: a new line at the indentation of the caret's line, two spaces more after an opening { or [. Between a
 * bracket and its closing one, the closing one goes to a line of its own.
 */
export function enterEdit(text: string, start: number, end: number): TextEdit {
  const from = lineStart(text, start);
  const pad = /^[ \t]*/.exec(text.slice(from, start))![0];
  const before = text.slice(from, start).trimEnd().slice(-1);
  const after = text.slice(end).match(/^[ \t]*(.)/)?.[1];
  const open = before in PAIRS;
  const inner = open ? `${pad}  ` : pad;
  if (open && after === PAIRS[before]) {
    const insert = `\n${inner}\n${pad}`;
    return {
      from: start,
      to: end,
      insert,
      selStart: start + 1 + inner.length,
      selEnd: start + 1 + inner.length,
    };
  }
  const insert = `\n${inner}`;
  return {
    from: start,
    to: end,
    insert,
    selStart: start + insert.length,
    selEnd: start + insert.length,
  };
}

/** A place the backend reports (1-based line and column in UTF-16 units, the end exclusive) as offsets in the text;
 * at least one character, so an empty or missing end still marks something. */
export function rangeOf(text: string, line: number, col: number, endLine?: number | null, endCol?: number | null): [number, number] {
  const from = offsetOf(text, line, col);
  const to = endLine && endCol ? offsetOf(text, endLine, endCol) : from;
  if (to > from) return [from, to];
  // Nothing to cover: the character there, or (at a line's end) the one before, so the mark is visible.
  if (from < text.length && text[from] !== "\n") return [from, from + 1];
  return from > 0 && text[from - 1] !== "\n" ? [from - 1, from] : [from, from];
}

/** Marked spans in text order, each starting after the one before ends; the first span over a place wins. */
export function layMarks<T extends { from: number; to: number }>(marks: T[]): T[] {
  const sorted = [...marks].sort((a, b) => a.from - b.from || b.to - a.to);
  const out: T[] = [];
  let at = 0;
  for (const m of sorted) {
    if (m.to <= m.from) continue;
    if (m.from >= at) {
      out.push(m);
      at = m.to;
    } else if (m.to > at) {
      out.push({ ...m, from: at });
      at = m.to;
    }
  }
  return out;
}
