// "库里已经有": the saved versions a strategy in a file matches (ImportItem.saved_as), one entry per strategy.

/** A strategy as the library lists it (StrategyInfo's fields used here). */
export interface Listed {
  id: string;
  name: string;
  current_n: number;
}

/** The library's strategies the versions belong to, in their first order: a strategy matched only by its current
 * version is its name; otherwise its name with every version matched, oldest first ("名字（第 1、2 版）"). Versions of
 * strategies not in the list (not loaded yet) are left out. */
export function libraryHas(refs: { id: string; n: number }[], library: Listed[]): string[] {
  const found = new Map<string, Set<number>>();
  for (const r of refs) found.set(r.id, (found.get(r.id) ?? new Set()).add(r.n));
  const out: string[] = [];
  for (const [id, ns] of found) {
    const s = library.find((x) => x.id === id);
    if (!s) continue;
    const versions = [...ns].sort((a, b) => a - b);
    out.push(versions.length === 1 && versions[0] === s.current_n ? s.name : `${s.name}（第 ${versions.join("、")} 版）`);
  }
  return out;
}
