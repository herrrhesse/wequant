/** A stock as the pages show it: its name (when the backend has one) and its code. With link (or to, the stock page
 * with its context: the day, the run, where it was opened from) it opens the stock page; inside a clickable row the
 * link is taken alone (the row's own click does not run). */
export function Stock({ code, name, link = false, to }: { code: string; name?: string | null; link?: boolean; to?: string }) {
  const body = (
    <>
      {name ? <b>{name}</b> : <b>{code}</b>}
      {name && <span className="tiny muted"> {code}</span>}
    </>
  );
  return link || to ? (
    <a className="stock-ref" href={to ?? `#/stock/${encodeURIComponent(code)}`} onClick={(e) => e.stopPropagation()}>
      {body}
    </a>
  ) : (
    <span className="stock-ref">{body}</span>
  );
}
