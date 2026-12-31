// 打开时自动更新 in the desktop app, at the top of the data page: the switch, what it does, and why it does not start while it
// is on (source/auto.ts). What it starts is shown in the status bar like any update.
import { useState } from "react";
import { useAutoSwitch } from "../../api/autoUpdate";
import { useCall } from "../../api/client";
import { Problem } from "../../components/Problem";
import { SourceCheck } from "../../components/SourceCheck";
import { restsText } from "../../source/auto";

export function AutoUpdate() {
  const auto = useCall("data_status", {}).data?.auto_update;
  const turn = useAutoSwitch();
  // What a check came to stays, though nothing rests any more after it.
  const [checked, setChecked] = useState(false);
  if (!auto) return null;
  const on = turn.isPending ? !!turn.variables.auto_update : auto.on;
  const rests = on ? auto.rests : null;
  return (
    <section className="card" aria-label="自动更新行情">
      <div className="card-head">
        <h2>自动更新行情</h2>
        <label className="switch push">
          <input type="checkbox" role="switch" checked={on} disabled={turn.isPending} onChange={() => turn.mutate({ auto_update: !on })} />
          <span className="knob" aria-hidden="true" />
          打开时自动更新
        </label>
      </div>
      <span className="small sub">
        打开 WeQuant 时，或者开着的时候，有新的交易日就自动更新行情；现在就有的话，马上开始。没有新的交易日，不会去连 BaoStock。更新的时候，别的程序不要用 BaoStock。
      </span>
      {rests && (
        <span className="small warn-text" role="status" aria-label="自动更新停着">
          {restsText(rests, new Date())}
        </span>
      )}
      {((rests?.why === "source" && !rests.next_at) || checked) && (
        <div className="row">
          <SourceCheck onDone={() => setChecked(true)} />
        </div>
      )}
      {turn.isError && <Problem error={turn.error} />}
    </section>
  );
}
