// A data folder's files that do not read while the data itself opens (folder_check's unreadable, the desktop app's
// only): what each stops and what to do, in the backend's words. A notice, no error: the folder is used as it is.
// Nothing without any.
import type { FolderCheck } from "../api/folderCheck";

export function UnreadableFiles({ check, className }: { check: FolderCheck | null; className: string }) {
  const files = check?.unreadable ?? [];
  if (files.length === 0) return null;
  return (
    <div className={className} role="note" aria-label="读不出来的文件">
      {files.map((f) => (
        <span key={f.file} className="small warn-text">
          {f.hint}
        </span>
      ))}
    </div>
  );
}
