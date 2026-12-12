import { useRef, type ReactNode } from "react";
import { IPC } from "../api/transport";

/** A button that opens the file chooser for one file of the given kind. */
export function FileButton({
  accept,
  onFile,
  children,
  disabled,
  className = "btn soft",
  title,
}: {
  accept: string;
  onFile: (f: File) => void;
  children: ReactNode;
  disabled?: boolean;
  className?: string;
  title?: string;
}) {
  const ref = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" className={className} title={title} disabled={disabled} onClick={() => ref.current?.click()}>
        {children}
      </button>
      <input
        ref={ref}
        type="file"
        accept={accept}
        hidden
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) onFile(f);
        }}
      />
    </>
  );
}

/** The button of an import op (importFile): FileButton's file chooser, whose file is uploaded; in the desktop app
 * onFile() at once, with no file: importFile asks for it with the system's open dialog and the op reads its path. */
export function ImportButton(props: Omit<Parameters<typeof FileButton>[0], "onFile"> & { onFile: (f?: File) => void }) {
  if (!IPC) return <FileButton {...props} />;
  const { onFile, children, disabled, className = "btn soft", title } = props;
  return (
    <button type="button" className={className} title={title} disabled={disabled} onClick={() => onFile()}>
      {children}
    </button>
  );
}
