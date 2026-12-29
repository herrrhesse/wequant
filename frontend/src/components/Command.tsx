import { useState } from "react";

/** The equivalent request as a command (developer mode); click to copy. Nothing where there is none ("": commandOf). */
export function Command({ command, label = "复制命令" }: { command: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // clipboard unavailable: the command stays visible to copy by hand
    }
  };
  if (!command) return null;
  return (
    <button type="button" className="dev-btn" onClick={copy} title={command}>
      {copied ? "已复制 ✓" : label}
    </button>
  );
}
