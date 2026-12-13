// The stock page's date range: which bars to ask the backend for. Dates only; nothing is computed from the data.

/** ISO date `months` before `iso` (the requested range only). */
export function monthsBefore(iso: string, months: number): string {
  const d = new Date(`${iso}T00:00:00Z`);
  d.setUTCMonth(d.getUTCMonth() - months);
  return d.toISOString().slice(0, 10);
}

/** ISO date `days` after `iso` (the requested range only; never applied to results). */
function daysAfter(iso: string, days: number): string {
  const d = new Date(`${iso}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + Math.round(days));
  return d.toISOString().slice(0, 10);
}

/** The dates asked for: `months` of bars ending on the last trading day, or, with a focus day, about as many before
 * it as after it (the bars before a decision day are what explain it), ending no later than the last trading day.
 * months null: all the data. */
export function dateWindow(months: number | null, last: string, first: string | null, focus: string | null): { start: string | null; end: string } {
  if (months === null) return { start: first, end: last };
  const half = daysAfter(focus ?? last, (months * 30.44) / 2);
  const end = focus && half < last ? half : last;
  return { start: monthsBefore(end, months), end };
}
