// 打开时自动更新, in the desktop app: the switch, and the update that starts without a click. The backend alone decides when
// (data status auto_update.start, looked at once more as the job starts); a page starts it when told to, once for each
// answer, and says nothing where it is refused after all.
import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { askAgain } from "./again";
import { useCallMutation } from "./client";
import { call } from "./http";
import type { AutoUpdate, JobInfo } from "./types.gen";

/** When the last one was asked for, on whatever page: only a later answer asks for another. */
let asked = 0;
/** After a refusal none is asked for until then, whatever the answers say. */
let quiet = 0;
const PAUSE = 60_000;

/** On every page. readAt: when the data status was read; idle: no update is going; onStart: it has started. */
export function useAutoUpdate(auto: AutoUpdate | undefined, readAt: number, idle: boolean, onStart: (job: JobInfo) => void) {
  const client = useQueryClient();
  const start = auto?.start === true && idle;
  useEffect(() => {
    if (!start || readAt <= asked || Date.now() < quiet) return;
    asked = Date.now();
    call("jobs_start", { kind: "data_update", request: {}, auto: true })
      .then(onStart, () => {
        quiet = Date.now() + PAUSE;
      })
      .finally(() => {
        void askAgain(client, { queryKey: ["jobs_list"] });
        void askAgain(client, { queryKey: ["data_status"] });
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [start, readAt, client]);
}

/** Turns it on or off. Turned on with days to update, the update starts at once: the data status then says so. */
export const useAutoSwitch = () => useCallMutation("settings_update", ["settings_show", "data_status"]);
