// Whether the data in use open, for every page. A manifest.json lost or damaged, or a file of the version in use, may be
// found out by any request, also while WeQuant is open: the data status read before that would go on saying all is well.
import { MutationCache, QueryCache, QueryClient } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import { askAgain } from "./again";
import { ApiError } from "./http";
import type { Operation } from "./operations.gen";

/** The refusal of data that do not open, whatever was asked of them. */
export const opensNot = (error: unknown): error is ApiError =>
  error instanceof ApiError && error.status === 422 && !!error.body.detail?.some((d) => d.code === "data_root_incomplete");

/** Why the data in use do not open, as the data status said last. Kept beside the query, whose error is gone for as long as
 * it is asked again: what is shown for it, and what is left out, would come and go with every part of a page that asks. */
let unopened: ApiError | null = null;
const drawn = new Set<() => void>();
function say(error: ApiError | null) {
  if (error === unopened) return;
  unopened = error;
  for (const again of drawn) again();
}

/** Null while they open, and until the data status has answered. */
export const useUnopened = (): ApiError | null =>
  useSyncExternalStore(
    (again) => {
      drawn.add(again);
      return () => void drawn.delete(again);
    },
    () => unopened,
  );

/** What says whether the data open, what their folder lacks and which versions are left. */
const TOLD_BY: Operation[] = ["data_status", "folder_check", "data_versions"];

/** The pages' queries. One refused because the data do not open has the data status asked again, once, where that said
 * otherwise before. */
export function queryClient(): QueryClient {
  const heard = (error: unknown) => {
    const status = client.getQueryState(["data_status", {}]);
    if (!opensNot(error) || unopened || status?.data === undefined || status.fetchStatus !== "idle") return;
    for (const operation of TOLD_BY) void askAgain(client, { queryKey: [operation] });
  };
  const client: QueryClient = new QueryClient({
    defaultOptions: { queries: { staleTime: Infinity, retry: false } },
    queryCache: new QueryCache({
      onSuccess: (_, query) => {
        if (query.queryKey[0] === "data_status") say(null);
      },
      onError: (error, query) => {
        if (query.queryKey[0] === "data_status") say(opensNot(error) ? error : null);
        else heard(error);
      },
    }),
    mutationCache: new MutationCache({ onError: heard }),
  });
  return client;
}
