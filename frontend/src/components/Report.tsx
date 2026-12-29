// 遇到问题, in 关于: where faults are reported and, in the desktop app, where its log is. The app opens both in the
// system's own programs (src-tauri/src/log.rs); the address and the path are shown as well, to copy where it cannot.
// Nothing is ever sent from here.
import { useEffect, useState } from "react";
import { shell } from "../shell";
import { tx } from "../text";
import { Command } from "./Command";

const tr = tx.report;

export function Report() {
  const [log, setLog] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let gone = false;
    void shell?.logPath().then(
      (path) => !gone && setLog(path),
      () => undefined,
    );
    return () => {
      gone = true;
    };
  }, []);
  const show = (what: "log" | "issues") => {
    setFailed(false);
    shell!.show(what).catch(() => setFailed(true));
  };
  return (
    <>
      <h3>{tr.title}</h3>
      <div className="row">
        <span>{tr.issues}</span>
        <span className="path small">{tr.address}</span>
        {shell ? (
          <button type="button" className="btn sm soft" onClick={() => show("issues")}>
            {tr.openIssues}
          </button>
        ) : (
          <a className="btn sm soft" href={tr.address} target="_blank" rel="noreferrer">
            {tr.openIssues}
          </a>
        )}
        <Command command={tr.address} label={tr.copyAddress} />
      </div>
      {log && (
        <>
          <div className="row">
            <span>{tr.log}</span>
            <span className="path small" translate="no">
              {log}
            </span>
            <button type="button" className="btn sm soft" onClick={() => show("log")}>
              {tr.openLog}
            </button>
            <Command command={log} label={tr.copyPath} />
          </div>
          <p className="note">{tr.logNote}</p>
        </>
      )}
      {failed && (
        <p className="note warn-text" role="alert">
          {tr.failed}
        </p>
      )}
    </>
  );
}
