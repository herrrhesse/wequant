// The problems the backend found in the code, errors and then warnings, each with its line and column, the backend's
// Chinese words, the place inside a formula when it is in one, and how to fix it. A click selects the place in the
// text. A fix the backend spells out as a replacement (a field's right name, the code fence to take off) is offered
// as one click; nothing else is changed for the user.
import type { CodePlace, Level } from "./CodeBox";

export interface CodeIssue extends CodePlace {
  level: Level;
  code: string;
  text: string;
  /** The place in the formula's own text (its line and column), when the problem is inside a formula. */
  inner?: { line: number; col: number } | null;
  /** How to fix it, in words. */
  fix?: string | null;
  /** The backend's replacement: this text in place of the range. */
  replace?: (CodePlace & { text: string; label?: string | null }) | null;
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
          <li key={`${i.line}:${i.col}:${i.code}:${n}`} className={`code-issue ${level}`}>
            <button type="button" className="code-issue-go" onClick={() => onPick(i)}>
              <span className="code-issue-at mono">
                第 {i.line} 行第 {i.col} 列
              </span>
              <span className="code-issue-text">
                {i.text}
                {i.inner && <span className="muted">（公式第 {i.inner.line} 行第 {i.inner.col} 列）</span>}
              </span>
            </button>
            {(i.fix || i.replace) && (
              <span className="code-issue-fix">
                {i.fix && <span className="small">{i.fix}</span>}
                {i.replace && (
                  <button type="button" className="btn sm soft" onClick={() => onReplace(i)}>
                    {i.replace.label || (i.replace.text ? `改成 ${i.replace.text}` : "删掉")}
                  </button>
                )}
              </span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
