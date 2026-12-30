// Naming a run (the desktop app only): in place of its name, in the result and in the list. Left empty, the run has none
// of its own and shows its strategy's.
import { useState } from "react";
import { useCallMutation } from "../../api/client";
import type { RunRow } from "../../api/types.gen";
import { Problem } from "../../components/Problem";
import { NAME_MOST } from "../../runs/names";

/** without: what the run is called with no name of its own. */
export function RunNameForm({ run, without, onDone }: { run: Pick<RunRow, "id" | "name">; without: string; onDone: () => void }) {
  const [text, setText] = useState(run.name ?? "");
  const rename = useCallMutation("runs_rename", ["runs_list", "runs_show"]);
  const save = () => {
    const name = text.trim() || null;
    if (name === (run.name ?? null)) return onDone();
    void rename.mutateAsync({ id: run.id, name }).then(onDone, () => undefined);
  };
  return (
    <form
      className="col tight run-name"
      onSubmit={(e) => {
        e.preventDefault();
        if (!rename.isPending) save();
      }}
    >
      <div className="row tight">
        <input
          className="input"
          aria-label="回测的名字"
          autoFocus
          maxLength={NAME_MOST}
          placeholder={without}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && !rename.isPending && onDone()}
        />
        <button type="submit" className="btn sm" disabled={rename.isPending}>
          {rename.isPending ? "正在改…" : "改好"}
        </button>
        <button type="button" className="btn sm ghost" disabled={rename.isPending} onClick={onDone}>
          不改
        </button>
      </div>
      <span className="tiny muted">留空就显示策略的名字</span>
      {rename.isError && <Problem error={rename.error} />}
    </form>
  );
}
