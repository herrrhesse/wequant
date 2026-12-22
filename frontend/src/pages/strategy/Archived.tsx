// An archived strategy open in an editor: says so, with a way to restore it. It opens, runs and saves as any other; a
// save leaves it archived.
import { useCall, useCallMutation } from "../../api/client";
import { Problem } from "../../components/Problem";
import { archivedOf, EVERY } from "../../strategy/archived";
import { st } from "./text";

export function Archived({ id }: { id: string }) {
  const list = useCall("strategy_list", EVERY);
  const restore = useCallMutation("strategy_archive", ["strategy_list", "strategy_versions"]);
  if (!archivedOf(list.data).some((s) => s.id === id)) return null;
  return (
    <>
      <div className="row small" role="note" aria-label={st.list.isArchived}>
        <span className="warn-text b">{st.list.isArchived}</span>
        <button type="button" className="btn sm soft" disabled={restore.isPending} onClick={() => restore.mutate({ id, restore: true })}>
          {st.list.restore}
        </button>
      </div>
      {restore.isError && <Problem error={restore.error} head={st.list.notRestored} />}
    </>
  );
}
