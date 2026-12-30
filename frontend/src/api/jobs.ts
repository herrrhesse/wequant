// Background jobs (wequant serve, round 2): start one, follow its progress over the event stream
// (GET /api/jobs/{id}/events?token=..., one `job` event per change, closed after the final state). In the desktop app the
// IPC transport follows it instead (transport.ts). A job belongs to a data folder: a page shows those of the folder in
// use only, but for the status bar's line about another one's.
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { askAgain } from "./again";
import { useEffect, useState, useSyncExternalStore } from "react";
import { useCall } from "./client";
import { call, withToken } from "./http";
import { current, finished, isHere, movedTo, newest, stoppedFor } from "./jobstate";
import { IPC, ipc } from "./transport";
import type { JobInfo } from "./types.gen";

export { current, finished, newest };

/** The job's latest state: the stream while it runs. When the stream breaks, jobs_show (which reads a new token if the
 * server restarted) tells the state and the stream reopens with the token now current; a stream that breaks again
 * before its first event gives way to polling jobs_show. In the desktop app: the IPC transport's job events. */
export function useJob(id: number | null): JobInfo | null {
  const [job, setJob] = useState<JobInfo | null>(null);
  const client = useQueryClient();
  useEffect(() => {
    setJob(null);
    if (id === null) return;
    let closed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const done = (j: JobInfo) => {
      if (finished(j)) {
        void askAgain(client, { queryKey: ["runs_list"] });
        void askAgain(client, { queryKey: ["jobs_list"] });
      }
    };
    if (IPC) {
      let stop: (() => void) | null = null;
      ipc().then(
        (transport) => {
          if (!closed)
            stop = transport.follow(id, (j) => {
              setJob(j);
              done(j);
            });
        },
        () => undefined, // no IPC: every call says so already
      );
      return () => {
        closed = true;
        stop?.();
      };
    }
    const poll = () => {
      if (closed) return;
      call("jobs_show", { id }).then(
        (j) => {
          if (closed) return;
          setJob(j);
          done(j);
          if (!finished(j)) timer = setTimeout(poll, 800);
        },
        () => {
          if (!closed) timer = setTimeout(poll, 1500);
        },
      );
    };
    let source: EventSource | null = null;
    const follow = async (retry: boolean) => {
      let stream: EventSource;
      try {
        const url = await withToken(`/api/jobs/${id}/events`);
        if (closed) return;
        stream = new EventSource(url);
      } catch {
        poll();
        return;
      }
      source = stream;
      let heard = false;
      stream.addEventListener("job", (e) => {
        heard = true;
        const j = JSON.parse((e as MessageEvent<string>).data) as JobInfo;
        setJob(j);
        done(j);
        if (finished(j)) stream.close();
      });
      stream.onerror = () => {
        stream.close();
        if (closed) return;
        if (!heard && !retry) return poll();
        call("jobs_show", { id }).then(
          (j) => {
            if (closed) return;
            setJob(j);
            done(j);
            if (!finished(j)) void follow(heard);
          },
          () => poll(),
        );
      };
    };
    void follow(true);
    return () => {
      closed = true;
      source?.close();
      clearTimeout(timer);
    };
  }, [id, client]);
  return job?.id === id ? job : null; // not the one followed before
}

/** The jobs the backend lists: those of the data folder in use (here), and those of other folders. */
export function useJobs() {
  const home = useCall("setup_status", {}).data?.home ?? null;
  const list = useCall("jobs_list", {}, { staleTime: 0 });
  const all = list.data?.jobs ?? [];
  const here = movedTo(all) ?? home;
  return { list, here, mine: all.filter((j) => isHere(j, here)), elsewhere: here === null ? [] : all.filter((j) => !isHere(j, here)) };
}

/** The job a part of a page shows: the one started there, else the one found in the list. A job started before another
 * data folder was chosen goes on in its own folder, and is not this one's. started: also as jobs_start answered it,
 * which is what is shown until its first news: at no moment does the job seem not to be there, to be started again. */
export function useOwnJob(started: JobInfo | number | null, found: number | null, here: string | null): JobInfo | null {
  const answered = typeof started === "number" ? null : started;
  const first = useJob(answered?.id ?? (started as number | null)) ?? answered;
  const left = first !== null && !isHere(first, here);
  const second = useJob(started === null || left ? found : null);
  return started === null || left ? second : first;
}

/** Every page reads the data again. What a job did (jobs_result) stays as it is. */
export const readAgain = (client: QueryClient) => void askAgain(client, { predicate: (q) => q.queryKey[0] !== "jobs_result" });

/** On every page: once a move of the data folder uses the new place, every page reads the data again, from there. The
 * move may go on for a while then, deleting the old files. */
export function useMoved() {
  const client = useQueryClient();
  const home = useCall("setup_status", {}).data?.home ?? null;
  const { mine } = useJobs();
  const job = useJob(current(mine.filter((j) => j.kind === "data_relocate"))?.id ?? null);
  const to = movedTo(job ? [job] : []);
  const moved = home !== null && to !== null && to !== home;
  useEffect(() => {
    if (moved) readAgain(client);
  }, [moved, client]);
}

/** How far each job was when it was last seen, on whatever page that was: the last year of the piece it was filling in
 * (0: none yet), and the day up to which it had saved the data ("": nothing yet). */
const pieces = new Map<number, { year: number; day: string }>();

/** A job that takes long saves the data piece by piece, each a new data version, and every page reads the data again at
 * each, long before the job ends. History fills in some years at a time, the newest first: a piece is saved once the
 * job is at the next one's years. An update of many days says up to which day it has saved: the first time it does, a
 * piece is saved already. job: the data folder in use's. */
export function useReadEachPiece(job: JobInfo | null) {
  const client = useQueryClient();
  const id = job && !finished(job) ? job.id : undefined;
  const year = Number(job?.params.last_year ?? 0);
  const day = String(job?.params.last_day ?? "");
  useEffect(() => {
    if (id === undefined) return;
    const before = pieces.get(id);
    // Neither is said while the job waits its turn: it is then where it was.
    const now = { year: year || (before?.year ?? 0), day: day || (before?.day ?? "") };
    pieces.set(id, now);
    if (before && ((before.year && before.year !== now.year) || before.day !== now.day)) readAgain(client);
  }, [id, year, day, client]);
}

/** What the pages know of the jobs that ended. It is kept from page to page, so outside of their state, and found out only
 * once a page is drawn: what is drawn by it reads it with useNoted, which draws again as it changes. */
interface Noted {
  /** The jobs that had ended before the page was loaded; null: none listed yet. */
  past: ReadonlySet<number> | null;
  /** The updates that had ended when the data were read to be up to date, or were gone back from. */
  over: ReadonlySet<number>;
  /** The updates whose failure the user has closed. */
  closed: ReadonlySet<number>;
}
let noted: Noted = { past: null, over: new Set(), closed: new Set() };
const drawn = new Set<() => void>();
function note(more: Partial<Noted>) {
  noted = { ...noted, ...more };
  for (const again of drawn) again();
}
const watch = (again: () => void) => {
  drawn.add(again);
  return () => void drawn.delete(again);
};
const useNoted = () => useSyncExternalStore(watch, () => noted);

/** Whether a job ended since the page was loaded (WeQuant opened): what it did is still to be said, also to a user who was
 * on another page meanwhile. */
export function useJustEnded(): (job: JobInfo) => boolean {
  const { past } = useNoted();
  return (job) => finished(job) && past !== null && !past.has(job.id);
}

/** Whether the user has closed what is said of a failed update, and closing it: on every page. */
export function useClosed(): [(update: JobInfo) => boolean, (update: JobInfo) => void] {
  const { closed } = useNoted();
  return [(update) => closed.has(update.id), (update) => note({ closed: new Set([...noted.closed, update.id]) })];
}

/** The jobs known to have ended; null: none listed yet. Only useReadAgain's effect goes by it. */
let ended: ReadonlySet<number> | null = null;

const LEAVES_DATA: JobInfo["kind"][] = ["backtest", "backtest_sweep", "runs_rerun"];

/** When a job of the data folder in use has ended, in any way, every page reads the data again: each part it committed is
 * a new data version. From the list, which is read again whenever a job followed ends and on every page: so it is
 * noticed on whatever page the user is by then. Not for the jobs that had ended before, nor for those that
 * leave the data as they are. */
export function useReadAgain(jobs: JobInfo[] | undefined, here: string | null) {
  const client = useQueryClient();
  useEffect(() => {
    if (!jobs) return;
    const before = ended;
    const now = jobs.filter(finished);
    ended = new Set([...(before ?? []), ...now.map((j) => j.id)]);
    if (!noted.past) note({ past: ended });
    if (before && now.some((j) => !before.has(j.id) && (isHere(j, here) || j.kind === "data_relocate") && !LEAVES_DATA.includes(j.kind)))
      readAgain(client);
  }, [jobs, here, client]);
}

/** On every page: whether what an update did is no news any more once there are days to update. It left none, and these
 * are new ones; or the data are not those it made. jobs: the data folder in use's; due: whether it has days to update;
 * backFrom: the version gone back from. */
export function useOver(jobs: JobInfo[], due: boolean | null | undefined, backFrom: number | null): (update: JobInfo) => boolean {
  const { over } = useNoted();
  const end = () => {
    const more = jobs.filter((j) => j.kind === "data_update" && finished(j) && !noted.over.has(j.id));
    if (more.length > 0) note({ over: new Set([...noted.over, ...more.map((j) => j.id)]) });
  };
  useEffect(() => {
    if (due === false) end();
  });
  // Only when it is gone back: an update after that which fails, and so leaves the data as they are, is news.
  useEffect(() => {
    if (backFrom !== null) end();
  }, [backFrom]);
  return (update) => over.has(update.id);
}

/** The update that ended since the page was loaded and the jobs that stopped for it and did not go on, on every page
 * (jobstate.ts). */
export function useStoppedFor(jobs: JobInfo[] | undefined, here: string | null) {
  const { past } = useNoted();
  return jobs && past ? stoppedFor(jobs, here, past) : null;
}
