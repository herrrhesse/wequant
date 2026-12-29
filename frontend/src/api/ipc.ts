// The Tauri IPC transport (see transport.ts), for the desktop app's own pages. Operations go through the app's
// command invoke("op", {name, request}), which answers with the result's JSON text as raw bytes or rejects with the
// ErrorBody's JSON text (src-tauri/src/ops.rs): the text as wq-service writes it, the bytes `wequant serve` sends, so
// the page reads the same objects as over HTTP, keys in the same order, which some maps are shown in (a delisting's
// counts, a run's metrics); a call the page does not wait for any more is given up with invoke("op_unwanted", {call}), by
// the number op was given; job progress comes as the "wq:job" event, a JobInfo at each change (src-tauri/src/jobs.rs);
// files go through the system's open and save dialogs, and only their paths reach the export and import ops: nothing
// is uploaded or downloaded. A text the page made (an example file) goes to the app's save_text command, which asks
// where with the save dialog and writes it (src-tauri/src/files.rs). transport.ts loads this module on first use, and
// only here are @tauri-apps/* imported.
import { ApiError, isErrorBody, setDown, Unreachable } from "./http.ts";
import { finished } from "./jobstate.ts";
import type { Operation, Operations } from "./operations.gen";
import { Cancelled, type Dialogs, type ExportOp, type ImportOp, Failed, type Transport } from "./transport.ts";
import type { ErrorBody, JobInfo } from "./types.gen";

type Request<O extends Operation> = Operations[O]["request"];
type Result<O extends Operation> = Operations[O]["result"];

/** The event a job's changes come as (src-tauri/src/jobs.rs). */
export const JOB_EVENT = "wq:job";

/** The HTTP status `wequant serve` gives each exit (wequant/api/app.py), which the pages read from ApiError: Problem's
 * heading and retry button, the strategy page's 422. An operation the app does not know is USAGE unknown_operation,
 * as `wq op` says, so a 422 where HTTP says 404 no_route; nothing in the page treats no_route apart. */
const STATUS: Record<number, number> = { 2: 422, 3: 404, 4: 503, 5: 409, 70: 500, 130: 499 }; // USAGE, NOT_FOUND, UNREACHABLE, LOCKED, INTERNAL, INTERRUPTED

interface Filter {
  name: string;
  extensions: string[];
}

/** What the transport uses of @tauri-apps/api and @tauri-apps/plugin-dialog; the tests hand in their own. */
export interface Tauri {
  invoke(command: string, args: Record<string, unknown>): Promise<unknown>;
  listen(event: string, handler: (event: { payload: unknown }) => void): Promise<() => void>;
  /** One file or folder; null when the dialog is closed. */
  open(options: { title?: string; defaultPath?: string; directory?: boolean; filters?: Filter[] }): Promise<string | null>;
  save(options: { title?: string; defaultPath?: string; filters?: Filter[] }): Promise<string | null>;
}

const WQVER = { name: "WeQuant 数据版本", extensions: ["wqver"] };
const WQRUN = { name: "WeQuant 回测存档", extensions: ["wqrun"] };
/** The dialog of each file op: its title and the files it shows. */
const DIALOGS: Record<ExportOp | ImportOp, { title: string; filter: Filter }> = {
  data_export: { title: "导出数据版本", filter: WQVER },
  runs_export: { title: "导出回测存档", filter: WQRUN },
  strategy_export: { title: "导出策略", filter: { name: "策略文件", extensions: ["json"] } },
  data_import: { title: "导入数据版本", filter: WQVER },
  runs_import: { title: "导入回测存档", filter: WQRUN },
};

/** name as a file name every system takes: without the characters Windows refuses, no dot or blank at the ends, and no
 * longer than Linux takes (255 bytes, of which 200 here). "" where nothing is left, or a name Windows keeps for itself. */
export function fileName(name: string): string {
  // eslint-disable-next-line no-control-regex
  const taken = name.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "");
  let [cut, bytes] = ["", 0];
  for (const c of taken) {
    bytes += new TextEncoder().encode(c).length;
    if (bytes > 200) break;
    cut += c;
  }
  cut = cut.trim().replace(/[. ]+$/, "");
  return /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(cut) ? "" : cut;
}

/** The file name the save dialog suggests, after the backend's own (wequant/service/transfer.py, strategy_files.py).
 * name: the one strategy's exported. */
export function suggestedName<O extends ExportOp>(op: O, request: Request<O>, name = "", now = new Date()): string {
  if (op === "runs_export") return `${(request as Request<"runs_export">).id}.wqrun`;
  if (op === "data_export") {
    const version = (request as Request<"data_export">).data_version;
    return version ? `v${version}.wqver` : "数据版本.wqver";
  }
  const own = fileName(name);
  if (own) return `${own}.json`;
  const day = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, "0")).join("-");
  return `策略-${day}.json`;
}

/** p, or the signal's reason once it aborts: an IPC call cannot be taken back, its late answer is dropped. giveUp: then
 * told, so that the app stops what it computes for it. */
function abortable<T>(p: Promise<T>, signal: AbortSignal, giveUp: () => void): Promise<T> {
  return new Promise((ok, fail) => {
    const abort = () => {
      giveUp();
      fail(signal.reason);
    };
    signal.addEventListener("abort", abort, { once: true });
    p.then(ok, fail).finally(() => signal.removeEventListener("abort", abort));
  });
}

/** The result op answers with, its JSON text as raw bytes (an ArrayBuffer; numbers where Tauri writes the answer into
 * a script), read as fetch's json() reads a body: UTF-8, the objects' keys in the text's order. */
function result(raw: unknown): unknown {
  const bytes = Array.isArray(raw) ? new Uint8Array(raw) : (raw as ArrayBuffer | ArrayBufferView);
  return JSON.parse(new TextDecoder().decode(bytes));
}

/** The ErrorBody op rejects with, from its JSON text; null for anything else, such as Tauri refusing the call. */
function errorBody(rejected: unknown): ErrorBody | null {
  if (typeof rejected !== "string") return null;
  try {
    const body: unknown = JSON.parse(rejected);
    return isErrorBody(body) ? body : null;
  } catch {
    return null;
  }
}

/** Stop listening; a failure to stop is nothing the page can act on. */
function quietly(unlisten: () => void) {
  void Promise.resolve()
    .then(unlisten)
    .catch(() => undefined);
}

/** The IPC transport over the given functions of @tauri-apps/*. */
export function ipcTransport(tauri: Tauri): Transport & Dialogs {
  /** The last number given to a call that may be given up. From the time on, so that none is of a call the page made
   * before it was loaded again. */
  let numbered = Date.now();
  const ask = (name: string, request: unknown, signal?: AbortSignal): Promise<unknown> => {
    if (!signal) return tauri.invoke("op", { name, request });
    const call = ++numbered;
    // Nothing is lost if this is refused: the answer comes, and is dropped.
    return abortable(tauri.invoke("op", { name, request, call }), signal, () => void tauri.invoke("op_unwanted", { call }).catch(() => undefined));
  };
  /** The operation's result; its ErrorBody as ApiError; no answer from the app at all (no Tauri, the call refused)
   * as Unreachable, like HTTP without a server. */
  const call = async <O extends Operation>(op: O, request: Request<O>, signal?: AbortSignal): Promise<Result<O>> => {
    if (signal?.aborted) throw signal.reason;
    let raw: unknown;
    try {
      raw = await ask(op, request, signal);
    } catch (e) {
      if (signal?.aborted) throw e;
      const body = errorBody(e);
      if (!body) {
        setDown(true);
        throw new Unreachable(op);
      }
      setDown(false);
      throw new ApiError(STATUS[body.exit] ?? 500, body, op);
    }
    setDown(false);
    return result(raw) as Result<O>;
  };

  /** The job's changes from the event, newest only (by seq), after its state now from jobs_show, which the event does
   * not repeat; without the event (listening refused), jobs_show every 800 ms as HTTP does without its stream. */
  const follow = (id: number, on: (job: JobInfo) => void) => {
    let stopped = false;
    let seq = -1;
    let unlisten: (() => void) | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      stopped = true;
      clearTimeout(timer);
      if (unlisten) quietly(unlisten);
      unlisten = null;
    };
    const take = (job: JobInfo) => {
      if (stopped || job.id !== id || job.seq <= seq) return;
      seq = job.seq;
      on(job);
      if (finished(job)) stop();
    };
    const poll = () => {
      if (stopped) return;
      call("jobs_show", { id }).then(
        (job) => {
          take(job);
          if (!stopped) timer = setTimeout(poll, 800);
        },
        () => {
          if (!stopped) timer = setTimeout(poll, 1500);
        },
      );
    };
    tauri
      .listen(JOB_EVENT, (event) => take(event.payload as JobInfo))
      .then((un) => {
        if (stopped) return quietly(un);
        unlisten = un;
        call("jobs_show", { id }).then(take, () => undefined);
      }, poll);
    return stop;
  };

  const exportFile = async <O extends ExportOp>(op: O, request: Request<O>, name?: string) => {
    const { title, filter } = DIALOGS[op];
    const path = await tauri.save({ title, defaultPath: suggestedName(op, request, name), filters: [filter] });
    if (path === null) throw new Cancelled();
    await call(op, { ...request, path } as Request<O>);
  };

  const importFile = async <O extends ImportOp>(op: O) => {
    const { title, filter } = DIALOGS[op];
    const path = await tauri.open({ title, filters: [filter] });
    if (path === null) throw new Cancelled();
    return call(op, { path } as Request<O>);
  };

  const pickFolder = ({ title, start }: { title: string; start: string }) => tauri.open({ title, defaultPath: start || undefined, directory: true });

  /** save_text answers with the path written, or null when the dialog was closed; it fails with the page's words. */
  const saveText = async (fileName: string, text: string) => {
    let saved: unknown;
    try {
      saved = await tauri.invoke("save_text", { fileName, text });
    } catch (e) {
      throw new Failed(typeof e === "string" ? e : JSON.stringify(e));
    }
    if (saved === null) throw new Cancelled();
  };

  return { call, follow, exportFile, importFile, pickFolder, saveText };
}

/** The transport over the real @tauri-apps/*, each loaded now. */
export async function load(): Promise<Transport & Dialogs> {
  const [core, event, dialog] = await Promise.all([import("@tauri-apps/api/core"), import("@tauri-apps/api/event"), import("@tauri-apps/plugin-dialog")]);
  return ipcTransport({
    invoke: (command, args) => core.invoke(command, args),
    listen: (name, handler) => event.listen(name, handler),
    open: async (options) => {
      const chosen = await dialog.open({ ...options, multiple: false });
      return typeof chosen === "string" ? chosen : null;
    },
    save: (options) => dialog.save(options),
  });
}
