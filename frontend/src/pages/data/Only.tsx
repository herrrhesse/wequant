/** What a link for one stock and day lists, and a way back to all of them. */
export function Only({ code, date, all }: { code: string | null; date: string | null; all: string }) {
  return (
    <span className="tag acc">
      只看 {code} {date}{" "}
      <a className="link" href={all} aria-label="看全部">
        ×
      </a>
    </span>
  );
}
