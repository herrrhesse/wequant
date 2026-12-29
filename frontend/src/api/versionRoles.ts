// The kept data versions by their roles, in the desktop app, which keeps four at most: the one in use, the one before
// it, one being watched and the reliable one.
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { askAgain } from "./again";
import { useCall } from "./client";
import { ApiError, call } from "./http";
import type { KeptVersion, KeptVersions, VersionChangeRequest } from "./types.gen";

export type Role = KeptVersion["roles"][number];
export type NoCandidate = NonNullable<KeptVersions["no_candidate"]>;
export type Action = VersionChangeRequest["action"];

/** The kept versions; answers also when the one in use does not read. */
export const useKeptVersions = (enabled = true) => useCall("data_versions", enabled ? {} : null);

/** Changes a role, or says what that would do. After a change every page reads the data again, and after a refusal because
 * the versions are others by now: another one may be in use too, and what is asked next goes by what was read last. */
export function useVersionChange() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (request: VersionChangeRequest) => call("data_version_change", request),
    onSuccess: (_, request) => (request.dry_run ? undefined : askAgain(client)),
    onError: (error) => (outdated(error) ? askAgain(client) : undefined),
  });
}

/** Refused because the versions are not those of the list any more. */
export const outdated = (error: unknown) => error instanceof ApiError && !!error.body.detail?.some((d) => d.code === "versions_changed" || d.code === "version_not_kept");
