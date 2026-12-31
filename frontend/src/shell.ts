// What the desktop app does for the page besides the operations, the dialogs and the updates (src-tauri/src/log.rs):
// its log, and opening the log's folder, the page for reports or BaoStock's about blocked addresses in the system's own
// programs. null in a browser.
import { IN_APP } from "./update";

export interface Shell {
  /** Where the log is; null when the app has none. */
  logPath(): Promise<string | null>;
  show(what: "log" | "issues" | "blocked"): Promise<void>;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return (await import("@tauri-apps/api/core")).invoke<T>(command, args);
}

export const shell: Shell | null = IN_APP
  ? {
      logPath: () => invoke<string | null>("log_path"),
      show: (what) => invoke<void>("show", { what }),
    }
  : null;

/** What an error of a script says, with the place it comes from. */
function account(error: unknown): string {
  return error instanceof Error ? (error.stack?.includes(error.message) ? error.stack : `${error.message}\n${error.stack ?? ""}`) : String(error);
}

/** From now on an error that stops a script of the page is written in the app's log. */
export function logPageErrors() {
  if (!shell) return;
  const tell = (error: unknown) => void invoke("page_failed", { text: account(error) }).catch(() => undefined);
  addEventListener("error", (e) => tell(e.error ?? e.message));
  addEventListener("unhandledrejection", (e) => tell(e.reason));
}
