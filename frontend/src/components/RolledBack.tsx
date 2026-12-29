// In the desktop app, on every page above the status bar: that the data are those of a version gone back to, until there
// is a new one, with the way to the version left; and, where the data in use do not read or a file of theirs is damaged,
// the way to a version kept.
import { useAppBackend } from "../api/app";
import type { DataStatus, JobInfo, RolledBackFrom } from "../api/types.gen";
import { outdated, useKeptVersions, useVersionChange } from "../api/versionRoles";
import { href } from "../router";
import { Problem } from "./Problem";
import { backText, CHANGED, damagedText, heldBy, nameOf } from "./versionWords";

export function RolledBack({ status, from, jobs }: { status: DataStatus; from: RolledBackFrom; jobs: JobInfo[] }) {
  const change = useVersionChange();
  const held = heldBy(jobs);
  const { title, text } = backText(status, from);
  return (
    <section className="old-version" aria-label="正在使用退回后的数据">
      <strong>{title}</strong>
      <span className="small sub">{text}</span>
      {from.readable && (
        <>
          <button
            type="button"
            className="btn push"
            disabled={change.isPending || held !== null}
            onClick={() => change.mutate({ action: "use", version: from.id, state: from.state, dry_run: false })}
          >
            回到 {nameOf(from)}
          </button>
          {held && <span className="small sub">{held.text}</span>}
        </>
      )}
      {outdated(change.error) ? (
        <span role="alert" className="small warn-text">
          {CHANGED}
        </span>
      ) : (
        change.isError && <Problem error={change.error} />
      )}
    </section>
  );
}

/** That a file of the version in use is damaged. The data status reads all the same, unless it needs that file, and most
 * pages do not either: without this the user would find out on some page, some day. Not said of a version that the data
 * status has left already, while the list is still on its way. */
export function Damaged({ status }: { status: DataStatus }) {
  const kept = useKeptVersions(useAppBackend() === true).data;
  const used = kept?.versions.find((v) => v.roles.includes("current"));
  if (!kept || !used || used.readable || used.id !== status.data_version) return null;
  const { title, text } = damagedText(used, kept);
  return (
    <section className="old-version" aria-label="正在使用的数据有问题">
      <strong>{title}</strong>
      <span className="small sub">{text}</span>
      <OtherVersions />
    </section>
  );
}

/** Beside why the data in use do not read. */
export function OtherVersions() {
  const kept = useKeptVersions(useAppBackend() === true);
  if (kept.isError || !kept.data?.versions.some((v) => v.readable && !v.roles.includes("current"))) return null;
  return (
    <a className="link small" href={href.dataVersions()}>
      退回到留着的一版 ›
    </a>
  );
}
