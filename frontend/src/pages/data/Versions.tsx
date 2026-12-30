// 版本历史 and 存储 (round 2, chunk 4): versions with their reasons, pin, export and "use this version"; import a version
// file (the desktop app's card is RoleVersions.tsx); storage usage by part, cleanup, the run archive limit and how many
// versions to keep.
import { useQueryClient } from "@tanstack/react-query";
import { askAgain } from "../../api/again";
import { useState } from "react";
import { useAppBackend } from "../../api/app";
import { useCall, useCallMutation } from "../../api/client";
import { EXPORTED, exportFile, importFile, size } from "../../api/files";
import { ImportButton } from "../../components/FileButton";
import { Problem, ReadFailed } from "../../components/Problem";
import { localTime } from "../../format";
import { t } from "../../i18n";
import { useLabels } from "../../labels";
import { overLimit } from "../../runs/limit";
import { RoleVersions } from "./RoleVersions";

/** The desktop app keeps versions by their roles, the Python version the newest few: each has its own card. */
export function VersionHistory({ show }: { show: boolean }) {
  const app = useAppBackend();
  if (app !== null) return app ? <RoleVersions show={show} /> : <Versions />;
  // Neither before it is known which: the other one's buttons would be there for a moment.
  return (
    <section className="card versions" aria-label="版本历史">
      <div className="card-head">
        <h2>版本历史</h2>
      </div>
    </section>
  );
}

function Versions() {
  const L = useLabels();
  const client = useQueryClient();
  const status = useCall("data_status", {});
  const settings = useCall("settings_show", {});
  const pin = useCallMutation("data_pin_version", ["settings_show", "data_status"]);
  const use = useCallMutation("data_use_version", []);
  const [note, setNote] = useState("");
  const [err, setErr] = useState<unknown>(null);
  const s = status.data;
  const pinned = new Set(settings.data?.pinned_versions ?? []);
  // Nothing said of how versions are kept, and none to pin, where the settings do not read.
  const keep = settings.data?.keep_versions;
  // What an action says when done can depend on its result (the imported version's name).
  const run = async <T,>(fn: () => Promise<T>, done: string | ((result: T) => string)) => {
    setErr(null);
    try {
      const result = await fn();
      setNote(typeof done === "function" ? done(result) : done);
    } catch (e) {
      setErr(e);
    }
  };
  return (
    <section className="card versions" aria-label="版本历史">
      <div className="card-head">
        <h2>版本历史</h2>
        <span className="push" />
        <ImportButton
          accept=".wqver"
          onFile={(f) =>
            void run(
              async () => {
                const r = await importFile("data_import", f);
                await askAgain(client, { queryKey: ["data_status"] });
                return r;
              },
              (r) => `已导入版本 ${r.data_version_name}`,
            )
          }
        >
          从文件导入版本
        </ImportButton>
      </div>
      <span className="small muted">
        版本号是数据的最新交易日加当天第几版，例如 20261107.2 是数据到 2026 年 11 月 7 日的第 2 版。{keep == null ? "" : `自动保留最近 ${keep} 个版本，另外保留固定的版本。`}切换到旧版本后，选股、回测和个股都按它计算，顶部会一直提示。
      </span>
      {s?.version_list.map((v) => {
        const active = v.id === s.version_in_use;
        const newest = v.id === s.current_version;
        const isPinned = pinned.has(v.id) || v.pinned;
        return (
          <div key={v.id} className="inner version-row">
            <div className="row">
              <span className="num b big">{v.name}</span>
              {newest && <span className="tag acc">最新</span>}
              {active && <span className="tag">正在使用</span>}
              {keep != null && isPinned && <span className="tag">已固定</span>}
            </div>
            <span className="small sub">
              {L.reason(v.reason_code, v.reason_params) || v.reason} · 生成于 {localTime(v.created_at)}
            </span>
            <div className="row">
              {keep != null && (
                <button type="button" className="btn sm soft" disabled={pin.isPending} onClick={() => void run(() => pin.mutateAsync({ version: v.id, pinned: !isPinned }), isPinned ? "已取消固定" : "已固定，不会被自动清理")}>
                  {isPinned ? "取消固定" : "固定"}
                </button>
              )}
              <button type="button" className="btn sm soft" onClick={() => void run(() => exportFile("data_export", { data_version: v.id }), EXPORTED)}>
                导出
              </button>
              <button
                type="button"
                className="btn sm"
                disabled={active || use.isPending}
                onClick={() =>
                  void run(async () => {
                    await use.mutateAsync({ version: newest ? null : v.id });
                    await askAgain(client);
                  }, newest ? "已回到最新版本" : `已切换到 ${v.name}`)
                }
              >
                切换到这个版本使用
              </button>
            </div>
          </div>
        );
      })}
      {note && (
        <span role="status" className="small ok b">
          {note}
        </span>
      )}
      {err !== null && <Problem error={err} />}
      <ReadFailed of={[status, settings]} />
    </section>
  );
}

export function Storage() {
  const app = useAppBackend();
  const usage = useCall("storage_usage", {}, { staleTime: 0 });
  const settings = useCall("settings_show", {});
  // Both change what a cleanup would free: its preview (storage_cleanup) is asked again too.
  const update = useCallMutation("settings_update", ["settings_show", "storage_usage", "storage_cleanup"]);
  const cleanup = useCallMutation("storage_cleanup", ["storage_usage", "storage_cleanup", "runs_list", "data_status"]);
  const preview = useCall("storage_cleanup", { dry_run: true }, { staleTime: 0 });
  // What settings.json has wrong, in the desktop app's words (Python's settings have no such field).
  const wrong = settings.data?.problem_hints ?? [];
  const u = usage.data;
  // The app's archive also has records that do not read, which nothing but the user removes.
  const over = app && u ? overLimit(u) : null;
  // Why no run is cleaned up; it is among what is wrong in the settings too, unless they were read before.
  const kept = u?.runs_kept && !wrong.includes(u.runs_kept) ? u.runs_kept : null;
  const total = u ? u.current + u.versions + u.cache + u.runs : null;
  const parts = u
    ? [
        { label: "当前数据", n: u.current, note: "", color: "var(--inv)" },
        { label: "旧版本", n: u.versions, note: `可清理 ${size(u.free_versions)}`, color: "var(--acc)" },
        { label: "缓存", n: u.cache, note: `可清理 ${size(u.free_cache)}`, color: "var(--warn)" },
        { label: "回测记录", n: u.runs, note: `上限 ${size(u.runs_limit)} · 可清理 ${size(u.free_runs)}`, color: "var(--track)" },
      ]
    : [];
  return (
    <section className="card storage" aria-label="存储">
      <div className="card-head">
        <h2>存储</h2>
        {/* Until the usage is counted there is no total to show (not 0). */}
        <span className="small muted">{usage.isPending ? "正在统计" : `共 ${size(total)}`}</span>
      </div>
      {u && (
        <>
          <div className="stack-bar" aria-hidden="true">
            {parts.map((p) => (
              <span key={p.label} style={{ flex: Math.max(p.n, 1), background: p.color }} title={`${p.label} ${size(p.n)}`} />
            ))}
          </div>
          {parts.map((p) => (
            <div key={p.label} className="row small">
              <span className="swatch" style={{ background: p.color }} />
              <span>{p.label}</span>
              <span className="tiny muted">{p.note}</span>
              <span className="push num">{size(p.n)}</span>
            </div>
          ))}
          {(over || kept) && (
            <span role="note" aria-label={t.runs.notCleaned} className="small warn-text">
              {kept ?? t.runs.overLimit(size(over!.bytes), over!.then)}
            </span>
          )}
          <div className="row">
            <button type="button" className="btn sm soft" disabled={cleanup.isPending || !preview.data || preview.data.before.free === 0} onClick={() => cleanup.mutate({ dry_run: false })}>
              清理可清理的部分{preview.data ? `（约 ${size(preview.data.before.free)}）` : ""}
            </button>
            {cleanup.data && (
              <span role="status" className="small ok b">
                已清理：删除 {cleanup.data.files_removed} 个文件、{cleanup.data.runs_removed.length} 条回测记录
              </span>
            )}
          </div>
        </>
      )}
      {settings.data && (
        <div className="row wrap">
          <label className="row small">
            回测记录上限（GB）
            <SettingBox
              label="回测记录上限"
              width={70}
              saved={settings.data.runs_limit_gb}
              again={wrong.length > 0}
              refused="上限要大于 0，没有保存"
              accept={(v) => (v > 0 ? v : null)}
              onSave={(v) => update.mutate({ runs_limit_gb: v })}
            />
          </label>
          {settings.data.keep_versions !== null && (
            <label className="row small">
              数据版本保留个数
              <SettingBox
                label="数据版本保留个数"
                width={60}
                saved={settings.data.keep_versions}
                refused="至少保留 1 个版本，没有保存"
                accept={(v) => (Math.round(v) >= 1 ? Math.round(v) : null)}
                onSave={(v) => update.mutate({ keep_versions: v })}
              />
            </label>
          )}
        </div>
      )}
      {wrong.length > 0 && (
        <div className="col tight" role="note" aria-label="设置的问题">
          {wrong.map((hint, i) => (
            <span key={i} className="small warn-text">
              {hint}
            </span>
          ))}
        </div>
      )}
      <span className="note">回测记录超过上限时，自动删除最旧的、没有点“保留”的记录；保留的记录{settings.data?.keep_versions == null ? "" : "和固定的版本"}不会被自动删除。</span>
      {/* A failed preview of the cleanup is said: its button would otherwise stay greyed without a reason. */}
      <ReadFailed of={[usage, preview]} />
      {update.isError && <Problem error={update.error} />}
      {cleanup.isError && <Problem error={cleanup.error} />}
    </section>
  );
}

/** A stored setting's number box: saved when the box is left (or Enter), never key by key (typing 10 would save 1
 * first). A value refused (0, negative, not a number) is said beside it and not saved, and the box goes back to the
 * saved value; an emptied box goes back without a word. The value it shows is not saved again, unless `again`: it may
 * be the default for one that is wrong in the file, which typing it puts right, or Enter alone. */
function SettingBox(props: { label: string; width: number; saved: number; again?: boolean; refused: string; accept: (v: number) => number | null; onSave: (v: number) => void }) {
  const [text, setText] = useState<string | null>(null);
  const [refused, setRefused] = useState(false);
  const commit = (entered = false) => {
    if (text === null) return entered && props.again ? props.onSave(props.saved) : undefined;
    setText(null);
    if (text.trim() === "") return setRefused(false);
    const typed = Number(text);
    const v = Number.isFinite(typed) ? props.accept(typed) : null;
    setRefused(v === null);
    if (v !== null && (v !== props.saved || props.again)) props.onSave(v);
  };
  return (
    <>
      <input
        className="input num"
        aria-label={props.label}
        inputMode="decimal"
        style={{ width: props.width }}
        value={text ?? String(props.saved)}
        onInput={(e) => setText(e.currentTarget.value)} // unlike onChange, also when the same number is typed over it
        onBlur={() => commit()}
        onKeyDown={(e) => e.key === "Enter" && commit(true)}
      />
      {refused && (
        <span className="small warn-text" role="alert">
          {props.refused}
        </span>
      )}
    </>
  );
}
