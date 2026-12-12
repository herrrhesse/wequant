// The code window's help: every field the code can have (the backend's Chinese explanations: type, default, range,
// choices with their labels and values, a small example), searchable; the whole example strategies, each put in
// place of the code after a confirmation; and the formula functions and fields (the formula editor's list).
import { useMemo, useState } from "react";
import { HelpList, useVocabItems } from "../../components/formula/HelpList";
import { Problem } from "../../components/Problem";
import { useCodeReference, type CodeExample, type CodeField } from "../../strategy/code";
import { st } from "./text";

type Tab = "fields" | "examples" | "formula";

export function CodeHelp({ text, onUse, onInsert }: { text: string; onUse: (x: CodeExample) => void; onInsert: (piece: string) => void }) {
  const [tab, setTab] = useState<Tab>("fields");
  const ref = useCodeReference();
  return (
    <section className="card col code-help" aria-label={st.code.help}>
      <div className="seg sm" role="group" aria-label="帮助内容">
        {(
          [
            ["fields", st.code.helpFields],
            ["examples", st.code.helpExamples],
            ["formula", st.code.helpFormula],
          ] as [Tab, string][]
        ).map(([k, name]) => (
          <button key={k} type="button" aria-pressed={tab === k} onClick={() => setTab(k)}>
            {name}
          </button>
        ))}
      </div>
      {ref.isError && tab !== "formula" && <Problem error={ref.error} />}
      {tab === "fields" && ref.data && <Fields fields={ref.data.fields} expressions={ref.data.expressions} />}
      {tab === "examples" && ref.data && <Examples examples={ref.data.examples} text={text} onUse={onUse} />}
      {tab === "formula" && <Formula onInsert={onInsert} />}
      {ref.isPending && tab !== "formula" && <span className="note">正在读取说明…</span>}
    </section>
  );
}

const TYPES: Record<string, string> = {
  integer: "整数",
  number: "数",
  boolean: "true / false",
  string: "文字",
  date: '日期（"2024-01-31"）',
  object: "对象 { }",
  list: "列表 [ ]",
  expression: "表达式",
  formula: "公式",
};

const show = (v: unknown) => (typeof v === "string" ? JSON.stringify(v) : JSON.stringify(v ?? null));

function Fields({ fields, expressions }: { fields: CodeField[]; expressions: string }) {
  const [q, setQ] = useState("");
  const shown = useMemo(() => {
    const k = q.trim().toLowerCase();
    if (!k) return fields;
    return fields.filter((f) => [f.path, f.label, f.text, ...(f.choices ?? []).map((c) => `${c.label} ${String(c.value)}`)].some((s) => s.toLowerCase().includes(k)));
  }, [fields, q]);
  return (
    <div className="col code-help-body">
      <input className="input" type="search" aria-label="搜索字段" placeholder="搜索：字段名或中文，例如 止损、top_n" value={q} onChange={(e) => setQ(e.target.value)} />
      <div className="fx-help-list">
        {!q && <p className="small sub code-help-intro">{expressions}</p>}
        {shown.map((f) => (
          <article key={f.path} className="fx-help-item code-field" aria-label={f.path}>
            <div className="row nowrap">
              <code className="mono b">{f.path}</code>
              <span className="small b">{f.label}</span>
              <span className="tiny muted push">
                {TYPES[f.type] ?? f.type}
                {f.required ? " · 必填" : ""}
                {f.nullable ? " · 可写 null" : ""}
              </span>
            </div>
            <span className="small">{f.text}</span>
            <span className="tiny sub">
              {!f.required && (
                <>
                  默认 <code className="mono">{show(f.default)}</code>
                </>
              )}
              {f.range && <> · 范围：{f.range}</>}
            </span>
            {f.choices && f.choices.length > 0 && (
              <span className="code-choices">
                {f.choices.map((c) => (
                  <span key={String(c.value)} className="tag">
                    {c.label} <code className="mono">{show(c.value)}</code>
                  </span>
                ))}
              </span>
            )}
            {f.example && <pre className="fx-example">{f.example}</pre>}
            {f.see === "formula_vocab" && <span className="tiny muted">公式里能用的函数和字段见“公式函数”。</span>}
          </article>
        ))}
        {shown.length === 0 && <span className="note">没有找到“{q.trim()}”。</span>}
      </div>
    </div>
  );
}

const blank = (t: string) => t.replace(/\s/g, "") === "{}" || !t.trim();

function Examples({ examples, text, onUse }: { examples: CodeExample[]; text: string; onUse: (x: CodeExample) => void }) {
  const [asking, setAsking] = useState<string | null>(null);
  return (
    <div className="fx-help-list code-help-body">
      {examples.map((x) => (
        <article key={x.id} className="fx-help-item" aria-label={`示例：${x.title}`}>
          <div className="row nowrap">
            <span className="b small">{x.title}</span>
            {asking !== x.id && (
              <button type="button" className="btn sm soft push" onClick={() => (blank(text) ? onUse(x) : setAsking(x.id))}>
                用这份示例
              </button>
            )}
          </div>
          <span className="small sub">{x.text}</span>
          {asking === x.id && (
            <div className="code-confirm" role="alertdialog" aria-label="替换全部代码">
              <span className="small b">会把编辑框里的全部代码换成这份示例。换了以后可以按 Ctrl+Z 撤回。</span>
              <span className="row">
                <button
                  type="button"
                  className="btn sm"
                  onClick={() => {
                    setAsking(null);
                    onUse(x);
                  }}
                >
                  替换
                </button>
                <button type="button" className="btn sm soft" onClick={() => setAsking(null)}>
                  取消
                </button>
              </span>
            </div>
          )}
          <pre className="fx-example">{x.code}</pre>
        </article>
      ))}
    </div>
  );
}

function Formula({ onInsert }: { onInsert: (piece: string) => void }) {
  const { vocab, items } = useVocabItems();
  if (vocab.isError) return <Problem error={vocab.error} />;
  return (
    <div className="col code-help-body">
      <span className="tiny muted">公式写在 {'{"text": "…"}'} 的 text 里；点“插入”会放在光标处。</span>
      <HelpList items={items} onInsert={onInsert} />
    </div>
  );
}
