// The problems the backend found in the code, errors and then warnings, each with its line and column, the backend's
// Chinese words, the place inside a formula when it is in one, and how to fix it. A click selects the place in the
// text. A fix the backend spells out as a replacement (a field's right name, the code fence to take off) is offered
// as one click; nothing else is changed for the user.
import type { CodePlace, Level } from "./CodeBox";

export interface CodeIssue {
  level: Level;
  code: string;
  text: string;
  /** Where it is in the code; null: about the whole strategy (shown, not selectable). */
  at: CodePlace | null;
  /** The place in the formula's own text (its line and column), when the problem is inside a formula. */
  inner?: { line: number; col: number } | null;
  /** How to fix it, in words. */
  fix?: string | null;
  /** The backend's replacement for the text at `at` (already written as JSON); null: no one-click fix. */
  replacement?: string | null;
  /** The text at `at`, as the backend quoted it. */
  token?: string | null;
}

interface Props {
  issues: CodeIssue[];
  onPick: (i: CodeIssue) => void;
  onReplace: (i: CodeIssue) => void;
  /** The list is of an older text: its places may have moved. */
  stale?: boolean;
}

export function IssueList({ issues, onPick, onReplace, stale }: Props) {
  const errors = issues.filter((i) => i.level === "error");
  const warnings = issues.filter((i) => i.level === "warning");
  if (!issues.length) return null;
  return (
    <section className={`code-issues ${stale ? "pending" : ""}`} aria-label="问题列表">
      {errors.length > 0 && <Group title={`错误 ${errors.length}`} level="error" items={errors} onPick={onPick} onReplace={onReplace} />}
      {warnings.length > 0 && <Group title={`提醒 ${warnings.length}`} level="warning" items={warnings} onPick={onPick} onReplace={onReplace} />}
    </section>
  );
}

function Group({ title, level, items, onPick, onReplace }: { title: string; level: Level; items: CodeIssue[] } & Pick<Props, "onPick" | "onReplace">) {
  return (
    <div className="col tight">
      <h3 className={`small b ${level === "error" ? "err-text" : "warn-text"}`}>{title}</h3>
      <ul className="code-issue-list" aria-label={level === "error" ? "错误" : "提醒"}>
        {items.map((i, n) => (
          <li key={`${i.at?.line ?? 0}:${i.at?.col ?? 0}:${i.code}:${n}`} className={`code-issue ${level}`}>
            <button type="button" className="code-issue-go" disabled={!i.at} onClick={() => onPick(i)}>
              <span className="code-issue-at mono">{i.at ? `第 ${i.at.line} 行第 ${i.at.col} 列` : "整份策略"}</span>
              <span className="code-issue-text">
                {i.text}
                {i.inner && (
                  <span className="muted">
                    （公式第 {i.inner.line} 行第 {i.inner.col} 列）
                  </span>
                )}
              </span>
            </button>
            {/* With a replacement the backend's fix words are the button; without one they are a hint. */}
            {i.replacement != null && i.at ? (
              <span className="code-issue-fix">
                <button type="button" className="btn sm soft" onClick={() => onReplace(i)}>
                  {i.fix || replaceLabel(i.replacement, i.token)}
                </button>
              </span>
            ) : (
              i.fix && (
                <span className="code-issue-fix">
                  <span className="small">{i.fix}</span>
                </span>
              )
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The one-click fix's button: what goes in, or what goes out when nothing does. */
function replaceLabel(to: string, from?: string | null): string {
  const short = (t: string) => (t.length > 24 ? `${t.slice(0, 24)}…` : t);
  if (to === "") return from ? `删掉 ${short(from.trim())}` : "删掉";
  return `改成 ${short(to)}`;
}
