// The updates of the desktop app's window (its dev window too): flow.ts over the app's update_check, update_download
// and update_install commands and its wq:update event (src-tauri/src/updates.rs), the jobs from jobs_list and the system's message box
// for the question. Not in a browser: `wequant serve` is updated with the Python package. @tauri-apps/* is loaded on
// first use, so the web build's main bundle does not carry it.
import { call } from "../api/http";
import { confirmed } from "../components/confirmed";
import { type Busy, type Checked, createUpdates, type Progress, type Updates } from "./flow";

/** The event the download's progress comes as. */
const PROGRESS_EVENT = "wq:update";

async function check(): Promise<Checked> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<Checked>("update_check");
}

async function download(version: string, progress: (p: Progress) => void): Promise<void> {
  const [{ invoke }, { listen }] = await Promise.all([import("@tauri-apps/api/core"), import("@tauri-apps/api/event")]);
  type Payload = Progress & { version: string };
  // Without the event the download goes on, only without a percentage.
  const unlisten = await listen<Payload>(PROGRESS_EVENT, ({ payload }) => {
    if (payload.version === version) progress({ downloaded: payload.downloaded, total: payload.total, again: payload.again });
  }).catch(() => () => undefined);
  try {
    await invoke("update_download", { version });
  } finally {
    unlisten();
  }
}

async function install(version: string): Promise<void> {
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("update_install", { version });
}

/** The jobs queued or running. An answer that fails, whatever it says, is no "none": it is thrown (Deps.busy). */
async function busy(): Promise<Busy> {
  const active = (await call("jobs_list", {})).jobs.filter((j) => j.state === "queued" || j.state === "running");
  return { count: active.length, kinds: [...new Set(active.map((j) => j.kind))] };
}

/** The page runs in a Tauri window. */
export const IN_APP = "__TAURI_INTERNALS__" in globalThis;

/** The app's updates; null in a browser. */
export const updates: Updates | null = IN_APP
  ? createUpdates({
      check,
      download,
      install,
      busy,
      confirm: confirmed,
      now: () => Date.now(),
      every: (ms, fn) => {
        const id = setInterval(fn, ms);
        return () => clearInterval(id);
      },
    })
  : null;
