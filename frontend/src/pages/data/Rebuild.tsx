// 重建 manifest.json in the desktop app, where only that file is gone or damaged: which version would be in use, what the
// others are kept for and what would be lost, all as the backend finds it; made only once the user agrees, and after the
// backend looked at the files again. Right under the status bar, which says that the data do not open.
import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { askAgain } from "../../api/again";
import { useCallMutation } from "../../api/client";
import type { FoundVersion, Rebuild as Found } from "../../api/types.gen";
import { Problem } from "../../components/Problem";
import { nameOf } from "../../components/versionWords";
import { show } from "../../format";

const ROLES: Record<FoundVersion["roles"][number], string> = { current: "正在使用", previous: "上一版", candidate: "观察中", reliable: "可靠版" };

/** possible: whether the folder is one where it helps. What was made is still said after that. */
export function Rebuild({ possible, busy }: { possible: boolean; busy: boolean }) {
  const client = useQueryClient();
  const rebuild = useCallMutation("data_rebuild_manifest");
  const [found, setFound] = useState<Found | null>(null);
  const [done, setDone] = useState("");
  const button = useRef<HTMLButtonElement>(null);
  const waits = busy || rebuild.isPending;
  const stay = () => {
    setFound(null);
    button.current?.focus();
  };
  const make = (of: Found) =>
    rebuild.mutate(
      { version: of.version },
      {
        onSuccess: (made) => {
          setDone(`manifest.json 重建好了，正在使用${named(made)}。`);
          void askAgain(client);
        },
        onSettled: () => setFound(null),
      },
    );
  if (!possible && !done) return null;
  if (!possible)
    return (
      <section className="card" aria-label="重建 manifest.json">
        <span role="status" className="small ok b">
          {done}
        </span>
      </section>
    );
  return (
    <section className="card" aria-label="重建 manifest.json">
      <div className="row">
        <button ref={button} type="button" className="btn acc" disabled={waits} onClick={() => rebuild.mutate({}, { onSuccess: setFound })}>
          重建 manifest.json…
        </button>
        <span className="small muted">有备份的话，恢复备份更好：重建找不回你标过的「可靠版」和「有问题」。</span>
      </div>
      {rebuild.isPending && (
        <span role="status" className="small muted">
          正在逐个核对数据文件，数据多的时候要等一会儿…
        </span>
      )}
      {found && <Ask found={found} busy={waits} onGo={() => make(found)} onStay={stay} />}
      {rebuild.isError && <Problem error={rebuild.error} />}
    </section>
  );
}

/** 版本 20261211.1 */
const named = (found: Found) => `版本 ${nameOf(found.versions.find((v) => v.id === found.version)!)}`;

function Ask({ found, busy, onGo, onStay }: { found: Found; busy: boolean; onGo: () => void; onStay: () => void }) {
  const title = `重建 manifest.json，使用${named(found)}？`;
  return (
    <div className="version-ask" role="alertdialog" aria-label={title} onKeyDown={(e) => e.key === "Escape" && onStay()}>
      <strong>{title}</strong>
      {found.passed_over && <span className="warn-text">{found.passed_over.hint}。</span>}
      <ul>
        {found.versions.map((v) => (
          <li key={v.id}>
            <Version v={v} told={v.id === found.passed_over?.id} />
          </li>
        ))}
        <li>你标过的「可靠版」和「有问题」找不回来，重建以后可以再标。如果你之前退回过旧的一版，现在会回到最新的完整版本。</li>
        {found.copy && <li>坏掉的 manifest.json 会留着，改名为 {found.copy}。</li>}
      </ul>
      <div className="row">
        <button type="button" className="btn sm ghost" autoFocus onClick={onStay}>
          先不重建
        </button>
        <button type="button" className="btn sm" disabled={busy} onClick={onGo}>
          重建
        </button>
      </div>
    </div>
  );
}

/** What a version holds and what becomes of it; told: what is wrong with it is said above. */
function Version({ v, told }: { v: FoundVersion; told: boolean }) {
  const facts = [v.first_date && `${v.first_date} 至 ${show(v.last_trade_date)}`, v.scope_label, v.stock_count !== null && !v.scope_label?.endsWith(` ${v.stock_count} 只`) && `${show(v.stock_count)} 只`];
  return (
    <>
      <span className="b">{nameOf(v)}</span>{" "}
      {v.roles.map((role) => (
        <span key={role} className={`tag ${role === "current" ? "acc" : ""}`}>
          {ROLES[role]}
        </span>
      ))}
      {v.problem && <span className="tag warn">不完整</span>} {facts.filter(Boolean).join(" · ") || "不知道有哪些日子和股票"}。
      {v.problem && !told && `${v.problem}。`}
      {v.roles.length === 0 && (v.problem ? "下次更新会删掉它。" : "下次更新会删掉它，想留就在重建以后标为可靠。")}
    </>
  );
}
