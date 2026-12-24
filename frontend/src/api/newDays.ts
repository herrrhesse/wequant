// A page may stay open for days, and whether there are new days to update is only said when asked: so it is asked when
// the user comes back to the window, and every now and then while it stays in sight.
import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { peek } from "./http";
import { readAgain } from "./jobs";
import type { DataStatus } from "./types.gen";

const MINUTE = 60_000;
/** How old the last look is before the next: on coming back to the window, and while it stays in sight. */
const BACK = MINUTE;
const STAYING = 10 * MINUTE;

/** When the data status was last looked at, on whatever page that was. */
let looked = Date.now();

/** On every page: reads the data status again once it says other than what is shown. Nothing else is asked again, unless
 * the data themselves are others by now (updated from the command line, say): then every page reads them. busy: a job
 * changes the data, and every page reads them again at each part it saves and at its end. */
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
      const now = await peek("data_status", {});
      const shown = client.getQueryData<DataStatus>(["data_status", {}]);
      if (gone || !now || !shown) return;
      if (now.data_version !== shown.data_version || now.home !== shown.home) readAgain(client);
      else if (now.update_due !== shown.update_due) void client.invalidateQueries({ queryKey: ["data_status"] });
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
