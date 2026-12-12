// A strategy file read for the code window: a JSON or text file as typed (UTF-8, with or without its BOM, or UTF-16
// marked by its BOM). A file holding several strategies (a JSON array, or an old .wqstrategy export) is not loaded:
// it is imported in 我的策略 (F12 will let one of them be chosen here). Nothing here talks to the backend; the text is
// checked by the code window as if it had been typed.

/** The backend's limit on a strategy's code (wequant.jsontext MAX_CODE), in characters (code points). */
export const MAX_CODE = 200_000;

export type FileText = { ok: true; text: string; name: string } | { ok: false; why: "not_text" | "too_long"; chars?: number } | { ok: false; why: "many"; count: number };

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

/** How many strategies a file of several holds: a JSON array (one strategy each), or an old .wqstrategy export (one
 * strategy, its versions); null for anything else, which loads as the code it is. */
export function strategiesIn(text: string): number | null {
  const head = text.trimStart()[0];
  if (head !== "[" && head !== "{") return null;
  let doc: unknown;
  try {
    doc = JSON.parse(text);
  } catch {
    return null;
  }
  if (Array.isArray(doc)) return doc.length;
  const d = doc as { format?: unknown; name?: unknown; versions?: unknown };
  return d && d.format === 1 && typeof d.name === "string" && Array.isArray(d.versions) ? 1 : null;
}

/** The text a strategy file loads as, or why it cannot. */
export function fileText(bytes: Uint8Array, name: string): FileText {
  // Far over the limit whatever the encoding (at most 4 bytes a character): refused without reading it.
  if (bytes.length > MAX_CODE * 4 + 4) return { ok: false, why: "too_long" };
  const raw = decodeText(bytes);
  if (raw === null) return { ok: false, why: "not_text" };
  const text = raw.replace(/\r\n?/g, "\n");
  const n = chars(text);
  if (n > MAX_CODE) return { ok: false, why: "too_long", chars: n };
  const many = strategiesIn(text);
  if (many !== null) return { ok: false, why: "many", count: many };
  return { ok: true, text, name: baseName(name) };
}

export async function readStrategyFile(file: File): Promise<FileText> {
  if (file.size > MAX_CODE * 4 + 4) return { ok: false, why: "too_long" };
  return fileText(new Uint8Array(await file.arrayBuffer()), file.name);
}
