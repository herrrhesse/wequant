// 关于: the version, the project's license and the third-party licenses, in the same modal as the other dialogs; in the
// desktop app also 检查更新 (src/update/); where faults are reported (Report.tsx). Opened from the link at the foot of every page; it needs no backend. The third-party license file (made by
// tools/desktop/licenses.py, beside index.html and in the installed app's folder) is read only when the dialog opens,
// so the bundle does not carry it. Closed with ×, 关闭, Escape or a click outside.
import { useEffect, useState } from "react";
import { tx } from "../text";
import { updates } from "../update";
import { UpdateCheck } from "../update/UpdateBar";
import { Report } from "./Report";

const ta = tx.about;
const LICENSES = "./THIRD-PARTY-LICENSES.md";
/** The file's first line: anything else (the page's index.html, which a missing file gets) is no license file. */
const LICENSES_HEAD = "# WeQuant: third-party licenses";

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [onClose]);
  useEffect(() => {
    const stop = new AbortController();
    fetch(LICENSES, { signal: stop.signal })
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(`HTTP ${r.status}`))))
      .then((t) => (t.startsWith(LICENSES_HEAD) ? setText(t) : setFailed(true)))
      .catch(() => {
        if (!stop.signal.aborted) setFailed(true);
      });
    return () => stop.abort();
  }, []);
  return (
    <div className="modal-back" role="presentation" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <section className="modal about-dialog" role="dialog" aria-modal="true" aria-labelledby="about-title">
        <div className="card-head">
          <h2 id="about-title">{ta.title}</h2>
          <button type="button" className="icon-btn push" aria-label={tx.common.close} onClick={onClose}>
            ×
          </button>
        </div>
        <dl className="about-facts">
          <dt>{ta.version}</dt>
          <dd className="num">{__APP_VERSION__}</dd>
          <dt>{ta.license}</dt>
          <dd>{ta.mit}</dd>
        </dl>
        {updates && <UpdateCheck updates={updates} onInstall={onClose} />}
        <p className="note">
          {ta.intro}
          {tx.common.notAdvice}
        </p>
        <Report />
        <h3 id="about-licenses">{ta.thirdParty}</h3>
        <p className="note">{ta.thirdPartyNote}</p>
        {text === null ? (
          <p className="note">{failed ? ta.missing : tx.app.loading}</p>
        ) : (
          <pre className="code-pre about-licenses" tabIndex={0} aria-labelledby="about-licenses">
            {text}
          </pre>
        )}
        <div className="row">
          <button type="button" className="btn soft push" onClick={onClose} autoFocus>
            {tx.common.close}
          </button>
        </div>
      </section>
    </div>
  );
}
