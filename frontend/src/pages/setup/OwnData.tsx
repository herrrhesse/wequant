// 导入自己的数据, the setup's steps for it: choosing the CSV files (or a folder of them), what the check found in them,
// and the import. The backend reads and judges the files; what is missing in them and what does not work because of it
// are its sentences.
import { useState } from "react";
import { useCall } from "../../api/client";
import { saveText, uploaded } from "../../api/files";
import { finished } from "../../api/jobs";
import { Cancelled, IPC, ipc } from "../../api/transport";
import type { OwnCheck, OwnImported, OwnProblem } from "../../api/types.gen";
import { FolderPicker } from "../../components/FolderPicker";
import { JobBar } from "../../components/JobBar";
import { Problem } from "../../components/Problem";
import { show } from "../../format";
import { useLabels } from "../../labels";
import { href } from "../../router";
import { BARS_EXAMPLE, SECURITIES_EXAMPLE } from "./examples";
import type { Ctx } from "./SetupPage";
import { StoppedCard } from "../../components/SourceTrouble";

const CHOOSE = "选择要导入的 CSV 文件";
/** So many names are listed; of more, how many there are. */
const NAMED = 8;

const nameOf = (path: string) => path.split(/[\\/]/).pop() || path;

/** The files chosen, or the folder, in few words. */
function Chosen({ paths }: { paths: string[] }) {
  return (
    <span className="path" translate="no">
      {paths.length === 1 ? paths[0] : paths.slice(0, NAMED).map(nameOf).join("、")}
      {paths.length > NAMED && ` 等 ${paths.length} 个文件`}
    </span>
  );
}

export function ChooseStep({ ctx, back, setImportPaths }: { ctx: Ctx; back: () => void; setImportPaths: (paths: string[]) => void }) {
  const [picking, setPicking] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const paths = ctx.importPaths;
  const take = (chosen: Promise<string[]>) => {
    setFailure(null);
    setBusy(true);
    chosen
      .then((got) => got.length > 0 && setImportPaths(got), (e) => !(e instanceof Cancelled) && setFailure(e))
      .finally(() => setBusy(false));
  };
  return (
    <div className="col setup-body">
      <span className="b">{CHOOSE}</span>
      <div className="row">
        {IPC ? (
          <button type="button" className="btn soft" disabled={busy} onClick={() => take(ipc().then((dialogs) => dialogs.pickFiles({ title: CHOOSE, filter: { name: "CSV 表格", extensions: ["csv"] } })))}>
            选择文件…
          </button>
        ) : (
          <label className="btn soft">
            选择文件…
            <input
              type="file"
              accept=".csv"
              multiple
              hidden
              disabled={busy}
              onChange={(e) => {
                const files = [...(e.target.files ?? [])];
                e.target.value = "";
                take(Promise.all(files.map((f) => uploaded(f, "data_own_check"))));
              }}
            />
          </label>
        )}
        <button type="button" className="btn soft" disabled={busy} onClick={() => setPicking(true)}>
          选择文件夹…
        </button>
        <span className="small muted">可以一次选几个文件；选文件夹时，读里面所有的 CSV 文件，不进子文件夹。</span>
      </div>
      {paths.length > 0 && (
        <span className="small" role="status" aria-label="选好的文件">
          选好了：
          <Chosen paths={paths} />
        </span>
      )}
      {failure !== null && <Problem error={failure} />}
      <Format />
      <div className="row">
        <button type="button" className="btn soft" onClick={back}>
          ‹ 上一步
        </button>
        <button type="button" className="btn acc push" disabled={paths.length === 0 || busy} onClick={() => ctx.go("import_check", { import_path: kept(paths) })}>
          检查这些数据
        </button>
      </div>
      {picking && (
        <FolderPicker
          title="选择放着 CSV 文件的文件夹"
          start={paths.length === 1 ? paths[0]! : ""} // not the data folder, which is empty
          onClose={() => setPicking(false)}
          onChoose={(p) => {
            setPicking(false);
            setFailure(null);
            setImportPaths([p]);
          }}
        />
      )}
    </div>
  );
}

/** What the saved setup keeps of the choice: it has room for one path. Several files are chosen again after a restart. */
const kept = (paths: string[]) => (paths.length === 1 ? paths[0]! : null);

/** The format in plain words, with example files (downloaded; in the desktop app saved where the save dialog says). */
function Format() {
  const [saveError, setSaveError] = useState<unknown>(null);
  const save = (fileName: string, text: string) => {
    setSaveError(null);
    saveText(fileName, text).catch((e) => !(e instanceof Cancelled) && setSaveError(e));
  };
  const col = (name: string) => (
    <code className="path" translate="no">
      {name}
    </code>
  );
  return (
    <details className="inner setup-format" open>
      <summary className="small b">文件要求</summary>
      <div className="col">
        <span className="small">日线是 CSV 文件（UTF-8 或 GBK 编码），放在一个或几个文件里都可以，文件名随意。每一行是一只股票一天的数据，第一行写列名。必须有这几列：</span>
        <ul className="small">
          <li>
            {col("code")}：股票代码，带交易所后缀，例如 600000.SH、000001.SZ
          </li>
          <li>{col("date")}：日期，写成 2025-01-02 这样</li>
          <li>
            {col("open")}、{col("high")}、{col("low")}、{col("close")}：开盘价、最高价、最低价、收盘价，单位元，<b>不复权</b>
          </li>
          <li>
            {col("volume")}：成交量，单位股；{col("amount")}：成交额，单位元
          </li>
        </ul>
        <span className="small">
          可以有的列：{col("preclose")}（前收盘价，不填就从上一天的收盘价和复权因子算）、{col("factor")}（后复权因子）、{col("st")}（这天是不是 ST，1 是 0 不是）、{col("tradestatus")}（1 正常交易，0 停牌）、{col("turn")}（换手率，百分数，5 就是 5%）。
        </span>
        <span className="small">
          还可以加一个股票列表：{col("code")}、{col("name")}（名称）、{col("list_date")}（上市日期）、{col("delist_date")}（退市日期，没退市就空着）。
        </span>
        <span className="small sub">导入前会先检查，只读不写，会说明文件里缺什么、因此有什么用不了。</span>
        <div className="row">
          <button type="button" className="btn sm soft" onClick={() => save("bars.csv", BARS_EXAMPLE)}>
            示例：日线
          </button>
          <button type="button" className="btn sm soft" onClick={() => save("securities.csv", SECURITIES_EXAMPLE)}>
            示例：股票列表
          </button>
        </div>
        {saveError !== null && <Problem error={saveError} />}
      </div>
    </details>
  );
}

const OPTIONAL: Record<string, string> = {
  preclose: "前收盘价",
  factor: "复权因子",
  st: "ST 标记",
  tradestatus: "交易状态",
  turn: "换手率",
  name: "名称",
  list_date: "上市日期",
  delist_date: "退市日期",
};
const KINDS: Record<OwnCheck["files"][number]["kind"], string> = { bars: "日线", securities: "股票列表", other: "没有读" };

function Line({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return (
    <div className={`setup-check ${ok ? "ok" : "warn"}`}>
      <span className="setup-mark" aria-hidden="true">
        {ok ? "✓" : "!"}
      </span>
      <div className="small col tight">{children}</div>
    </div>
  );
}

/** A rule some rows break: how many, whether they are imported, what it means, and the first of them. */
function Broken({ p }: { p: OwnProblem }) {
  const L = useLabels();
  if (p.rule === "missing_columns")
    return (
      <Line ok={false}>
        <b>{L.of("own_rules", p.rule)}</b>
        {[...new Set(p.examples.map((e) => e.file))].map((file) => (
          <span key={file} className="path" translate="no">
            {file}：{p.examples.filter((e) => e.file === file).map((e) => e.text).join("、")}
          </span>
        ))}
        <span className="sub">{L.help("own_rules", p.rule)}</span>
      </Line>
    );
  return (
    <Line ok={false}>
      <span>
        <b>{L.of("own_rules", p.rule)}</b> {show(p.rows)} 行，{p.kept ? "照样导入" : "不导入"}
      </span>
      <span className="sub">{L.help("own_rules", p.rule)}</span>
      {p.examples.length > 0 && (
        <span className="tiny muted path" translate="no">
          {p.rows > p.examples.length ? "例如 " : ""}
          {p.examples.map((e) => `${e.file} 第 ${e.line} 行 ${e.text}`).join("；")}
        </span>
      )}
    </Line>
  );
}

function Files({ files }: { files: OwnCheck["files"] }) {
  const list = (
    <table className="tbl" aria-label="读到的文件">
      <thead>
        <tr>
          <th>文件</th>
          <th>当作</th>
          <th className="r">行数</th>
        </tr>
      </thead>
      <tbody>
        {files.map((f, i) => (
          <tr key={i}>
            <td className="path" translate="no">
              {f.name}
            </td>
            <td>{KINDS[f.kind]}</td>
            <td className="r num">{f.kind === "other" ? "—" : show(f.rows)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
  if (files.length <= NAMED) return <div className="tbl-wrap">{list}</div>;
  return (
    <details>
      <summary className="small b">共 {show(files.length)} 个文件</summary>
      <div className="tbl-wrap">{list}</div>
    </details>
  );
}

export function CheckStep({ ctx, back, busy }: { ctx: Ctx; back: () => void; busy: boolean }) {
  const check = useCall("data_own_check", { paths: ctx.importPaths as [string, ...string[]] }, { staleTime: 0, gcTime: 0, retry: false });
  // Checked again, what it said before is of files that may have changed since.
  const c = check.isFetching || check.isError ? undefined : check.data;
  const bars = c?.files.some((f) => f.kind === "bars") ?? false;
  return (
    <div className="col setup-body">
      <div className="row">
        <span className="b">
          检查结果 · <Chosen paths={ctx.importPaths} />
        </span>
        {!check.isFetching && (
          <button type="button" className="btn sm soft push" onClick={() => void check.refetch()}>
            重新检查
          </button>
        )}
      </div>
      {check.isFetching && (
        <span className="row note" role="status">
          <span className="spinner" aria-hidden="true" />
          正在检查，只读不写。整个市场十年的数据要十几秒…
        </span>
      )}
      {check.isError && !check.isFetching && <Problem error={check.error} head="没有检查成" />}
      {c && (
        <div className="col tight" aria-label="检查结果">
          {c.reason && (
            <span className="warnbox" role="note" aria-label="不能导入的原因">
              {c.reason}
            </span>
          )}
          {bars && c.rows > 0 && (
            <Line ok={c.ok}>
              <span>
                <b>日线</b> {show(c.codes)} 只股票，{show(c.days)} 个交易日，{show(c.rows)} 行{c.first && `，${c.first} 至 ${c.last}`}
              </span>
              {c.suspended > 0 && <span className="sub">其中停牌 {show(c.suspended)} 行</span>}
              {c.optional.length > 0 && <span className="sub">还有这些列：{c.optional.map((o) => OPTIONAL[o] ?? o).join("、")}</span>}
            </Line>
          )}
          {c.problems.map((p) => (
            <Broken key={p.rule} p={p} />
          ))}
          <Files files={c.files} />
          {c.ok && c.caveats.length > 0 && (
            <div className="inner col tight" role="note" aria-label="用这份数据时要知道的">
              <span className="small b">用这份数据时要知道的</span>
              <ul className="small">
                {c.caveats.map((x) => (
                  <li key={x.what}>{x.text}</li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
      <div className="row">
        <button type="button" className="btn soft" onClick={back}>
          ‹ 换别的文件
        </button>
        <button type="button" className="btn acc push" disabled={!c?.ok || busy} onClick={() => void ctx.start("data_own_import", { paths: ctx.importPaths }, "import").catch(() => undefined)}>
          开始导入
        </button>
      </div>
    </div>
  );
}

export function ImportStep({ ctx, back, result }: { ctx: Ctx; back: () => void; result: OwnImported | null }) {
  const { job } = ctx;
  const running = !!job && !finished(job);
  return (
    <div className="col setup-body">
      {job && running && <JobBar job={job} label="正在导入" />}
      {job?.state === "succeeded" && result && (
        <>
          <span className="small ok b" role="status">
            导入完成：{show(result.codes)} 只股票、{show(result.days)} 个交易日（{result.first} 至 {result.last}），数据版本 {result.version_name}。
          </span>
          {result.problems.length > 0 && (
            <div className="col tight" aria-label="文件里的问题">
              {result.problems.map((p) => (
                <Broken key={p.rule} p={p} />
              ))}
            </div>
          )}
          {result.issues > 0 && (
            <span className="small">
              有 {show(result.issues)} 处记在数据页的
              <a className="link" href={href.dataChanges()}>
                “导入时的改动”
              </a>
              里。
            </span>
          )}
        </>
      )}
      {job?.state === "cancelled" && <span className="small">已停止导入，没有写入任何数据。</span>}
      {job?.state === "failed" && <StoppedCard job={job} head="没有完成" />}
      <div className="row">
        {job?.state !== "succeeded" && (
          <button type="button" className="btn soft" onClick={running ? ctx.stop : back}>
            {running ? "停止导入" : "‹ 上一步"}
          </button>
        )}
        {job?.state === "succeeded" && (
          <button type="button" className="btn acc push" onClick={() => ctx.go("ready")}>
            下一步
          </button>
        )}
      </div>
    </div>
  );
}
