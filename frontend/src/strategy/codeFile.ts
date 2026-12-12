// A strategy file as the browser reads it: a JSON or text file as typed (UTF-8, with or without its BOM, or UTF-16
// marked by its BOM). Nothing here talks to the backend. A file that may hold several strategies (a JSON array, an old
// .wqstrategy export, or one strategy wrapped with its name) is previewed by the backend (strategy_import_preview),
// which reads it as the import does; any other text is one strategy's code, checked by the code window as typed.

/** The backend's limit on a strategy's code (wequant.jsontext MAX_CODE), in characters (code points). */
export const MAX_CODE = 200_000;

/** The most a strategy file is read: the backend takes 2 MB of UTF-8 (S4.10), which UTF-16 can double. A bigger file
 * is refused without reading it. */
export const MAX_FILE = 8 * 1024 * 1024;

/** A file's text, or why it has none: not text, too big to read, or (for the code window) over MAX_CODE. */
export type FileText = { ok: true; text: string; name: string } | { ok: false; why: "not_text" | "too_big" | "too_long"; chars?: number };

/** The file's text: BOM-marked UTF-8 or UTF-16, else UTF-8; null when it is not text (a binary file). */
export function decodeText(bytes: Uint8Array): string | null {
  try {
    let text: string;
    if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(3));
    else if (bytes[0] === 0xff && bytes[1] === 0xfe) text = new TextDecoder("utf-16le", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(2));
    else if (bytes[0] === 0xfe && bytes[1] === 0xff) text = new TextDecoder("utf-16be", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(2));
    else text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
    // Valid UTF-8 can still be binary: a text file has no NUL and few control characters.
    if (text.includes("\u0000")) return null;
    const controls = text.match(/[\u0001-\u0008\u000e-\u001f]/g)?.length ?? 0;
    return controls > Math.max(8, text.length / 100) ? null : text;
  } catch {
    return null;
  }
}

/** Characters as the backend counts them (code points, not UTF-16 units). */
export function chars(text: string): number {
  let n = 0;
  for (const _ of text) n++;
  return n;
}

/** The file name without its extension, for a new strategy's name. */
export function baseName(file: string): string {
  return file.replace(/\.[^./\\]*$/, "") || file;
}

/** Whether the text may hold several strategies, or one wrapped with its name: a JSON array, an old .wqstrategy
 * export ({format, name, versions}), or {"strategy": {…}}. Those are read by the backend's import preview; anything
 * else (one strategy object, or text that is not JSON) loads as the code it is. */
export function wrapped(text: string): boolean {
  const head = text.trimStart()[0];
  if (head !== "[" && head !== "{") return false;
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return false;
  }
  if (Array.isArray(doc)) return true;
  const d = doc as Record<string, unknown> | null;
  if (!d || typeof d !== "object") return false;
  const s = d.strategy;
  return "format" in d || (!!s && typeof s === "object" && !Array.isArray(s));
}

/** A file's text with its line breaks as in the file (the import preview's positions count them); null when it is
 * not text. */
export function fileText(bytes: Uint8Array, name: string): FileText {
  if (bytes.length > MAX_FILE) return { ok: false, why: "too_big" };
  const text = decodeText(bytes);
  return text === null ? { ok: false, why: "not_text" } : { ok: true, text, name: baseName(name) };
}

/** The text as code for the code window: line breaks as LF (as the editor keeps them), at most MAX_CODE characters. */
export function codeText(text: string): { ok: true; text: string } | { ok: false; why: "too_long"; chars: number } {
  const code = text.replace(/\r\n?/g, "\n");
  const n = chars(code);
  return n > MAX_CODE ? { ok: false, why: "too_long", chars: n } : { ok: true, text: code };
}

export async function readStrategyFile(file: File): Promise<FileText> {
  if (file.size > MAX_FILE) return { ok: false, why: "too_big" };
  return fileText(new Uint8Array(await file.arrayBuffer()), file.name);
}
