// The folder check's shape and the parts of it that need no React (see folders.ts for the hooks): the setup's folder
// step and the data page's 存储位置 read it. FolderCheck is generated from the App-only part of the contract
// (contract/app-models.schema.json).
import { ApiError } from "./http.ts";
import type { BuildEstimate, FolderCheck, Listing } from "./types.gen";

export type { FolderCheck } from "./types.gen";

/** missing: not there (made when used); empty: there, nothing in it; app_data: the desktop app's data, usable as it
 * is; python_data: the Python version's data folder, which the desktop app cannot read; incomplete: WeQuant data of
 * another format or with files missing; other: other files or folders, no WeQuant data. */
export type FolderKind = FolderCheck["kind"];

/** BuildEstimate's App-only field: about how much the build takes on the disk (estimated on the high side), null when
 * not known. Python's estimate has none; the desktop app's once data_build_estimate is ported there. */
export type AppBuildEstimate = BuildEstimate & { bytes?: number | null };

/** What a build of this estimate takes on the disk, when the backend says. */
export function buildBytes(estimate: BuildEstimate | undefined): number | null {
  return (estimate as AppBuildEstimate | undefined)?.bytes ?? null;
}

/** The folder check of path, or why it could not be made (an ApiError: no_access, inside_app_folder, ...). */
export interface FolderState {
  check: FolderCheck | null;
  error: unknown;
  /** The check or its error is in. */
  ready: boolean;
}

/** fs_list's answers as a FolderCheck: the folder's listing, its parent's (whose row of it says whether it holds
 * data, and how big it is), or the listing's error. A folder that is not there (404) is missing; other errors are
 * the caller's to show. Python's listing has no files: a folder with files and no folders reads as empty, and
 * data_use_home refuses it when used. */
export function fromListings(path: string, listing: Listing | undefined, parent: Listing | undefined, error: unknown): FolderCheck | null {
  if (error instanceof ApiError && error.status === 404)
    return { path, kind: "missing", why: null, free_bytes: null, data_bytes: null, has_dirs: false };
  if (!listing) return null;
  const row = parent?.dirs.find((d) => d.path === listing.path);
  const hasDirs = listing.dirs.length > 0;
  const kind: FolderKind = row?.is_wequant_home ? "app_data" : hasDirs ? "other" : "empty";
  return {
    path: listing.path,
    kind,
    why: null,
    free_bytes: listing.free_bytes,
    data_bytes: kind === "app_data" ? (row?.size_bytes ?? null) : null,
    has_dirs: hasDirs,
  };
}
