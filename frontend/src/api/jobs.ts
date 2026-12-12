// Background jobs (wequant serve, round 2): start one, follow its progress over the event stream
// (GET /api/jobs/{id}/events?token=..., one `job` event per change, closed after the final state), cancel it. In the
// desktop app the IPC transport follows it instead (transport.ts).
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { call, withToken } from "./http";
import { finished } from "./jobstate";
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
  return job;
}

export const cancelJob = (id: number) => call("jobs_cancel", { id });
