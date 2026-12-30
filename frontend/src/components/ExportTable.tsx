// 导出表格: a table of the page saved as a CSV file, at the right of its heading.
import { useState } from "react";
import { EXPORTED, saveText } from "../api/files";
import { csv, csvName, type Table } from "../table/csv";
import { Problem } from "./Problem";

interface Props {
  /** What the file is named after: the strategy, what is in it, of when. */
  name: (string | null | undefined)[];
  /** Every row, not only those drawn. */
  table?: () => Table;
  /** A table the backend writes itself, under this file name; answers how many rows. */
  write?: (file: string) => Promise<{ rows: number }>;
  title?: string;
}

export function ExportTable({ name, table, write, title = "存成 CSV 文件，Excel 能直接打开" }: Props) {
  const [state, setState] = useState<{ busy?: boolean; rows?: number; error?: unknown }>({});
  const save = async () => {
    const file = csvName(...name);
    if (!table) return (await write!(file)).rows;
    const made = table();
    await saveText(file, csv(made));
    return made.rows.length;
  };
  const go = () => {
    setState({ busy: true });
    save().then(
      (rows) => setState({ rows }),
      (error) => setState({ error }),
    );
  };
  return (
    <span className="row push export-table">
      {state.rows !== undefined && (
        <span className="small ok" role="status">
          {EXPORTED}，共 {state.rows.toLocaleString("zh-CN")} 行
        </span>
      )}
      {state.error !== undefined && <Problem error={state.error} head="没有导出" />}
      <button type="button" className="btn sm soft" title={title} disabled={state.busy} onClick={go}>
        {state.busy ? "正在导出…" : "导出表格"}
      </button>
    </span>
  );
}
