// Background jobs (wequant serve, round 2): start one, follow its progress over the event stream
// (GET /api/jobs/{id}/events?token=..., one `job` event per change, closed after the final state). In the desktop app the
// IPC transport follows it instead (transport.ts). A job belongs to a data folder: a page shows those of the folder in
// use only, but for the status bar's line about another one's.
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useCall } from "./client";
import { call, withToken } from "./http";
import { finished, isHere } from "./jobstate";
import { IPC, ipc } from "./transport";
import type { JobInfo } from "./types.gen";

export { finished };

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
        void client.invalidateQueries({ queryKey: ["runs_list"] });
        void client.invalidateQueries({ queryKey: ["jobs_list"] });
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
  const here = useCall("setup_status", {}).data?.home ?? null;
  const list = useCall("jobs_list", {}, { staleTime: 0 });
  const all = list.data?.jobs ?? [];
  return { list, here, mine: all.filter((j) => isHere(j, here)), elsewhere: here === null ? [] : all.filter((j) => !isHere(j, here)) };
}

/** The job a part of a page shows: the one started there, else the one found in the list. A job started before another
 * data folder was chosen goes on in its own folder, and is not this one's. */
export function useOwnJob(started: number | null, found: number | null, here: string | null): JobInfo | null {
  const first = useJob(started);
  const left = first !== null && !isHere(first, here);
  const second = useJob(started === null || left ? found : null);
  return started === null || left ? second : first;
}

/** When a job has ended, in any way, every page reads the data again: each part it committed is a new data version. Not
 * for a job that had ended before the page opened. */
export function useReadAgain(job: JobInfo | null, started: number | null) {
  const client = useQueryClient();
  const going = useRef<number | null>(null);
  const id = job?.id ?? null;
  const ended = finished(job);
  useEffect(() => {
    if (id === null) return;
    if (!ended) going.current = id;
    else if (going.current === id || started === id) void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "jobs_result" });
  }, [id, ended, started, client]);
}
