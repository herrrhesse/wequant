// "新建": start from a blank strategy or from a template. A template opens as an unsaved draft in the editor, to be
// changed and then saved; nothing is saved by choosing it.
import { useState } from "react";
import { useCall } from "../../api/client";
import type { ImportPreview, StrategySpec } from "../../api/types.gen";
import { Problem } from "../../components/Problem";
import { StatusBar } from "../../components/StatusBar";
import { useCovers, useScopes } from "../../components/IndexSeg";
import { href } from "../../router";
import { boxes, scopeInstead } from "../../strategy/model";
import { st } from "./text";
import { PAGE_DRAFT as DRAFT } from "../../strategy/pageDraft";
import { useCodeReference } from "../../strategy/code";
import { setOpenedNote } from "../../strategy/fileDrop";
import { FileButton } from "../../components/FileButton";
import { CODE_FILES } from "./CodePage";
import { PickOne, readForCode } from "./StrategyFiles";
import type { ImportAsk } from "../../strategy/fileDrop";


/** An unsaved new strategy (not yet saved under any id) the page was left with, if one was begun. */
export function leftOver(): { spec: StrategySpec; name: string; code?: string } | null {
  try {
    const v = JSON.parse(localStorage.getItem(DRAFT) ?? "null") as { id: string | null; spec: StrategySpec; name: string; code?: string } | null;
    if (!v || v.id !== null) return null;
    // An untouched blank strategy (or empty code) is nothing to continue.
    if (typeof v.code === "string") return v.code.replace(/\s/g, "") !== "{}" && v.code.trim() ? { spec: v.spec ?? {}, name: v.name, code: v.code } : null;
    const begun = (v.spec.filters ?? []).length > 0 || (v.spec.factors ?? []).length > 0;
    return begun ? { spec: v.spec, name: v.name } : null;
  } catch {
    return null;
  }
}

/** Open the code editor on a new unsaved code strategy with this text. */
export function startCodeDraft(code: string, name: string) {
  try {
    localStorage.setItem(DRAFT, JSON.stringify({ id: null, spec: {}, code, name }));
  } catch {
    // storage unavailable: the editor starts from an empty object
  }
  generation++;
  // Already on a new strategy (e.g. a choice made from its code window): the route is the same, the editor reopens.
  if (location.hash === href.draftStrategy()) window.dispatchEvent(new HashChangeEvent("hashchange"));
  else location.hash = href.draftStrategy();
}
let generation = 0;
/** Counts new code drafts, so an editor open on a new strategy opens the next one. */
export const draftGeneration = () => generation;

/** Open the editor on a new unsaved strategy: the template's, or a blank one. */
export function startDraft(spec: StrategySpec | null, name: string) {
  try {
    if (spec) localStorage.setItem(DRAFT, JSON.stringify({ id: null, spec, name }));
    else localStorage.removeItem(DRAFT);
  } catch {
    // storage unavailable: the editor starts blank
  }
  location.hash = href.draftStrategy();
}

/** Opens the editor on a template. One whose scope the data does not hold starts with a scope it does, and says so.
 * there: whether there is data (useCovers). */
export function useStartTemplate(there = true) {
  const { scopes, name } = useScopes();
  const covers = useCovers(there);
  return (t: { name: string; strategy: StrategySpec }) => {
    const to = covers && scopeInstead(t.strategy, scopes, covers.partial);
    if (!to) return startDraft(t.strategy, t.name);
    const index = (to === "all" ? null : to) as Exclude<NonNullable<StrategySpec["pool"]>["index"], undefined>;
    setOpenedNote(st.scope.swapped(name(t.strategy.pool?.index ?? null), name(index)));
    startDraft({ ...t.strategy, pool: { ...t.strategy.pool, index } }, t.name);
  };
}

/** The settings a template card lists: scope, conditions, factors, hold count, rebalancing. */
export function facts(s: StrategySpec, scopeName: (code: string | null) => string): string[] {
  const conds = boxes(s).reduce((n, b) => n + b.items.length, 0);
  const factors = (s.factors ?? []).filter((f) => f.enabled !== false).map((f) => (f.prefer === "low" ? `${f.name}（越小越好）` : f.name));
  const every = s.every ?? 1;
  const period = st.trade.periods[s.period ?? "week"];
  return [
    `范围：${s.pool?.stocks ? "自定义名单" : scopeName(s.pool?.index ?? null)}`,
    conds ? `筛选条件 ${conds} 条` : "不设筛选条件",
    factors.length ? `打分：${factors.join("、")}` : "没有打分因子",
    s.top_n ? `持有 ${s.top_n} 只` : "持有全部",
    `每${every > 1 ? ` ${every} ` : ""}${period}调仓`,
  ];
}

export function NewStrategy() {
  const [fileNote, setFileNote] = useState("");
  const [several, setSeveral] = useState<(ImportAsk & { preview: ImportPreview }) | null>(null);
  // A strategy file chosen here starts a new code strategy with its text (named after the file); a file of several
  // asks which one.
  const fromFile = async (f: File) => {
    setFileNote("");
    const r = await readForCode([f]);
    if (r.kind === "refused") return setFileNote(r.note);
    if (r.kind === "several") return setSeveral(r.ask);
    setOpenedNote(r.said(true));
    startCodeDraft(r.text, r.name);
  };
  const templates = useCall("strategy_templates", {});
  const { name } = useScopes();
  const startTemplate = useStartTemplate();
  const [left] = useState(leftOver);
  const ref = useCodeReference();
  return (
    <main className="page">
      <StatusBar />
      <section className="card" aria-label="新建策略">
        <div className="card-head">
          <h2>新建策略</h2>
          <span className="small muted">从空白开始，或者选一个模板改。选了模板会打开一份还没保存的草稿，改好再保存。</span>
          <a className="btn soft push" href={href.strategy(null, true)}>
            ← 我的策略
          </a>
        </div>
        <div className="list-grid">
          {left && (
            <button type="button" className="inner tpl-card" aria-label="继续没保存的新策略" onClick={() => (location.hash = href.draftStrategy())}>
              <span className="b big">继续：{left.name}</span>
              <span className="small sub">上次新建了还没保存的策略。点这里接着改；选下面的空白、模板或代码模式会替换掉它。</span>
              <span className="tpl-facts">
                {left.code !== undefined ? (
                  <>
                    <span className="tag code-tag">{st.code.tag}</span>
                    <span className="tag">{st.code.lines(left.code.split("\n").length)}</span>
                  </>
                ) : (
                  facts(left.spec, name).map((f) => (
                    <span key={f} className="tag">
                      {f}
                    </span>
                  ))
                )}
              </span>
            </button>
          )}
          <button type="button" className="inner tpl-card blank" onClick={() => startDraft(null, st.newName)}>
            <span className="b big">空白策略</span>
            <span className="small sub">什么都不设，自己从范围、条件、打分到交易一项项写。</span>
          </button>
          <div className="inner tpl-card code-card" role="group" aria-label="代码模式">
            <span className="row">
              <span className="b big">代码模式</span>
              <span className="tag code-tag">{st.code.tag}</span>
            </span>
            <span className="small sub">{st.code.newDesc}</span>
            <span className="row" style={{ flexWrap: "wrap" }}>
              {(ref.data?.examples ?? []).map((x) => (
                <button key={x.id} type="button" className="btn sm" title={x.text} onClick={() => startCodeDraft(x.code, x.title)}>
                  {st.code.startExample(x.title)}
                </button>
              ))}
              <button type="button" className="btn sm soft" onClick={() => startCodeDraft("{}\n", st.newName)}>
                {st.code.startEmpty}
              </button>
              <FileButton className="btn sm soft" accept={CODE_FILES} title={st.code.openFileTitle} onFile={(f) => void fromFile(f)}>
                {st.code.newFromFile}
              </FileButton>
            </span>
            {fileNote && (
              <span className="small warn-text" role="status">
                {fileNote}
              </span>
            )}
            {several && (
              <PickOne
                ask={several}
                onClose={() => setSeveral(null)}
                onPick={(text, name) => {
                  setOpenedNote(st.files.openedItem(several.fileName, name));
                  startCodeDraft(text, name);
                }}
              />
            )}
            {ref.isError && <Problem error={ref.error} />}
          </div>
          {(templates.data?.rows ?? []).map((t) => (
            <button key={t.id} type="button" className="inner tpl-card" aria-label={`模板：${t.name}`} onClick={() => startTemplate(t)}>
              <span className="b big">{t.name}</span>
              <span className="small sub">{t.description}</span>
              <span className="tpl-facts">
                {facts(t.strategy, name).map((f) => (
                  <span key={f} className="tag">
                    {f}
                  </span>
                ))}
              </span>
            </button>
          ))}
        </div>
        {templates.isError && <Problem error={templates.error} />}
      </section>
    </main>
  );
}
