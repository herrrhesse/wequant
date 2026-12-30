// Files between the browser and wequant serve: an export op writes into <home>/exports/ and the browser downloads it
// from GET /api/exports/<name>; an upload goes to PUT /api/imports/<name> and the import op reads the returned path.
// In the desktop app the system's save and open dialogs choose the file and the ops get its path (transport.ts).
// (Strategy files are not uploaded: their text goes to strategy_import_preview and strategy_import, see StrategyFiles.)
import { ApiError, authorized, call, noBackend, withToken } from "./http.ts";
import type { Operation, Operations } from "./operations.gen";
import { IPC, ipc, type ExportOp, type ImportOp } from "./transport.ts";
import type { ErrorBody } from "./types.gen";

/** What the page says after an export. */
export const EXPORTED = IPC ? "已导出" : "已导出，浏览器开始下载";

/** Run an export and hand the file to the browser as a download; in the desktop app, write it where the save dialog
 * says, name (what is exported) suggested. Answers what the export says; rejects with Cancelled when the dialog is
 * closed. */
export async function exportFile<O extends ExportOp>(op: O, request: Operations[O]["request"], name?: string): Promise<Operations[O]["result"]> {
  if (IPC) return (await ipc()).exportFile(op, request, name);
  const out = await call(op, request);
  const file = out.path.split(/[\\/]/).pop() ?? "";
  const a = document.createElement("a");
  a.href = await withToken(`api/exports/${encodeURIComponent(file)}`); // the token current now: call read it
  a.download = file;
  document.body.appendChild(a);
  a.click();
  a.remove();
  return out;
}

/** Upload a chosen file and import it with op; in the desktop app (no file: see ImportButton), the file the open dialog
 * chooses. Rejects with Cancelled when the dialog is closed. */
export async function importFile<O extends ImportOp>(op: O, file?: File): Promise<Operations[O]["result"]> {
  if (IPC) return (await ipc()).importFile(op, file);
  if (!file) throw new Error(`${op}: no file`);
  return call(op, { path: await uploaded(file, op) } as Operations[O]["request"]);
}

/** Upload a chosen file for op (over HTTP alone): the path op reads it from. */
export async function uploaded(file: File, op: Operation): Promise<string> {
  let r: Response;
  try {
    r = await authorized(`api/imports/${encodeURIComponent(file.name)}`, { method: "PUT", body: file });
  } catch (e) {
    throw noBackend(e, op);
  }
  const body = (await r.json().catch(() => null)) as { path?: string } | ErrorBody | null;
  if (!r.ok || !body || !("path" in body) || !body.path) throw new ApiError(r.status, body as ErrorBody, op);
  return body.path;
}

/** Bytes as KB / MB / GB: nothing is 0 KB, a few bytes are 1 KB (not shown as empty), unknown is "—". */
export function size(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined) return "—";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes <= 0) return "0 KB";
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

/** A text the page made (an example file) saved as a file: the browser downloads it (downloadText); the desktop app
 * asks where with the save dialog and writes it there, with the download's BOM. Rejects with Cancelled when the dialog
 * is closed. */
export async function saveText(fileName: string, text: string): Promise<void> {
  if (IPC) return (await ipc()).saveText(fileName, `\uFEFF${text}`);
  downloadText(fileName, text);
}

/** A text the browser saves as a file (an example file, an export made in the page). */
export function downloadText(fileName: string, text: string, type = "text/csv;charset=utf-8") {
  const url = URL.createObjectURL(new Blob(["﻿", text], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
