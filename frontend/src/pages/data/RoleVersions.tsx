// 版本历史 in the desktop app: the versions kept, four at most, each with what it is for in plain words, and what the
// user can do: go back to one, mark one reliable (it then stays) or undo that, and say that one is wrong. What cannot be
// taken back is asked first, under the version, with what the backend says it would do.
import { useEffect, useRef, useState } from "react";
import { useJobs } from "../../api/jobs";
import type { KeptVersion, KeptVersions, VersionChanged } from "../../api/types.gen";
import { type Action, outdated, useKeptVersions, useVersionChange } from "../../api/versionRoles";
import { Problem, ReadFailed } from "../../components/Problem";
import { actionsOf, aloneText, CHANGED, doneText, errorsSeen, forErrors, heldBy, inOrder, nameOf, newer, noReliable, question, sentencesOf, tagsOf } from "../../components/versionWords";
import { localTime, show } from "../../format";
import { useLabels } from "../../labels";
import { href } from "../../router";

/** What is asked of a version: on the list the user saw, with what the backend says would come of it. */
interface Asked {
  action: Action;
  version: number;
  list: KeptVersions;
  would: VersionChanged;
}

export function RoleVersions({ show: shown }: { show: boolean }) {
  const kept = useKeptVersions();
  const { mine } = useJobs();
  const change = useVersionChange();
  const [asked, setAsked] = useState<Asked | null>(null);
  const [done, setDone] = useState("");
  const [failed, setFailed] = useState<{ version: number; error: unknown } | null>(null);
  const from = useRef<HTMLElement | null>(null);
  const ref = useRef<HTMLElement>(null);
  const list = kept.data;
  useEffect(() => {
    if (shown) ref.current?.scrollIntoView({ block: "start" });
  }, [shown, !list]); // once more when the versions are there
  const held = heldBy(mine);
  const ask = async (action: Action, v: KeptVersion, list: KeptVersions) => {
    setDone("");
    setFailed(null);
    setAsked(null);
    try {
      const request = { action, version: v.id, state: list.state };
      if (action === "use" && newer(v, list)) setDone(doneText(action, v, list, await change.mutateAsync({ ...request, dry_run: false })));
      else setAsked({ action, version: v.id, list, would: await change.mutateAsync({ ...request, dry_run: true }) });
    } catch (error) {
      setFailed({ version: v.id, error });
    }
  };
  const go = async (a: Asked, v: KeptVersion) => {
    try {
      const did = await change.mutateAsync({ action: a.action, version: a.version, state: a.list.state, dry_run: false });
      setDone(doneText(a.action, v, a.list, did));
    } catch (error) {
      setFailed({ version: a.version, error });
    }
    setAsked(null);
  };
  // Asked on a list that is another one by now: what was said would come of it may not be so any more.
  const stale = !!asked && !!list && asked.list.state !== list.state;
  const problem = (version: number) =>
    (stale && asked.version === version) || (failed?.version === version && outdated(failed.error)) ? (
      <span role="alert" className="small warn-text">
        {CHANGED}
      </span>
    ) : failed?.version === version ? (
      <Problem error={failed.error} />
    ) : null;
  const gone = [asked?.version, failed?.version].find((id) => id !== undefined && list && !list.versions.some((v) => v.id === id));
  const none = list ? noReliable(list) : "";
  const alone = list ? aloneText(list) : "";
  return (
    <section ref={ref} className="card versions" aria-label="版本历史">
      <div className="card-head">
        <h2>版本历史</h2>
      </div>
      <span className="small muted">
        每次更新、补历史或扩大范围，都会存成新的一版。WeQuant 最多留 4 版，别的自动删掉；数据出了问题，可以退回到留着的一版。版本号是数据的最后一个交易日，加上是那天的第几版。
      </span>
      {held && list && (
        <span role="status" aria-label="现在不能换版本" className="small warn-text">
          {held.text}
          {held.pause && (
            <a className="link" href={href.dataScope()}>
              去暂停 ›
            </a>
          )}
        </span>
      )}
      {list &&
        inOrder(list.versions).map((v) => (
          <Row
            key={v.id}
            v={v}
            list={list}
            busy={change.isPending || held !== null}
            onAsk={(action, button) => {
              from.current = button;
              void ask(action, v, list);
            }}
          >
            {asked?.version === v.id && !stale && (
              <Ask
                asked={asked}
                v={v}
                busy={change.isPending || held !== null}
                onGo={() => void go(asked, v)}
                onStay={() => {
                  setAsked(null);
                  from.current?.focus();
                }}
              />
            )}
            {problem(v.id)}
          </Row>
        ))}
      {/* The version it was about is not kept any more. */}
      {gone !== undefined && problem(gone)}
      {alone && <span className="note">{alone}</span>}
      {none && (
        <span role="note" aria-label="可靠版" className="note">
          {none}
          {forErrors(list!) && <SeeErrors />}
        </span>
      )}
      {done && (
        <span role="status" aria-label="已经换好" className="small ok b">
          {done}
        </span>
      )}
      <ReadFailed of={[kept]} />
    </section>
  );
}

/** To the errors, which another card of this page lists. Followed again, the address is that already: no browser tells
 * of it, and the card may be folded or out of sight by then. */
function SeeErrors() {
  const to = href.dataChanges();
  return (
    <a className="link" href={to} onClick={() => location.hash === to && window.dispatchEvent(new Event("hashchange"))}>
      看数据问题 ›
    </a>
  );
}

function Row(props: { v: KeptVersion; list: KeptVersions; busy: boolean; onAsk: (action: Action, button: HTMLElement) => void; children: React.ReactNode }) {
  const L = useLabels();
  const { v, list } = props;
  const reason = (v.reason_code && L.reason(v.reason_code, v.reason_params ?? {})) || v.reason;
  return (
    <section className="inner version-row" aria-label={nameOf(v)}>
      <div className="row">
        <span className="num b big">{nameOf(v)}</span>
        {tagsOf(v, list).map((t) => (
          <span key={t.text} className={`tag ${t.kind}`}>
            {t.text}
          </span>
        ))}
      </div>
      {/* Of one that does not read: what its record still says. */}
      {[
        [v.first_date && `${v.first_date} 至 ${show(v.last_trade_date)}`, v.scope_label, v.stock_count !== null && !v.scope_label?.endsWith(` ${v.stock_count} 只`) && `${show(v.stock_count)} 只`],
        [reason, v.created_at && `存于 ${localTime(v.created_at)}`],
      ].map((facts, i) => {
        const known = facts.filter(Boolean).join(" · ");
        return (
          known && (
            <span key={i} className="small sub">
              {known}
            </span>
          )
        );
      })}
      {sentencesOf(v, list).map((s) => (
        <span key={s} className="small">
          {s}
        </span>
      ))}
      {errorsSeen(v, list) && (
        <span className="small">
          <SeeErrors />
        </span>
      )}
      <div className="row">
        {actionsOf(v, list).map(({ action, label }) => (
          <button key={action} type="button" className="btn sm soft" disabled={props.busy} onClick={(e) => props.onAsk(action, e.currentTarget)}>
            {label}
          </button>
        ))}
      </div>
      {props.children}
    </section>
  );
}

function Ask({ asked, v, busy, onGo, onStay }: { asked: Asked; v: KeptVersion; busy: boolean; onGo: () => void; onStay: () => void }) {
  const q = question(asked.action, v, asked.list, asked.would);
  return (
    <div className="version-ask" role="alertdialog" aria-label={q.title} onKeyDown={(e) => e.key === "Escape" && onStay()}>
      <strong>{q.title}</strong>
      <ul>
        {q.lines.map((l) => (
          <li key={l}>{l}</li>
        ))}
      </ul>
      <div className="row">
        <button type="button" className="btn sm ghost" autoFocus onClick={onStay}>
          {q.stay}
        </button>
        <button type="button" className="btn sm" disabled={busy} onClick={onGo}>
          {q.go}
        </button>
      </div>
    </div>
  );
}
