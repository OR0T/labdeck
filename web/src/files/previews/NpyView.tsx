// A NumPy array, or those of a .npz: the type and shape, and the first rows and columns.

import { useState } from "react";
import { strings } from "../../strings";
import { useJson } from "./useJson";
import "./npy.css";

const t = strings.previews;

interface Array {
  name: string;
  dtype: string;
  shape: number[];
  fortran: boolean;
  hidden: "object" | "structured" | "other" | "broken" | null;
}

interface Answer {
  arrays: Array[];
  cut: boolean;
  chosen: number;
  table: {
    slice: string | null;
    rows: (string | null)[][];
    total_rows: number;
    total_columns: number;
    short: boolean;
  } | null;
}

/** A shape as Python writes a tuple. */
const tuple = (shape: number[]) => (shape.length === 1 ? `(${shape[0]},)` : `(${shape.join(", ")})`);

export default function NpyView({ path }: { path: string }) {
  const [wanted, setWanted] = useState(0);
  const loaded = useJson<Answer>(`/api/files/npy?path=${encodeURIComponent(path)}&array=${wanted}`);
  const [kept, setKept] = useState<Answer | null>(null);
  // The list of arrays stays while another one is read.
  if (loaded && "data" in loaded && loaded.data !== kept) setKept(loaded.data);

  if (loaded && "error" in loaded) {
    return (
      <div className="notice bad" role="alert">
        {loaded.error}
      </div>
    );
  }
  const answer = loaded?.data ?? kept;
  if (!answer) return <p className="empty-note">{t.reading}</p>;
  const array = answer.arrays[loaded ? answer.chosen : wanted];
  const table = loaded ? answer.table : null;
  const many = answer.arrays.length > 1 || Boolean(array?.name);

  return (
    <>
      <div className="fileview-tools npy-bar">
        {many && (
          <select className="npy-choose" aria-label={t.array} value={wanted} onChange={(e) => setWanted(Number(e.target.value))}>
            {answer.arrays.map((a, i) => (
              <option key={i} value={i}>
                {a.name} · {tuple(a.shape)} {a.dtype}
              </option>
            ))}
          </select>
        )}
        {array && array.hidden !== "broken" && (
          <span className="num meta">
            {array.dtype} · {t.shape} {tuple(array.shape)} · {array.fortran ? t.fortranOrder : t.cOrder}
          </span>
        )}
      </div>
      {answer.cut && <div className="notice">{t.arraysCut(answer.arrays.length)}</div>}
      {!array ? (
        <p className="empty-note">{t.noArrays}</p>
      ) : array.hidden ? (
        <p className="empty-note">{t.hidden[array.hidden]}</p>
      ) : !table ? (
        <p className="empty-note">{t.reading}</p>
      ) : (
        <>
          <p className="npy-note num">
            {table.slice && `${t.slice(table.slice)} · `}
            {t.tableOf(table.total_rows, table.total_columns, table.rows.length, table.rows[0]?.length ?? 0)}
          </p>
          {table.short && <div className="notice">{t.short}</div>}
          {table.rows.length === 0 ? (
            <p className="empty-note">{t.emptyArray}</p>
          ) : (
            <div className="npy-box" tabIndex={0} aria-label={t.values}>
              <table className="npy-table num">
                <thead>
                  <tr>
                    <th />
                    {table.rows[0].map((_, c) => (
                      <th key={c} scope="col">
                        {c}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {table.rows.map((row, r) => (
                    <tr key={r}>
                      <th scope="row">{r}</th>
                      {row.map((cell, c) => (
                        <td key={c}>{cell ?? "…"}</td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </>
  );
}
