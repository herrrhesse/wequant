// The desktop app's word on updates (flow.ts). UpdateBar: at the foot of the page while a newer version is found, its
// number and notes with 安装 and 以后再说; while installing, where it is (downloading, waiting for the jobs,
// installing) or why it failed. UpdateCheck: 关于's 检查更新, which always ends in an answer: up to date, a newer version,
// or why the check failed.
import { useSyncExternalStore } from "react";
import { useLabels } from "../labels";
import { tx } from "../text";
import { type Failure, shown, type Updates } from "./flow";

const tu = tx.update;

/** A failure in the user's words. */
const why = (f: Failure) => tu.why[f.code] ?? tu.whyOther;

export function UpdateBar({ updates }: { updates: Updates }) {
  const s = useSyncExternalStore(updates.subscribe, updates.get);
  const L = useLabels();
  const release = shown(s);
  if (!release) return null;
  const i = s.install;
  const pct = i.kind === "downloading" && i.progress?.total ? Math.min(100, Math.round((i.progress.downloaded / i.progress.total) * 100)) : null;
  return (
    <section className="update-bar" aria-label={tu.region}>
      <div className="update-card">
        <div className="update-main">
          <div className="row">
            <span className="b">{tu.found(release.version)}</span>
            {s.current && <span className="small muted">{tu.current(s.current)}</span>}
          </div>
          {release.notes && (
            <>
              <span className="small muted" id="update-notes">
                {tu.notes}
              </span>
              <div className="update-notes" tabIndex={0} aria-labelledby="update-notes">
                {release.notes}
              </div>
            </>
          )}
        </div>
        <div className="update-side">
          {i.kind === "idle" && (
            <div className="row">
              <button type="button" className="btn soft sm" onClick={() => updates.putOff()}>
                {tu.later}
              </button>
              <button type="button" className="btn acc sm" onClick={() => void updates.install()}>
                {tu.install}
              </button>
            </div>
          )}
          {i.kind === "jobs" && <p className="small" role="status">{tu.jobs}</p>}
          {i.kind === "asking" && <p className="small" role="status">{tu.asking}</p>}
          {i.kind === "waiting" && (
            <>
              <p className="small" role="status">
                {tu.waiting(i.busy.count, i.busy.kinds.map((k) => L.of("job_kinds", k) || k).join("、"))}
              </p>
              <button type="button" className="btn soft sm" onClick={() => updates.stopWaiting()}>
                {tu.stopWaiting}
              </button>
            </>
          )}
          {i.kind === "downloading" && (
            <div className="update-progress" role="status">
              <span className="small">{tu.downloading(release.version, pct, i.progress?.again ?? false)}</span>
              <span className="bar" aria-hidden="true">
                <span style={{ width: `${pct ?? 0}%` }} />
              </span>
              <span className="small muted">{tu.asksLater}</span>
            </div>
          )}
          {i.kind === "installing" && <p className="small" role="status">{tu.installing(release.version)}</p>}
          {i.kind === "failed" && (
            <>
              <p className="small err-text" role="alert">
                {tu.failed(why(i.failure))}
                <span className="update-detail">{tu.detail(i.failure.message)}</span>
              </p>
              <div className="row">
                <button type="button" className="btn soft sm" onClick={() => updates.putOff()}>
                  {tu.later}
                </button>
                <button type="button" className="btn sm" onClick={() => void updates.install()}>
                  {tu.retry}
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </section>
  );
}

/** 检查更新 in 关于; onInstall closes the dialog, so that the bar below shows the install. */
export function UpdateCheck({ updates, onInstall }: { updates: Updates; onInstall: () => void }) {
  const s = useSyncExternalStore(updates.subscribe, updates.get);
  const m = s.manual;
  return (
    <div className="row update-check">
      <button type="button" className="btn soft sm" disabled={m.kind === "checking"} onClick={() => void updates.checkNow()}>
        {tu.check}
      </button>
      <span className="small" role="status">
        {m.kind === "checking" ? tu.checking : m.kind === "latest" ? tu.latest(m.current) : m.kind === "found" ? tu.available(m.release.version) : ""}
      </span>
      {m.kind === "found" && (
        <button
          type="button"
          className="btn acc sm"
          onClick={() => {
            onInstall();
            void updates.install();
          }}
        >
          {tu.installVersion(m.release.version)}
        </button>
      )}
      {m.kind === "failed" && (
        <span className="small err-text" role="alert">
          {tu.checkFailed(why(m.failure))}
          <span className="update-detail">{tu.detail(m.failure.message)}</span>
        </span>
      )}
    </div>
  );
}
