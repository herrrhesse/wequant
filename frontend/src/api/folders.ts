// What the backend says about a folder the user chose for the data: does it exist, is it empty, does it hold WeQuant
// data, how much room its disk has. One shape (folderCheck.ts) for both backends:
//   the desktop app (IPC): folder_check, an operation of wq-service only (an App-only item of the contract);
//   wequant serve (HTTP): Python's fs_list of the folder and of its parent, read into the same shape. Where fs_list
//     answers not_ported (wq-service behind HTTP, as the browser tests have it; the app does without fs_list), it is
//     folder_check here too.
// The setup's folder step and the data page's 存储位置 read it through useFolderCheck.
import { useQuery } from "@tanstack/react-query";
import { useCall } from "./client";
import { type FolderCheck, type FolderState, fromListings } from "./folderCheck";
import { call, notPorted } from "./http";
import { IPC } from "./transport";

export type { FolderCheck, FolderKind, FolderState } from "./folderCheck";
export { buildSpace } from "./folderCheck";

function folderCheck(path: string, signal?: AbortSignal): Promise<FolderCheck> {
  return call("folder_check", { path }, signal);
}

function useAppFolderCheck(path: string | null): FolderState {
  const q = useQuery({
    queryKey: ["folder_check", { path }] as const,
    queryFn: ({ signal }) => folderCheck(path!, signal),
    enabled: path !== null,
    staleTime: 0,
    retry: false,
  });
  return { check: q.data ?? null, error: q.error, ready: q.isSuccess || q.isError, app: true };
}

function useWebFolderCheck(path: string | null): FolderState {
  const listing = useCall("fs_list", path !== null ? { path } : null, { staleTime: 0, retry: false });
  const appOnly = notPorted(listing.error);
  const app = useAppFolderCheck(appOnly ? path : null);
  const parentPath = listing.data?.parent ?? null;
  const parent = useCall("fs_list", parentPath ? { path: parentPath } : null, { staleTime: 0 });
  if (appOnly) return app;
  const waiting = !!listing.data && !!parentPath && !parent.data && !parent.isError;
  const check = path === null || waiting ? null : fromListings(path, listing.data, parent.data, listing.error);
  const error = check ? null : listing.error;
  return { check, error, ready: check !== null || !!error, app: false };
}

/** The check of the folder at path (null: none yet). The transport is fixed when the page loads, so one of the two
 * hooks runs for the page's whole life. */
export const useFolderCheck: (path: string | null) => FolderState = IPC ? useAppFolderCheck : useWebFolderCheck;
