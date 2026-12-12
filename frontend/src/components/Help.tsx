// A "?" beside a heading (or a small text button, e.g. 查看原因): its explanation in a small popover, closed by clicking
// anywhere else or Escape.
import { useEffect, useRef, useState, type ReactNode } from "react";

export function Help({ text, label = "这是什么", trigger }: { text: ReactNode; label?: string; trigger?: string }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  return (
    <span className="help" ref={box}>
      {trigger ? (
        <button type="button" className="btn sm ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          {trigger}
        </button>
      ) : (
        <button type="button" className="help-btn" aria-label={label} aria-expanded={open} onClick={() => setOpen(!open)}>
          ?
        </button>
      )}
      {open && (
        <span className={trigger ? "help-pop right" : "help-pop"} role="tooltip" aria-label={trigger ? label : undefined}>
          {text}
        </span>
      )}
    </span>
  );
}
