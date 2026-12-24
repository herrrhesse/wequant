// Which backend answers: the desktop app's (Rust) or the Python version's. They have the same operations, but the app
// decides on data problems by itself, so none wait for the user, and it keeps the data versions by their roles.
import { unread, useCall } from "./client";
import { LATER } from "./later";
import { IPC } from "./transport";
import type { Operation } from "./operations.gen";

/** Whether the desktop app's backend answers; null until it is known. Inside the app always; over HTTP the settings
 * tell, which have a number of data versions to keep only in Python (where they do not read, it is taken for that). */
export function useAppBackend(): boolean | null {
  const settings = useCall("settings_show", IPC ? null : {});
  if (IPC) return true;
  return settings.data ? settings.data.keep_versions === null : unread(settings) ? false : null;
}

/** Whether the pages offer what needs the operation; null until it is known which backend answers. */
export function useOffered(operation: Operation): boolean | null {
  const app = useAppBackend();
  return !LATER.includes(operation) || (app === null ? null : !app);
}
