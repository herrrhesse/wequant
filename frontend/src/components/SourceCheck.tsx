// 检查连接: asks BaoStock only when it is pressed, and says beside the button what each step came to and what to do
// (source/check.ts). While a job of WeQuant's downloads, nothing is asked and the job is shown instead.
import { useState } from "react";
import { useCallMutation } from "../api/client";
import type { SourceCheck as Checked } from "../api/types.gen";
import { CARRIES_ON } from "../api/jobstate";
import { useLabels } from "../labels";
import { checkLines, checkSays } from "../source/check";
import { Problem } from "./Problem";
import { ClosedDoor, useWaiting, Waits, WayOut } from "./SourceTrouble";

const MARK = { ok: "✓", failed: "✗", skipped: "–" };

/** The jobs that use BaoStock. */
const DOWNLOADS: string[] = ["data_update", "data_refetch", ...CARRIES_ON];

/** The button, and what came of it on a line of its own below: for a .row. The automatic update rests until a check gets
 * through, so the data status is read again. onDone: there is something to show. */
export function SourceCheck({ onDone }: { onDone?: () => void }) {
  const check = useCallMutation("source_check", ["data_status"]);
  return (
    <>
      <button type="button" className="btn sm soft" disabled={check.isPending} onClick={() => check.mutate({}, { onSuccess: onDone })}>
        {check.isPending ? "正在检查…" : "检查连接"}
      </button>
      {check.isError && <Problem error={check.error} />}
      {check.data && !check.isPending && <Result of={check.data} />}
    </>
  );
}

function Result({ of }: { of: Checked }) {
  const L = useLabels();
  const [closedDoor, setClosedDoor] = useState(false);
  const waiting = useWaiting(of.busy);
  if (of.busy) {
    const name = L.name("job_kinds", of.busy.kind);
    return (
      <div className="source-check inner" role="status" aria-label="检查连接的结果">
        <span className="small">
          {!DOWNLOADS.includes(of.busy.kind) ? (
            `后台正在做“${name}”，做完以后再检查。`
          ) : (
            <>
              WeQuant 自己正在用 BaoStock（{name}），它一次只让一个程序连，所以没有另外去查。{waiting ? <Waits job={of.busy} /> : `${L.stage(of.busy.stage, of.busy.params) || of.busy.text}。`}
            </>
          )}
        </span>
      </div>
    );
  }
  const { ok, happened, todo, kind } = checkSays(of, new Date());
  return (
    <div className="source-check inner" role="status" aria-label="检查连接的结果">
      <ul className="small">
        {checkLines(of).map((line) => (
          <li key={line.name} className={line.state}>
            <span aria-hidden="true">{MARK[line.state]}</span> {line.name}：{line.said}
          </li>
        ))}
      </ul>
      <span className={ok ? "small ok b" : "small b"}>{happened}</span>
      {todo && <span className="small">{todo}</span>}
      {kind && <WayOut kind={kind} onClosedDoor={setClosedDoor} />}
      {closedDoor && <ClosedDoor />}
    </div>
  );
}
