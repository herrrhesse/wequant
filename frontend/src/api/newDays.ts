// A page may stay open for days, and whether there are new days to update is only said when asked: so it is asked when
// the user comes back to the window, and every now and then while it stays in sight.
import { useQueryClient } from "@tanstack/react-query";
import { askAgain } from "./again";
import { useEffect } from "react";
import { peek } from "./http";
import { readAgain } from "./jobs";
import type { DataStatus, KeptVersions } from "./types.gen";

const MINUTE = 60_000;
/** How old the last look is before the next: on coming back to the window, and while it stays in sight. */
const BACK = MINUTE;
const STAYING = 10 * MINUTE;

/** When the data status was last looked at, on whatever page that was. */
let looked = Date.now();

/** On every page: reads the data status again once it says other than what is shown. Nothing else is asked again, unless
 * the data themselves are others by now (updated from the command line, say): then every page reads them. busy: a job
 * changes the data, and every page reads them again at each part it saves and at its end.
 * In the desktop app the versions kept are looked at too on coming back to the window: the user may have put a missing
 * file back, or another window changed them. Where these are others, every page reads the data again as well. */
export function useNewDays(busy: boolean) {
  const client = useQueryClient();
  useEffect(() => {
    if (busy)
      return () => {
        looked = Date.now(); // read again as it ends
      };
    let gone = false;
    const look = async (after: number) => {
      if (document.hidden || Date.now() - looked < after) return;
      looked = Date.now();
      const kept = after === BACK ? client.getQueryData<KeptVersions>(["data_versions", {}]) : undefined;
      const keptNow = kept && (await peek("data_versions", {}));
      if (gone) return;
      if (keptNow && JSON.stringify(keptNow) !== JSON.stringify(kept)) return readAgain(client);
      const now = await peek("data_status", {});
      const shown = client.getQueryData<DataStatus>(["data_status", {}]);
      if (gone || !now || !shown) return;
      if (now.data_version !== shown.data_version || now.home !== shown.home) readAgain(client);
      // One that is to start by itself is read again though it was so before: it was refused then (autoUpdate.ts).
      else if (now.update_due !== shown.update_due || now.auto_update?.start || JSON.stringify(now.auto_update) !== JSON.stringify(shown.auto_update))
        void askAgain(client, { queryKey: ["data_status"] });
    };
    const back = () => void look(BACK);
    const staying = () => void look(STAYING);
    staying();
    const timer = setInterval(staying, MINUTE);
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      gone = true;
      clearInterval(timer);
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  }, [client, busy]);
}
