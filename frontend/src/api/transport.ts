// How the page reaches the backend: one Transport, two implementations.
//   HTTP (http.ts, jobs.ts, files.ts): `wequant serve`, POST /api/<operation>, the job event stream, downloads and
//     uploads. The browser, the e2e tests and the desktop app's dev window (Vite proxies /api to Python) use it.
//   Tauri IPC (ipc.ts): the desktop app's own pages. invoke("op", {name, request, call}), invoke("op_unwanted",
//     {call}) for an answer the page does not wait for any more, the "wq:job" event, the system's
//     open and save dialogs for files and folders, and invoke("save_text") for a text the page made. Loaded on first
//     use, so the web build's main bundle does not carry it or @tauri-apps/*.
// IPC is used only on the bundled app's own origin, tauri://localhost (Linux, macOS) or http(s)://tauri.localhost
// (Windows), with window.__TAURI_INTERNALS__ there; anywhere else HTTP, also in the dev window, which shows
// http://127.0.0.1:5173 inside Tauri. To try IPC in the dev window, in its devtools:
//   localStorage.setItem("wequant.transport", "ipc"); location.reload()
// and localStorage.removeItem("wequant.transport") to go back. Elsewhere the key does nothing.
import type { Operation, Operations } from "./operations.gen";
import type { JobInfo } from "./types.gen";

type Request<O extends Operation> = Operations[O]["request"];
type Result<O extends Operation> = Operations[O]["result"];
export type ExportOp = "data_export" | "runs_export" | "runs_table_export" | "strategy_export";
export type ImportOp = "data_import" | "runs_import";

export interface Transport {
  /** Call one operation. Rejects with ApiError or Unreachable. */
  call<O extends Operation>(op: O, request: Request<O>, signal?: AbortSignal): Promise<Result<O>>;
  /** Follow a job: on() gets its JobInfo as it is and again at each change, until it has finished; returns stop. */
  follow(id: number, on: (job: JobInfo) => void): () => void;
  /** Run an export and put the file where the user wants it: HTTP downloads it; IPC asks where with the save dialog
   * and the op writes it there. name: what is exported, for the file name IPC suggests; a table's whole file name.
   * Rejects with Cancelled when the dialog is closed. */
  exportFile<O extends ExportOp>(op: O, request: Request<O>, name?: string): Promise<Result<O>>;
  /** Import a file with op: HTTP uploads the file the page chose; IPC asks for it with the open dialog (the page
   * chooses none) and the op reads it from its path. Rejects with Cancelled when the dialog is closed. */
  importFile<O extends ImportOp>(op: O, file?: File): Promise<Result<O>>;
}

/** The desktop app's own dialogs (IPC only). */
export interface Dialogs {
  /** The folder dialog: the chosen folder, null when closed. */
  pickFolder(options: { title: string; start: string }): Promise<string | null>;
  /** The file dialog for one or more files. Rejects with Cancelled when the dialog is closed. */
  pickFiles(options: { title: string; filter: { name: string; extensions: string[] } }): Promise<string[]>;
  /** A text the page made, saved where the save dialog the app opens says (fileName suggested); the page names no
   * path. Rejects with Cancelled when the dialog is closed, with Failed when the file could not be written. */
  saveText(fileName: string, text: string): Promise<void>;
}

/** The user closed a dialog without choosing: nothing happened, nothing to show. */
export class Cancelled extends Error {
  constructor() {
    super("cancelled");
  }
}

/** The desktop app could not do what the page asked outside the operations (no ErrorBody): the message is the
 * sentence to show. */
export class Failed extends Error {}

/** The localStorage key that turns IPC on in the dev window. */
export const TRANSPORT_KEY = "wequant.transport";

export interface Where {
  protocol: string;
  hostname: string;
  /** window.__TAURI_INTERNALS__ is there: the page runs in a Tauri window. */
  tauri: boolean;
  /** localStorage[TRANSPORT_KEY]. */
  override: string | null;
}

/** Whether the page talks IPC: in a Tauri window, on the bundled app's own origin or when asked to. */
export function wantsIpc(where: Where): boolean {
  if (!where.tauri) return false;
  return where.protocol === "tauri:" || where.hostname === "tauri.localhost" || where.override === "ipc";
}

/** This page's place (nothing in node, where the tests run). */
function here(): Where {
  const at = (globalThis as { location?: Location }).location;
  let override: string | null = null;
  try {
    override = globalThis.localStorage?.getItem(TRANSPORT_KEY) ?? null;
  } catch {
    // storage unavailable
  }
  return { protocol: at?.protocol ?? "", hostname: at?.hostname ?? "", tauri: "__TAURI_INTERNALS__" in globalThis, override };
}

/** Decided once, when the page loads. */
export const IPC = wantsIpc(here());

let loaded: Promise<Transport & Dialogs> | null = null;

/** The IPC transport, loaded on first use; a failed load is tried again next time. */
export function ipc(): Promise<Transport & Dialogs> {
  if (!loaded) {
    const loading = import("./ipc.ts").then((m) => m.load());
    loading.catch(() => {
      if (loaded === loading) loaded = null;
    });
    loaded = loading;
  }
  return loaded;
}
