import { useEffect, useState } from "react";
import { tx } from "../../text";

const ta = tx.about;
/** Shipped beside index.html (public/), made by tools/desktop/licenses.py. */
const LICENSES = "./THIRD-PARTY-LICENSES.md";
const LICENSES_HEAD = "# WeQuant: third-party licenses";

/** 关于: the app's version and license, and the third-party license file the build ships. It needs no backend. */
export function AboutPage() {
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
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
    <main className="page">
      <section className="card" aria-labelledby="about-title">
        <div className="card-head">
          <h2 id="about-title">{ta.title}</h2>
        </div>
        <dl className="about-facts">
          <dt>{ta.version}</dt>
          <dd className="num">{__APP_VERSION__}</dd>
          <dt>{ta.license}</dt>
          <dd>{ta.mit}</dd>
        </dl>
        <p className="note">{ta.intro}</p>
      </section>
      <section className="card" aria-labelledby="about-licenses">
        <div className="card-head">
          <h2 id="about-licenses">{ta.thirdParty}</h2>
          <a className="btn sm push" href={LICENSES} target="_blank" rel="noreferrer" download="THIRD-PARTY-LICENSES.md">
            {ta.save}
          </a>
        </div>
        <p className="note">{ta.thirdPartyNote}</p>
        {text === null ? (
          <p className="note">{failed ? ta.missing : tx.app.loading}</p>
        ) : (
          <pre className="code-pre licenses" tabIndex={0} aria-label={ta.thirdParty}>
            {text}
          </pre>
        )}
      </section>
    </main>
  );
}
