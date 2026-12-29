// Reading again after something changed (a save, a job that ended, another data folder).
import type { Query, QueryClient, QueryFilters } from "@tanstack/react-query";

/** Reads again what a page shows of these queries (all, without filters); resolves once that is there. A first read still
 * under way is asked anew: it may have been answered before the change, and invalidateQueries alone would wait for it and
 * keep it as the newest. A strategy saved right after it opened then said 草稿 for good, its check knowing of no such
 * version. */
export function askAgain(client: QueryClient, filters: Pick<QueryFilters, "queryKey" | "predicate"> = {}): Promise<void> {
  const first = (q: Query) => q.state.data === undefined && (filters.predicate?.(q) ?? true);
  void client.cancelQueries({ ...filters, fetchStatus: "fetching", predicate: first });
  return client.invalidateQueries(filters);
}
