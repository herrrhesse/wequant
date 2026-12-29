// A backend warning as its sentence; the data-scope warnings (the strategy's scope goes beyond the stocks the data
// holds, wholly or before a date) carry a link to widen the data on the data page.
import type { Warning } from "../api/types.gen";
import { lb } from "../labels";
import { href } from "../router";

const WIDENED = ["scope_beyond_data", "scope_beyond_data_before"];
/** What the data lacks of a strategy's scope: said where its results are read. Widening the data does not help one on
 * an index the data has no member list of, as the App offers no list of the older indexes. */
export const SCOPE_WARNINGS = new Set([...WIDENED, "index_not_in_data"]);

/** A warning's title and sentence, in one line. */
export function WarningNote({ w }: { w: Warning }) {
  const title = lb().warningName(w.code);
  return (
    <>
      {title && <strong>{title}：</strong>}
      <span>
        <WarningText w={w} />
      </span>
    </>
  );
}

export function WarningText({ w }: { w: Warning }) {
  const text = lb().warning(w);
  const link = WIDENED.includes(w.code);
  // The backend's sentences end without a full stop; one goes in before the link that follows.
  return (
    <>
      {text}
      {link && text && !/[。！？]$/.test(text) ? "。" : ""}
      {link && (
        <>
          {" "}
          <a className="b nowrap" href={href.dataExtend()}>
            去扩大数据范围 ›
          </a>
        </>
      )}
    </>
  );
}
