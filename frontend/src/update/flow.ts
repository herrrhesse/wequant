// The desktop app's updates (plan P6, decided 2026-12-13). The app checks in the background when it starts and again
// once a day while it stays open; 关于 checks when asked. A newer version shows at the foot of the page with its notes
// (UpdateBar). 安装 downloads first, which may take half an hour and disturbs nothing; only then it asks, so that the app
// closes right after the user's yes and not at some later moment. It never installs while a background job (a build, a
// data update, a backtest) is queued or running: it says so, watches the jobs, and asks once they have all ended. A
// check of its own that fails says nothing; only a check the user asked for says why it failed. The app's side:
// src-tauri/src/updates.rs.
//
// No React and no Tauri here: the app's functions come in as Deps, so that the tests drive it with their own.
import { tx } from "../text.ts";

/** A newer version, as latest.json announces it. */
export interface Release {
  version: string;
  /** latest.json's notes, "" when it has none. */
  notes: string;
  date: string | null;
}

/** What a check says: this app's version, its system ("linux", "windows") and the newer version, if any. */
export interface Checked {
  current: string;
  os: string;
  update: Release | null;
}

/** Why the app could not check or install: its code (src-tauri/src/updates.rs) and message; `unanswered` when the app
 * gave no such reason (the command was refused, or there is no app). */
export interface Failure {
  code: string;
  message: string;
}

/** Bytes downloaded so far, of the total when the server says it; again: one address failed, and the download began anew
 * at another. */
export interface Progress {
  downloaded: number;
  total: number | null;
  again: boolean;
}

/** The background jobs queued or running, and their kinds (labels.job_kinds codes). */
export interface Busy {
  count: number;
  kinds: string[];
}

export interface Deps {
  /** invoke("update_check"); rejects with a Failure. */
  check(): Promise<Checked>;
  /** invoke("update_download", {version}), giving its progress; the app keeps the package, so that a second call
   * resolves at once. Rejects with a Failure. */
  download(version: string, progress: (p: Progress) => void): Promise<void>;
  /** invoke("update_install", {version}): the package downloaded; the app restarts once it is installed, so it resolves
   * only if the app did not. Rejects with a Failure. */
  install(version: string): Promise<void>;
  /** The jobs queued or running now (jobs_list); rejects when they cannot be listed. */
  busy(): Promise<Busy>;
  /** Ask the user; whether they said yes. */
  confirm(question: string): Promise<boolean>;
  now(): number;
  /** Call fn every ms milliseconds until the returned function is called. */
  every(ms: number, fn: () => void): () => void;
}

/** What 关于's 检查更新 says. */
export type Manual =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "latest"; current: string }
  | { kind: "found"; release: Release }
  | { kind: "failed"; failure: Failure };

/** Where installing the version found is. */
export type Install =
  | { kind: "idle" }
  | { kind: "downloading"; progress: Progress | null }
  | { kind: "jobs" } // asking the backend whether jobs are running
  | { kind: "waiting"; busy: Busy }
  | { kind: "asking" }
  | { kind: "installing" } // the app closes when it is done
  | { kind: "failed"; failure: Failure };

export interface State {
  /** This app's version, once a check has said it. */
  current: string | null;
  os: string;
  /** The newer version the last check found. */
  found: Release | null;
  /** The version the user put off with 以后再说: not shown again until a check finds another or 关于 finds it. */
  putOff: string | null;
  manual: Manual;
  install: Install;
}

export interface Updates {
  get(): State;
  subscribe(listener: () => void): () => void;
  /** The check at start, then the daily one; returns the function that stops the daily one. */
  start(): () => void;
  /** 关于's 检查更新. */
  checkNow(): Promise<void>;
  /** 以后再说 (also after a failed install). */
  putOff(): void;
  /** 安装: download, ask (after the jobs have ended, if any are running), then install. */
  install(): Promise<void>;
  /** 不等了: stop waiting for the jobs. */
  stopWaiting(): void;
}

/** A successful check is repeated a day later; a failed one an hour later (the app may have been offline). */
export const DAY = 24 * 3600 * 1000;
export const HOUR = 3600 * 1000;
/** How often the jobs are asked about while an install waits for them. */
export const POLL = 5000;

/** The version the foot of the page shows: the one found, unless put off while nothing is being installed. */
export function shown(s: State): Release | null {
  if (!s.found) return null;
  return s.install.kind === "idle" && s.found.version === s.putOff ? null : s.found;
}

/** A rejection as a Failure. */
export function failure(e: unknown): Failure {
  if (typeof e === "object" && e !== null && typeof (e as Failure).code === "string" && typeof (e as Failure).message === "string") {
    return { code: (e as Failure).code, message: (e as Failure).message };
  }
  return { code: "unanswered", message: typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e) };
}

export function createUpdates(deps: Deps): Updates {
  let state: State = { current: null, os: "", found: null, putOff: null, manual: { kind: "idle" }, install: { kind: "idle" } };
  const listeners = new Set<() => void>();
  const set = (patch: Partial<State>) => {
    state = { ...state, ...patch };
    listeners.forEach((l) => l());
  };
  let lastOk: number | null = null;
  let running: Promise<Checked> | null = null;
  let stopPolling: (() => void) | null = null;

  /** One check at a time: a check asked for while another runs gets its answer. */
  const check = (): Promise<Checked> => {
    running ??= deps
      .check()
      .then((c) => {
        lastOk = deps.now();
        set({ current: c.current, os: c.os, found: c.update });
        return c;
      })
      .finally(() => {
        running = null;
      });
    return running;
  };
  const quietly = () => void check().catch(() => undefined);

  const stopWaiting = () => {
    stopPolling?.();
    stopPolling = null;
  };

  /** Wait for the jobs, asking about them every POLL; once none is left, ask the user again. */
  const wait = (release: Release, busy: Busy) => {
    stopWaiting();
    set({ install: { kind: "waiting", busy } });
    let asking = false;
    stopPolling = deps.every(POLL, () => {
      if (asking) return;
      asking = true;
      deps
        .busy()
        .then((now) => {
          if (state.install.kind !== "waiting") return;
          if (now.count > 0) return set({ install: { kind: "waiting", busy: now } });
          stopWaiting();
          void proceed(release, true);
        }, () => undefined) // asked again at the next poll
        .finally(() => {
          asking = false;
        });
    });
  };

  /** The package is downloaded: ask and install, unless jobs are running; afterJobs: they have ended just now. */
  const proceed = async (release: Release, afterJobs: boolean): Promise<void> => {
    const free = async (): Promise<boolean> => {
      let busy: Busy;
      try {
        busy = await deps.busy();
      } catch (e) {
        set({ install: { kind: "failed", failure: { code: "jobs_unknown", message: failure(e).message } } });
        return false;
      }
      if (busy.count === 0) return true;
      wait(release, busy);
      return false;
    };
    set({ install: { kind: "jobs" } });
    if (!(await free())) return;
    set({ install: { kind: "asking" } });
    if (!(await deps.confirm(tx.update.question(release.version, state.os, afterJobs)))) {
      set({ install: { kind: "idle" } });
      return;
    }
    // A job may have started while the question was open.
    if (!(await free())) return;
    set({ install: { kind: "installing" } });
    try {
      await deps.install(release.version);
    } catch (e) {
      const f = failure(e);
      if (f.code === "jobs_running") wait(release, { count: 1, kinds: [] });
      else set({ install: { kind: "failed", failure: f } });
    }
  };

  return {
    get: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    start() {
      quietly();
      return deps.every(HOUR, () => {
        if (lastOk === null || deps.now() - lastOk >= DAY) quietly();
      });
    },
    async checkNow() {
      set({ manual: { kind: "checking" } });
      try {
        const c = await check();
        set(c.update ? { manual: { kind: "found", release: c.update }, putOff: null } : { manual: { kind: "latest", current: c.current } });
      } catch (e) {
        set({ manual: { kind: "failed", failure: failure(e) } });
      }
    },
    putOff() {
      set({ putOff: state.found?.version ?? null, install: state.install.kind === "failed" ? { kind: "idle" } : state.install });
    },
    async install() {
      const release = state.found;
      const k = state.install.kind;
      if (!release || !(k === "idle" || k === "failed")) return;
      set({ install: { kind: "downloading", progress: null } });
      try {
        await deps.download(release.version, (progress) => {
          if (state.install.kind === "downloading") set({ install: { kind: "downloading", progress } });
        });
      } catch (e) {
        set({ install: { kind: "failed", failure: failure(e) } });
        return;
      }
      await proceed(release, false);
    },
    stopWaiting() {
      stopWaiting();
      if (state.install.kind === "waiting") set({ install: { kind: "idle" } });
    },
  };
}
