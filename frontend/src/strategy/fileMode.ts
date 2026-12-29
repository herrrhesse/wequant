/** Whether a strategy file's text leaves open if its strategy n (from 1) was made in the form or as code: only its
 * settings, as people and AI write it, or a wrapper without a mode. An import takes it as code then, to keep its text,
 * though it opens in the form as well. */
export function isModeOpen(text: string, n: number): boolean {
  try {
    const file: unknown = JSON.parse(text.replace(/^\uFEFF/, ""));
    const one = (Array.isArray(file) ? file[n - 1] : file) as { strategy?: unknown; mode?: unknown } | null | undefined;
    if (typeof one !== "object" || one === null) return false;
    const wrapped = typeof one.strategy === "object" && one.strategy !== null && !Array.isArray(one.strategy);
    return !wrapped || one.mode === undefined;
  } catch {
    return false;
  }
}
